//! Attempt feature: the on_attempt plugins (the ceiling-poison guard, the Attempt phase) and the keep/rollback body the
//! run's attempt calls.

use anyhow::Result;

use crate::session::{RLTState, RLTScratch, Flow, Handler, LoopState, LifecycleEvent, RunOutcome, indent};
use crate::core::engine::GoalRuntime;
use crate::core::model::Evaluation;
use crate::core::ratchet::{AttemptDecision, RatchetRegression};
use crate::core::evaluations::Outcome;
use crate::git::StagedSession;

/// FIRST on on_attempt: a ceiling halt with nothing evaluated stops the run WITHOUT the session-end work — and
/// WITHOUT `emit(Attempt)`, so the poison path never publishes an Attempt phase (R10).
pub struct CeilingPoisonGuard;
impl Handler for CeilingPoisonGuard {
    // ponytail: this `Flow::Stop` short-circuits the rest of on_attempt, so `NotifyOnStuck` never runs
    // and a run ending here does NOT fire `notify.cmd` (STUCK_NOTIFY §12.6). Accepted: the guard
    // needs `res.deltas.is_empty()`, which only holds with an EMPTY run-set, and a config with no
    // evaluators at all cannot express a notify condition worth delivering. Upgrade path if a real run
    // ever lands here: `notify::halt_ping(ctx, res.halt_reason.as_deref())` before the Stop.
    fn run(&self, ctx: &mut LoopState) -> Result<Flow> {
        let res = ctx.scratch.get::<RLTScratch>().res.as_ref().expect("an on_evaluate handler set scratch.res");
        if res.halt && res.fresh_evaluations.is_empty() && res.deltas.is_empty() {
            return Ok(Flow::Stop(RunOutcome::Halt));
        }
        Ok(Flow::Continue)
    }
    fn name(&self) -> &'static str {
        "CeilingPoisonGuard"
    }
}

/// The session's Attempt phase, for the dashboard: the keep or roll-back itself is the run's ([`keep_or_rollback`],
/// from `Relentless::attempt`), once the atom's own checks are done.
pub struct AttemptPhase;
impl Handler for AttemptPhase {
    fn run(&self, ctx: &mut LoopState) -> Result<Flow> {
        ctx.emit(LifecycleEvent::Attempt);
        Ok(Flow::Continue)
    }
    fn name(&self) -> &'static str {
        "AttemptPhase"
    }
}

/// What the caller verified about the span, handed to [`keep_or_rollback`].
pub(crate) struct Verified<'a> {
    /// the evaluations the attempt decides on (and appends to `evaluations.jsonl`).
    pub fresh: &'a [(String, Evaluation)],
    /// the span regressed — the boolean rule OR the ratchet.
    pub regressed: bool,
    /// the span improved something — a goal went unmet→met (a group: net), or a ratcheted value
    /// moved the good way beyond tolerance. Read only under `merge_requires_improvement`.
    pub improved: bool,
    /// the ratchet regressions among `fresh` (marked on their ledger rows).
    pub ratchet: Vec<RatchetRegression>,
    /// this attempt's evaluator-state signature, for `oscillating`.
    pub signature: Vec<String>,
    /// why the caller rejected the span outright (the driver's `rollback()`, an atom's contract broken): it is rolled back
    /// whatever the policy says.
    pub rejected: Option<String>,
}

/// What [`keep_or_rollback`] did with the span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Attempted {
    /// the staged merge was committed onto base.
    Merged,
    /// the staged merge was ABORTED by the regression policy — a decision, and base is unchanged.
    RolledBack,
    /// the staged merge was ABORTED by `merge_requires_improvement`: nothing regressed, nothing
    /// improved. Base is unchanged; it is not a rollback.
    NoImprovement,
    /// the span changed nothing git-visible: no commits, so nothing to merge and nothing discarded.
    NoChanges,
    /// there was no staged merge to decide about (vetoed, a conflict, no branch).
    NotStaged,
}

/// The keep / roll-back BODY: the git finalization, the `evaluations.jsonl` row and the span teardown.
///
/// Called by [`crate::driver::Relentless::attempt`], which computes what counts as a regression and passes it in as
/// `regressed`. `ctx.gate_regressions` carries the policy (`sequence.gate_regressions` from a file,
/// `OnRegression::Rollback` from the builder) and `cfg.sequence.merge_requires_improvement` the improvement rule.
pub(crate) fn keep_or_rollback(
    ctx: &mut LoopState,
    staged: Option<&(String, StagedSession)>,
    verified: Verified<'_>,
    pre_goals: &[GoalRuntime],
) -> Result<Attempted> {
    let Verified { fresh, regressed, improved, ratchet, signature, rejected } = verified;
    let step_name = ctx.cur_atom.as_ref().map(|s| s.name.clone()).unwrap_or_default();
    // ⛔ A protected-path violation anywhere in the span vetoes the merge — before the regression
    // policy, and regardless of it: `gate_regressions: false` relaxes what a REGRESSION means, it
    // does not license a session that rewrote an oracle. Taken (cleared) on every arm, because
    // every arm closes the span.
    let violated = std::mem::take(&mut ctx.ext.get::<RLTState>().protect.span_violation);
    // the copies rlt kept of each evaluation's evidence, stamped on its ledger row.
    let kept = crate::features::evidence::for_ledger(ctx, fresh);
    // The `evaluations::append` `?` below is a HARD disk Err that bubbles out to the caller (R7) — the
    // attempt's "was met" reads this file, so a swallowed write would silently un-arm the next attempt.
    let out = match staged {
        Some((br, StagedSession::Staged)) => {
            // THE PRECEDENCE: a protected-path violation, then a regression under
            // `gate_regressions`, then `merge_requires_improvement`. A session that both regressed
            // and improved nothing is a ROLLBACK (it counts for `rollbacks`), never a no_improvement.
            let fate = if rejected.is_some() || !violated.is_empty() || (ctx.gate_regressions && regressed) {
                Attempted::RolledBack
            } else if ctx.cfg.sequence.merge_requires_improvement && !improved {
                Attempted::NoImprovement
            } else {
                Attempted::Merged
            };
            let keep = fate == Attempted::Merged;
            if let Some(why) = &rejected {
                eprintln!("  [attempt] ROLLED BACK — {why}");
            }
            if !violated.is_empty() {
                eprintln!(
                    "  [attempt] ROLLED BACK — {}: {}",
                    crate::protect::VIOLATION,
                    violated.join(", ")
                );
            }
            if fate == Attempted::NoImprovement {
                eprintln!(
                    "  [attempt] NOT MERGED — no_improvement: no DoD-set evaluator and no ratchet improved \
                     (sequence.merge_requires_improvement)"
                );
            }
            crate::git::finalize_session(&ctx.dir, br, ctx.session, keep);
            if keep {
                // the merged tree is the new incumbent: its swe-metrics reports become the baseline
                // the next session is scored against.
                for w in crate::metrics::measure::promote(&ctx.dir, Some(ctx.session)) {
                    eprintln!("  ⚠ could not keep the incumbent's swe-metrics report — {w}");
                }
            }
            let tag = match fate {
                Attempted::Merged => Outcome::Merged,
                Attempted::NoImprovement => Outcome::NoImprovement,
                _ => Outcome::RolledBack,
            };
            crate::core::evaluations::append_full(&ctx.dir, Some(ctx.session), &step_name, fresh, tag, &ratchet, &kept)?;
            for line in crate::core::ratchet::describe(&ratchet) {
                let what = match fate {
                    Attempted::Merged => "kept (gate_regressions: false)",
                    Attempted::NoImprovement => "not merged (no improvement)",
                    _ => "rolling back",
                };
                eprintln!("  ⚠ {line} — beyond tolerance, {what}");
            }
            crate::report::record_attempt(ctx, tag, Some(br));
            // the whole span merged with this branch (it descends from every other one), or was
            // discarded with it. Either way the span is closed.
            clear_span(ctx, Some(br));
            if !keep {
                ctx.eng.restore_goal_state(pre_goals);
                eprint!("{}", indent(&ctx.eng.scoreboard()));
            }
            fate
        }
        // ⚠ `NoChanges` IS NOT A DISCARD. Nothing was committed because nothing GIT-VISIBLE changed,
        // so base is byte-for-byte the tree the evaluators just graded and their evaluations describe it
        // EXACTLY. Restoring the pre-atom state overwrites a true reading with a stale one.
        //
        // It bites the moment an atom's whole output is worker-state rather than source. `rlt/state/`
        // is gitignored BY DESIGN — the OKF wiki and STATE.md are durable, multi-session and
        // first-class — so a `survey`/`spec`/`plan` atom produces zero commits EVERY time, and such a
        // atom could therefore never satisfy an `until:`. A real run of examples/workflow.yaml
        // surfaced it: `spec` wrote rlt/state/wiki/spec.md, the evaluator read it and scored 100/100, the
        // restore put 75 back, `until: spec_sound` read the stale 75 and re-dispatched — twice, then
        // aborted on `max: 2` reporting that a condition which HAD held "never held".
        //
        // Note the fixture comment in tests/cli.rs that says "a worker that means its work commits
        // it": that is true of a FAKE worker, which runs git itself. A real one never does — rlt owns
        // all git — so "commit it" is not a lever the worker has.
        //
        // And it is a STEP, with its own ledger tag `no_changes`: a session in which nothing moved.
        // Recorded as `rolled_back` it counted for nothing — not for `stalled`, not for any attempt
        // term — so a worker that believed it was finished while an evaluator stayed unmet idled forever
        // under `abort_if: stalled`. It counts for `stalled` (with these readings, which are base's)
        // and for `no_changes` / `consecutive_no_changes`. (This supersedes OD-13 for `NoChanges`
        // only: a veto and a conflict are still recorded `rolled_back`.)
        Some((br, StagedSession::NoChanges)) => {
            // ⚠ NO `restore_goal_state`: the ENGINE's live evaluator state is a reading of the
            // filesystem, and this one is current.
            crate::report::record_attempt(ctx, Outcome::NoChanges, Some(br));
            clear_span(ctx, Some(br));
            crate::core::evaluations::append_full(&ctx.dir, Some(ctx.session), &step_name, fresh, Outcome::NoChanges, &[], &kept)?;
            Attempted::NoChanges
        }
        None => {
            // no session branch: nothing was staged, and the tree was not restored either.
            clear_span(ctx, None);
            crate::core::evaluations::append_full(&ctx.dir, Some(ctx.session), &step_name, fresh, Outcome::RolledBack, &[], &kept)?;
            Attempted::NotStaged
        }
        _ => {
            // Vetoed / Conflict / CheckoutFailed: work EXISTED and did not reach base — it was
            // discarded, or it is stranded on a branch. Either way the verified evaluations describe a
            // tree that base is not, so record them rolled_back and restore base truth, or the next
            // atom is attempted against a phantom.
            ctx.eng.restore_goal_state(pre_goals);
            crate::report::record_attempt(ctx, Outcome::RolledBack, staged.map(|(br, _)| br.as_str()));
            clear_span(ctx, staged.map(|(br, _)| br.as_str()));
            crate::core::evaluations::append_full(&ctx.dir, Some(ctx.session), &step_name, fresh, Outcome::RolledBack, &[], &kept)?;
            Attempted::NotStaged
        }
    };
    // The attempt's own state moves HERE, in the shared body, so both paths count a rollback, extend
    // the oscillation history and move the ratchet references identically — and persist it before
    // anything can read it back.
    let decision = match out {
        Attempted::Merged => AttemptDecision::Kept,
        Attempted::RolledBack => AttemptDecision::RolledBack,
        Attempted::NoImprovement => AttemptDecision::NoImprovement,
        Attempted::NoChanges => AttemptDecision::NoChanges,
        Attempted::NotStaged => AttemptDecision::Nothing,
    };
    ctx.eng.attempt.record(decision, fresh, &ratchet, signature);
    crate::core::ratchet::save(&ctx.dir, &ctx.eng.attempt.state)?;
    ctx.publish();
    Ok(out)
}

/// Close the open span: forget the tip and DELETE the branches it accumulated.
///
/// `spoken_for` is the one ref git has already decided about — `finalize_session` deletes it on a
/// keep and deliberately KEEPS it for inspection on a rollback, and `stage_session` keeps it on a
/// conflict — so this must not second-guess it. Every other entry is an intermediate span branch
/// whose commits are reachable either from base (kept) or from that surviving tip (rolled back), so
/// deleting it loses nothing.
///
/// ⛔ Leaving them would not be harmless once a span is longer than one session: `create_branch`
/// opens with `git branch -D`, so the NEXT run's session-1..N would silently eat same-named refs,
/// and the stale-span detection has no way to tell a merged leftover from a stranded span. The
/// shipped loop got away with `span_branches.clear()` because it only ever held ONE branch.
fn clear_span(ctx: &mut LoopState, spoken_for: Option<&str>) {
    let branches = std::mem::take(&mut ctx.ext.get::<RLTState>().git.span_branches);
    for br in &branches {
        if Some(br.as_str()) != spoken_for {
            crate::git::delete_branch(&ctx.dir, br);
        }
    }
    ctx.ext.get::<RLTState>().git.span_tip = None;
}

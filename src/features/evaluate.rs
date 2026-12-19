//! The verify feature group: the decomposed EVALUATE-stage handlers (on_evaluate).

use anyhow::Result;
use crate::backend::worker::SessionOutcome;
use crate::loop_engine::{RLTScratch, RLTState, Flow, Handler, LifecycleEvent, LoopState, indent};

/// The early ENFORCED memory floor — FIRST on on_evaluate, BEFORE any verifying, so the session's facts
/// survive a later panic (R1). Sets `scratch.mem_folded` for the post-evaluator refine fold in ATTEMPT.
pub struct FloorFold;
impl Handler for FloorFold {
    fn run(&self, ctx: &mut LoopState) -> Result<Flow> {
        let outcome = ctx.scratch.get::<RLTScratch>().outcome.clone().expect("LaunchWorker set scratch.outcome");
        ctx.scratch.get::<RLTScratch>().mem_folded = fold_memory_floor(ctx, &outcome);
        Ok(Flow::Continue)
    }
    fn name(&self) -> &'static str {
        "FloorFold"
    }
}

// The rate-limit exit (`RateLimitBackoff`) lives in `features::backoff` (A-18).

/// Snapshot the pre-atom (base) evaluator truth so a ATTEMPT rollback can restore it (W5). Runs only past
/// the rate-limit exit — exactly like the old `pre_cycle_goals` snapshot after the rate-limit return.
/// Auto-commit the worker's tracked edits on the session branch (GIT_REDESIGN: rlt owns git, the
/// worker never runs git). Runs after the worker (on_run) and the rate-limit check, BEFORE staging
/// (StageSpan/StageMerge) — the session branch is still checked out here, so the commit lands on it
/// and the subsequent merge picks it up. Best-effort → Continue; skipped cleanly when isolation
/// produced no session branch. Runs on skip AND verified atoms (both stage the branch's work).
pub struct GitAutoCommit;
impl Handler for GitAutoCommit {
    fn run(&self, ctx: &mut LoopState) -> Result<Flow> {
        if let Some(br) = ctx.ext.get::<RLTState>().git.session_branch.clone() {
            let step = ctx.cur_atom.clone().expect("PickAtom set cur_atom");
            let msg = format!("rlt: session {} ({}) on {}", ctx.session, step.name, step.agent);
            if crate::git::auto_commit_tracked(&ctx.dir, &msg) {
                eprintln!("  [git] rlt committed the worker's edits on {br}");
            }
        }
        Ok(Flow::Continue)
    }
    fn name(&self) -> &'static str {
        "GitAutoCommit"
    }
}

pub struct SnapshotGoals;
impl Handler for SnapshotGoals {
    fn run(&self, ctx: &mut LoopState) -> Result<Flow> {
        ctx.scratch.get::<RLTScratch>().pre_cycle_goals = ctx.eng.snapshot_goal_state();
        Ok(Flow::Continue)
    }
    fn name(&self) -> &'static str {
        "SnapshotGoals"
    }
}

/// The `stage_only` path (§5.7): no evaluators — keep the branch, extend the span tip, run ceilings only.
/// Runs on a skip atom (an internal guard makes it a no-op on a verified atom, where StageMerge/RunEvaluators
/// take over). Sets `scratch.res` (ceilings-only) and leaves `scratch.staged = None`.
pub struct StageSpan;
impl Handler for StageSpan {
    fn run(&self, ctx: &mut LoopState) -> Result<Flow> {
        if !ctx.scratch.get::<RLTScratch>().stage_only {
            return Ok(Flow::Continue);
        }
        ctx.emit(LifecycleEvent::Staging);
        let iso = &ctx.cfg.session_isolation;
        let vetoed = ctx.dir.join(&iso.red_file).exists();
        let red_file = iso.red_file.clone();
        let sb = ctx.ext.get::<RLTState>().git.session_branch.clone();
        if vetoed {
            eprintln!("  [span] session #{} VETOED (red_file) → work discarded, not staged", ctx.session);
            crate::git::remove_file(&ctx.dir, &red_file);
            // leave the branch orphaned; the span tip is unchanged.
        } else if let Some(br) = sb {
            let base = crate::features::inject::base_ref(ctx);
            let empty = crate::git::branch_has_no_new_commits(&ctx.dir, &base, &br);
            ctx.scratch.get::<RLTScratch>().span_empty = empty;
            let what = if empty { "changed nothing; " } else { "" };
            eprintln!("  [span] session #{} {what}staged on {br} (stage_only) — nothing merged yet", ctx.session);
            let git = &mut ctx.ext.get::<RLTState>().git;
            git.span_tip = Some(br.clone());
            git.span_branches.push(br);
        }
        // ceilings only (no evaluators ran) — until reads stale state and cannot fire, ceilings can.
        let step = ctx.cur_atom.clone().expect("PickAtom set cur_atom");
        let rs = ctx.run_state();
        let res = ctx.eng.run_atom(&ctx.dir, &rs, ctx.ruler, &ctx.evaluator_model, ctx.evaluator_timeout, &step.name, Some(ctx.session), true, ctx.cfg.run_isolation());
        ctx.scratch.get::<RLTScratch>().res = Some(res);
        ctx.scratch.get::<RLTScratch>().staged = None;
        ctx.publish();
        Ok(Flow::Continue)
    }
    fn name(&self) -> &'static str {
        "StageSpan"
    }
}

/// A VERIFIED atom only (bypassed on a skip atom): stage the merge so the evaluators test the MERGED tree.
/// Sets `scratch.staged`.
pub struct StageMerge;
impl Handler for StageMerge {
    fn run(&self, ctx: &mut LoopState) -> Result<Flow> {
        let red_file = ctx.cfg.session_isolation.red_file.clone();
        let iso_base = ctx.ext.get::<RLTState>().git.iso_base.clone();
        let staged = ctx.ext.get::<RLTState>().git.session_branch.clone().map(|br| {
            let s = crate::git::stage_session(&ctx.dir, &iso_base, &br, &red_file);
            (br, s)
        });
        ctx.scratch.get::<RLTScratch>().staged = staged;
        Ok(Flow::Continue)
    }
    fn runs_on_skip(&self) -> bool {
        false
    }
    fn name(&self) -> &'static str {
        "StageMerge"
    }
}

/// A VERIFIED atom only (bypassed on a skip atom): run the run-set evaluators against the staged tree, count
/// their spend against the ceilings + the ruler's per-agent tally. Sets `scratch.res`.
pub struct RunEvaluators;
impl Handler for RunEvaluators {
    fn run(&self, ctx: &mut LoopState) -> Result<Flow> {
        let step = ctx.cur_atom.clone().expect("PickAtom set cur_atom");
        if let Some(why) = crate::os::disk::run_shortfall(ctx.cfg.min_free_disk, &ctx.dir) {
            return Ok(Flow::Stop(ctx.disk_halt(&why)));
        }
        eprintln!("  running evaluators…");
        ctx.emit(LifecycleEvent::Evaluate);
        let rs = ctx.run_state();
        // §12: evaluators run in a kernel jail — a confined worker could otherwise rewrite
        // rlt/evaluators/*.sh (in its writable cwd) and escape through rlt's unconfined run.
        // §2.5: the tier is the RUN's, never `step.isolation`. An evaluator is an evaluator, not the
        // worker: taking the atom's tier let an evaluator fired from an `isolation: none` atom run
        // unconfined inside a run that sandboxes elsewhere, and dragged the atom's `readonly:` list
        // — which names exactly the paths an evaluator most needs to execute — in with it.
        let res = ctx.eng.run_atom(&ctx.dir, &rs, ctx.ruler, &ctx.evaluator_model, ctx.evaluator_timeout, &step.name, Some(ctx.session), false, ctx.cfg.run_isolation());
        // §5.6: evaluator spend counts against the ceilings — and against the RULER's per-agent tally.
        ctx.charge_ruler(&res.evaluator_usage);
        eprint!("{}", indent(&ctx.eng.scoreboard()));
        let tier = ctx.cfg.run_isolation();
        crate::features::evidence::keep(ctx, Some(ctx.session), &res.fresh_evaluations, tier);
        ctx.scratch.get::<RLTScratch>().res = Some(res);
        ctx.publish();
        Ok(Flow::Continue)
    }
    fn runs_on_skip(&self) -> bool {
        false
    }
    fn name(&self) -> &'static str {
        "RunEvaluators"
    }
}

/// The early ENFORCED memory floor (so the session's facts survive a later panic). Writes a
/// mechanical session-start note to LOG.md before any verifying runs.
pub fn fold_memory_floor(ctx: &mut LoopState, outcome: &SessionOutcome) -> bool {
    if ctx.cfg.memory.enabled && crate::loop_engine::keeps_memory(ctx) && !outcome.rate_limited {
        let scoreboard_now = ctx.eng.scoreboard();
        let ended = crate::util::now_epoch();
        let body = crate::core::memory::mechanical_note(
            outcome.exit_code,
            outcome.killed_by_watchdog,
            outcome.rate_limited,
            outcome.duration_secs,
            ended.saturating_sub(outcome.duration_secs),
            ended,
            &scoreboard_now,
            &[],
        );
        ctx.dash.memory_bytes = crate::core::memory::append_entry(
            &ctx.dir,
            ctx.session,
            "session-start",
            &body,
            ctx.cfg.memory.max_kb,
        );
        ctx.publish();
        true
    } else {
        false
    }
}

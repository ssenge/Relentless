//! The step engine: run the run-set evaluators, fold evaluations into the evaluators, evaluate done/abort.
//!
//! This is the evaluator logic the loop calls once per STEP (after a worker session exits). `rlt plan`
//! exercises it for a single dry-run step. There is NO recheck caching — every run-set evaluator runs
//! every step (§5.5's ponytail note); `stage_only` is the only lever, and the caching upgrade path
//! is ROADMAP #8, landing INSIDE [`Engine::run_evaluators`] and nowhere else.

use crate::backend::AgentBackend;
use crate::core::evaluator;
use crate::core::model::{Evaluator, Lifecycle, Evaluation};
use crate::core::stop::{self, StopContext};
use anyhow::Result;
use std::path::Path;

/// Evaluate a done/abort expression, treating an evaluation error as "not satisfied" but logging it
/// once so a loop that never stops (or never aborts) is diagnosable.
fn eval_or_log(expr: &str, ctx: &StopContext, which: &str) -> bool {
    match stop::evaluate(expr, ctx) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("  ⚠ {which} `{expr}` failed to evaluate this step ({e}) — treating as false");
            false
        }
    }
}

/// The longest `{{reason}}` we will emit. A rationale is worker-influenced (a `blocked` detector
/// echoes a line the worker wrote), and it lands in an operator's terminal, a push notification and
/// a command line — all of which have opinions about length. `core::memory` already caps and
/// control-strips every worker string it ingests; this is the same discipline on the notify path.
const REASON_MAX_CHARS: usize = 400;

/// One safe, single-LINE reason: control characters removed, whitespace collapsed, length capped.
/// Falls back to `fallback` (the expression text) if sanitizing leaves nothing — an empty
/// notification looks delivered and says nothing, which is worse than a terse one.
///
/// Quoting for the shell happens later and separately (`features::notify::shq`); this is about the
/// string being READABLE and honest, not about it being safe to execute.
///
/// `pub(crate)` because the halt ping must put the `abort_if` EXPRESSION through the identical rule
/// before comparing it with this function's echo of it — see `features::notify::halt_ping`.
/// IDEMPOTENT, which is what makes that comparison sound: sanitizing an already-sanitized string is
/// a no-op (no control chars or runs of whitespace left, and the cap is already applied).
pub(crate) fn sanitize_reason(text: &str, fallback: &str) -> String {
    // `split_whitespace` already collapses \n and \t; the filter catches the rest (ESC, BEL, and
    // the C1 range — an untrusted string that can repaint or retitle the operator's terminal).
    let cleaned: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let cleaned = if cleaned.is_empty() { fallback.split_whitespace().collect::<Vec<_>>().join(" ") } else { cleaned };
    match cleaned.char_indices().nth(REASON_MAX_CHARS) {
        // truncate on a CHAR boundary — `char_indices` gives one by construction, so this cannot
        // panic on a multi-byte rationale.
        Some((byte, _)) => format!("{}…", &cleaned[..byte]),
        None => cleaned,
    }
}

/// Outcome of evaluating the run after a step.
#[derive(Debug, Default)]
pub struct CycleResult {
    /// the Definition of Done fired (success — exit 0).
    pub stop: bool,
    /// the abort guard fired (giving up — exit 3).
    pub halt: bool,
    pub halt_reason: Option<String>,
    /// the NON-TERMINAL signal (STUCK_NOTIFY §8.2): `Some(reason)` = `notify_if` is true THIS step.
    /// It never sets `stop`/`halt` — a stuck loop keeps running; a human is a side-channel, not a
    /// attempt. `reason` is the one-line `{{reason}}` string (see [`Engine::notify_reason`]).
    pub notify: Option<String>,
    /// per-evaluator changes this step (feeds the LLM summarizer).
    pub deltas: Vec<GoalDelta>,
    /// the evaluations an evaluator actually PRODUCED this step (name + evaluation), in evaluator order. The ATTEMPT
    /// stamps and appends these to `evaluations.jsonl` (§5.8); a `stage_only` step produces none.
    pub fresh_evaluations: Vec<(String, Evaluation)>,
    /// what each ruler call the rubric evaluators made this step reported (§5.6) — charged by the loop to
    /// the run ceilings and the usage record. Script and native evaluators make no call.
    pub evaluator_usage: Vec<crate::usage::Usage>,
}

/// What changed for one evaluator across a step. The summarizer turns these into prose.
#[derive(Debug, Clone)]
pub struct GoalDelta {
    pub id: String,
    pub before_value: f64,
    pub after_value: f64,
    pub before_state: Lifecycle,
    pub after_state: Lifecycle,
    pub rationale: String,
}

impl GoalDelta {
    pub fn changed(&self) -> bool {
        self.before_value != self.after_value || self.before_state != self.after_state
    }
    pub fn line(&self) -> String {
        let state = if self.before_state != self.after_state {
            format!("{:?}→{:?}", self.before_state, self.after_state)
        } else {
            format!("{:?}", self.after_state)
        };
        if self.before_value != self.after_value {
            format!("{}: {}→{} [{}] {}", self.id, self.before_value, self.after_value, state, self.rationale)
        } else {
            format!("{}: {} [{}] {}", self.id, self.after_value, state, self.rationale)
        }
    }
}

/// Run-level facts the done/abort expressions reference (budget, dollar cost, iteration cap, wall).
#[derive(Debug, Clone, Copy, Default)]
pub struct RunState {
    pub tokens_spent: u64,
    pub budget_total: Option<u64>,
    pub cost_spent: f64,
    pub cost_limit: Option<f64>,
    pub sessions_done: u32,
    pub max_sessions: Option<u32>,
    pub wall_secs: f64,
    pub human_wait_secs: f64,
    /// seconds spent waiting out rate limits (A-18) — excluded from `work_time` like human wait.
    pub rate_limit_wait_secs: f64,
}

pub struct Engine {
    /// the RUN-SET: every evaluator that can execute this run (done_if ∪ abort_if ∪ invariants ∪ every
    /// if-condition, §5.3). Each carries its `in_dod`/`invariant` membership.
    pub evaluators: Vec<Evaluator>,
    /// the Definition of Done (success stop).
    ///
    /// `None` = **there is no DoD** — the Rust driver path, where flow lives in the driver's own
    /// `if`/`break` and nothing is declared to rlt (BUILD.md §3.6). An empty string cannot express
    /// that: it fails the expression parser. A `None` short-circuits the DoD read (`stop` is always
    /// false) and prints nothing in the scoreboard header.
    pub done_if: Option<String>,
    /// the giving-up guard.
    pub abort_if: Option<String>,
    /// the non-terminal notify guard (STUCK_NOTIFY §3). Same grammar, no effect on stop/halt.
    pub notify_if: Option<String>,
    /// the attempt's ratchet config + history — the in-memory state behind `rollbacks`,
    /// `consecutive_rollbacks`, `oscillating`, `ratchet_regressed` and `<evaluator>.ref`.
    pub attempt: crate::core::ratchet::Attempt,
    /// the evaluator groups (`sequence.groups`) the conditions' `(<group>)` subsets resolve against, and
    /// which of them the attempt evaluators as a unit ([`crate::core::groups`]).
    pub groups: crate::core::groups::Groups,
    /// the base branch the evaluators grade against — what a `scope: changed` metric evaluator measures
    /// since, and a native evaluator's diff is taken against. Set once the run resolved it; `None`
    /// (`rlt plan`, `rlt evaluator`) = `HEAD`.
    pub base: Option<String>,
}

/// The YAML path's evaluation store for a native evaluator's [`crate::core::model::EvaluatorCtx`]: this step's
/// run-set state, read by name.
///
/// ponytail: it does NOT run an unconsulted evaluator on demand the way the facade's cache does. It
/// cannot be reached: `evaluators::resolve` decides an evaluator's kind by FILE EXTENSION and has no way to
/// produce a `Native` one, so no YAML run has a native evaluator to build a ctx for. CEILING: if that
/// ever changes, a native evaluator asking about an evaluator that has not run this step gets a `failed`
/// evaluation rather than a fresh run. UPGRADE PATH: give `Engine` the same lazy cache the facade has,
/// once there is a second producer of `EvaluatorKind::Native`.
struct LastEvaluations<'a>(&'a [Evaluator]);

impl crate::core::model::EvaluatorSource for LastEvaluations<'_> {
    fn evaluation_for(&self, j: &Evaluator) -> Evaluation {
        self.0
            .iter()
            .find(|g| g.name == j.name)
            .and_then(|g| g.last_evaluation.clone())
            .unwrap_or_else(|| Evaluation::failed(format!("evaluator `{}` was not consulted this step", j.name)))
    }
}

/// A snapshot of one evaluator's per-step runtime state (see [`Engine::snapshot_goal_state`]).
#[derive(Debug, Clone)]
pub struct GoalRuntime {
    pub state: Lifecycle,
    pub last_evaluation: Option<Evaluation>,
    pub ever_met: bool,
}

impl Engine {
    /// Build from a resolved run-set + the DoD expressions. Validates the expressions up front so a
    /// typo fails at load, not 3 sessions into a run.
    pub fn new(
        evaluators: Vec<Evaluator>,
        done_if: Option<String>,
        abort_if: Option<String>,
        notify_if: Option<String>,
    ) -> Result<Self> {
        let groups = crate::core::groups::Groups::default();
        Self::with_attempt(evaluators, done_if, abort_if, notify_if, crate::core::ratchet::Attempt::default(), groups)
    }

    /// [`Engine::new`] with a ratchet and evaluator groups configured — the expressions are validated
    /// against both, so a `<evaluator>.ref` on an unratcheted evaluator or an unknown group fails at load.
    pub fn with_attempt(
        evaluators: Vec<Evaluator>,
        done_if: Option<String>,
        abort_if: Option<String>,
        notify_if: Option<String>,
        attempt: crate::core::ratchet::Attempt,
        groups: crate::core::groups::Groups,
    ) -> Result<Self> {
        for expr in [&done_if, &abort_if, &notify_if].into_iter().flatten() {
            stop::validate_with(expr, &evaluators, Some(&attempt), &groups)?;
        }
        Ok(Engine { evaluators, done_if, abort_if, notify_if, attempt, groups, base: None })
    }

    /// The one-line `{{reason}}` for a `notify_if` that just fired (STUCK_NOTIFY §5 / §12.3): the
    /// rationale of ONE evaluator named in the expression — evaluators reporting `met` are preferred over
    /// the rest, and the highest `value` wins inside that group — so a compound
    /// `stuck.value >= 85 OR blocked` reports the detector that is actually shouting rather than the
    /// one with the bigger scale. Falls back to the expression text when no named evaluator has a usable
    /// rationale: every named evaluator's rationale is empty, or the expression names only run-scalars
    /// (`over_iterations`, `wall_hours`).
    pub fn notify_reason(&self, expr: &str) -> String {
        let named = stop::evaluator_names(expr).unwrap_or_default();
        // MET FIRST, then value. Ranking on raw `value` alone is meaningless across evaluators: a
        // rubric scores 0–100 and a script scores 0–1, so a quiet `stuck` at 10/100 outranks a
        // FIRING `blocked` at 1/1 and the human is paged with the rationale of the detector that is
        // not complaining. `met` is the evaluator's own evaluation, not proof it made the expression true
        // (`stuck.value >= 50` can fire while the rubric's own `met` threshold of 85 is unmet), so
        // it is a heuristic — but it is the right one: among the evaluators an expression names, the
        // ones reporting trouble are the ones with something to say. The all-evaluators pass is the
        // fallback for exactly that threshold-mismatch case.
        //
        // `reduce` with a strict `>`, not `max_by`: `Iterator::max_by` returns the LAST of equal
        // maxima, and §12.3 pins ties to the FIRST in run-set order (the order the expression names
        // them). Both are deterministic; matching the spec is free and one less thing to debug.
        let pick = |met_only: bool| {
            self.evaluators
                .iter()
                .filter(|g| named.iter().any(|n| n == &g.name))
                .filter(|g| !met_only || g.met())
                .filter_map(|g| g.last_evaluation.as_ref().map(|v| (v.value.unwrap_or(0.0), v.rationale.trim())))
                .filter(|(_, r)| !r.is_empty())
                .reduce(|best, cur| if cur.0 > best.0 { cur } else { best })
        };
        let text = match pick(true).or_else(|| pick(false)) {
            Some((_, rationale)) => rationale,
            None => expr,
        };
        sanitize_reason(text, expr)
    }

    /// Run every run-set evaluator (unless `stage_only`), fold evaluations in, and evaluate done/abort
    /// against the current run-state.
    ///
    /// On a `stage_only` step NO evaluator runs (§5.5): evaluator state is untouched, `fresh_evaluations` and
    /// `evaluator_errors` are empty, so `any_evaluator_error` is honestly false and the DoD terms read their
    /// prior (non-firing) values — only the run-state ceilings can newly trip. `cwd` is the project
    /// root; `ruler`/`evaluator_model`/`timeout` are the run-level `evaluator:` block; `session`/`step`
    /// populate the evaluator env contract.
    #[allow(clippy::too_many_arguments)]
    pub fn run_step(
        &mut self,
        cwd: &Path,
        run: &RunState,
        ruler: &dyn AgentBackend,
        evaluator_model: &str,
        timeout: u64,
        step: &str,
        session: Option<u32>,
        stage_only: bool,
        isolation: crate::isolation::Isolation,
    ) -> CycleResult {
        let before: Vec<(f64, Lifecycle)> = self
            .evaluators
            .iter()
            .map(|g| (g.last_evaluation.as_ref().and_then(|v| v.value).unwrap_or(0.0), g.state))
            .collect();

        let mut evaluator_errors: Vec<String> = Vec::new();
        let mut fresh: Vec<(String, Evaluation)> = Vec::new();
        let mut evaluator_usage = Vec::new();
        if !stage_only {
            let evaluations = self.run_evaluators(cwd, ruler, evaluator_model, timeout, session, step, isolation);
            for (evaluator, (v, usage)) in self.evaluators.iter_mut().zip(evaluations) {
                evaluator_usage.extend(usage);
                if v.error.is_some() {
                    evaluator_errors.push(evaluator.name.clone());
                }
                fresh.push((evaluator.name.clone(), v.clone()));
                evaluator.apply(v);
            }
        }

        let deltas: Vec<GoalDelta> = self
            .evaluators
            .iter()
            .zip(before)
            .map(|(g, (bv, bs))| GoalDelta {
                id: g.name.clone(),
                before_value: bv,
                after_value: g.last_evaluation.as_ref().and_then(|v| v.value).unwrap_or(0.0),
                before_state: bs,
                after_state: g.state,
                rationale: g.last_evaluation.as_ref().map(|v| v.rationale.clone()).unwrap_or_default(),
            })
            .collect();

        let mut result = self.conditions_with_deltas(run, deltas, &evaluator_errors);
        result.fresh_evaluations = fresh;
        result.evaluator_usage = evaluator_usage;
        result
    }

    /// Run every run-set evaluator and return their evaluations POSITIONALLY (`evaluations[i]` belongs to
    /// `evaluators[i]`).
    ///
    /// # seam
    /// The single choke point through which every evaluator in a step runs: ROADMAP #8 (evaluator
    /// parallelism + result caching) lands INSIDE this function and nowhere else. `&self` (not
    /// `&mut`) because verifying is a pure read of evaluator state — the mutation stays in the caller,
    /// sequential and in order. Today it is a plain sequential map; the seam is the deliverable.
    #[allow(clippy::too_many_arguments)]
    fn run_evaluators(
        &self,
        cwd: &Path,
        ruler: &dyn AgentBackend,
        evaluator_model: &str,
        timeout: u64,
        session: Option<u32>,
        step: &str,
        isolation: crate::isolation::Isolation,
    ) -> Vec<(Evaluation, Option<crate::usage::Usage>)> {
        let src = LastEvaluations(&self.evaluators);
        self.evaluators
            .iter()
            .map(|g| {
                // `g.timeout` is the `evaluators:` block's per-evaluator override; `timeout` is the
                // run-level `evaluator.timeout`. Without this the override would parse and do nothing.
                let secs = g.timeout.unwrap_or(timeout);
                let (evaluation, usage) =
                    evaluator::run(&g.kind, &g.name, cwd, ruler, evaluator_model, "", secs, session, step, isolation, &src, self.base.as_deref());
                (evaluator::counted(g, evaluation), usage)
            })
            .collect()
    }

    /// Snapshot every evaluator's per-step RUNTIME state (everything `apply` mutates). Paired with
    /// [`restore_goal_state`] to undo a step's verifying when the rollback attempt discards a staged merge
    /// (§5.7 / W5) — so the engine never reports success on discarded work.
    pub fn snapshot_goal_state(&self) -> Vec<GoalRuntime> {
        self.evaluators
            .iter()
            .map(|g| GoalRuntime { state: g.state, last_evaluation: g.last_evaluation.clone(), ever_met: g.ever_met })
            .collect()
    }

    /// Restore a snapshot taken by [`snapshot_goal_state`]. No-op if the shape doesn't match.
    pub fn restore_goal_state(&mut self, snap: &[GoalRuntime]) {
        if snap.len() != self.evaluators.len() {
            return;
        }
        for (g, s) in self.evaluators.iter_mut().zip(snap) {
            g.state = s.state;
            g.last_evaluation = s.last_evaluation.clone();
            g.ever_met = s.ever_met;
        }
    }

    /// Re-evaluate done/abort against the CURRENT evaluator state without running any evaluators (no LLM
    /// cost). Used after a rollback restores base truth. No evaluator ran ⇒ `any_evaluator_error` is false.
    pub fn conditions_only(&self, run: &RunState) -> CycleResult {
        self.conditions_with_deltas(run, Vec::new(), &[])
    }

    /// Re-evaluate done/abort/notify for a cycle whose evaluators already ran, after the ATTEMPT moved its
    /// own state (`rollbacks`, `oscillating`, the ratchet). The evaluators that errored are re-derived
    /// from the cycle's fresh evaluations, so `any_evaluator_error` reads exactly as it did.
    pub fn reevaluate(&self, run: &RunState, res: &mut CycleResult) {
        let errors: Vec<String> =
            res.fresh_evaluations.iter().filter(|(_, v)| v.error.is_some()).map(|(n, _)| n.clone()).collect();
        let now = self.conditions_with_deltas(run, Vec::new(), &errors);
        res.stop = now.stop;
        res.halt = now.halt;
        res.halt_reason = now.halt_reason;
        res.notify = now.notify;
    }

    fn conditions_with_deltas(
        &self,
        run: &RunState,
        deltas: Vec<GoalDelta>,
        evaluator_errors: &[String],
    ) -> CycleResult {
        let ctx = StopContext {
            evaluators: &self.evaluators,
            evaluator_errors,
            tokens_spent: run.tokens_spent,
            budget_total: run.budget_total,
            cost_spent: run.cost_spent,
            cost_limit: run.cost_limit,
            sessions_done: run.sessions_done,
            max_sessions: run.max_sessions,
            wall_secs: run.wall_secs,
            human_wait_secs: run.human_wait_secs,
            rate_limit_wait_secs: run.rate_limit_wait_secs,
            attempt: Some(&self.attempt),
            groups: &self.groups,
        };
        // No `done_if` ⇒ never a DoD stop. That is the driver path: rlt is not told what "done"
        // means there, so it must never claim the run succeeded.
        let stop = self.done_if.as_deref().is_some_and(|d| eval_or_log(d, &ctx, "done_if"));
        let (halt, halt_reason) = match &self.abort_if {
            Some(expr) => {
                let h = eval_or_log(expr, &ctx, "abort_if");
                (h, if h { Some(expr.clone()) } else { None })
            }
            None => (false, None),
        };
        // Evaluated on the SAME evaluator snapshot as done/abort so a cycle cannot report an
        // inconsistent trio. NON-TERMINAL by construction: `notify` is a separate field, and no
        // branch below folds it into `stop`/`halt`.
        let notify = match &self.notify_if {
            Some(expr) if eval_or_log(expr, &ctx, "notify_if") => Some(self.notify_reason(expr)),
            _ => None,
        };
        CycleResult {
            stop,
            halt,
            halt_reason,
            notify,
            deltas,
            fresh_evaluations: Vec::new(),
            evaluator_usage: Vec::new(),
        }
    }

    /// Counts for the scoreboard header: (met, total) over the DoD-set — a run-set-only evaluator like
    /// `stalled` is machinery, not a goal, so it is not counted.
    pub fn tally(&self) -> (usize, usize) {
        let met = self.evaluators.iter().filter(|g| g.in_dod && g.met()).count();
        let total = self.evaluators.iter().filter(|g| g.in_dod).count();
        (met, total)
    }

    /// Plain-text scoreboard.
    pub fn scoreboard(&self) -> String {
        let (met, total) = self.tally();
        let mut out = match &self.done_if {
            Some(d) => format!("Goals: {met}/{total}   done_if: {d}\n"),
            None => format!("Goals: {met}/{total}\n"),
        };
        for g in &self.evaluators {
            out.push_str("  ");
            out.push_str(&g.scoreboard_line());
            if let Some(v) = &g.last_evaluation {
                if !v.rationale.is_empty() {
                    out.push_str(&format!("   — {}", v.rationale));
                }
            }
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{Evaluator, EvaluatorKind, Lifecycle, Evaluation};

    /// An evaluator that has never been graded — the state `Engine::new` validates against, and the
    /// state every detector is in on the baseline pass.
    fn unverified(name: &str, in_dod: bool) -> Evaluator {
        Evaluator {
            name: name.into(),
            kind: EvaluatorKind::Script { path: "true".into() },
            invariant: false,
            in_dod,
            timeout: None,
            ruler: None,
            state: Lifecycle::Pending,
            last_evaluation: None,
            ever_met: false,
            observe: false,
            yield_after: None,
            inline: None,
        }
    }

    /// A graded DoD-set goal. Passing `met: false` is what keeps the non-terminality assertions
    /// honest: a vacuously-satisfied `done_if` would set `stop` for reasons that have nothing to do
    /// with notify, and the test would pass while proving nothing.
    fn goal(name: &str, met: bool) -> Evaluator {
        let mut j = unverified(name, true);
        j.apply(Evaluation {
            met,
            value: Some(if met { 1.0 } else { 0.0 }),
            max: Some(1.0),
            target: 1.0,
            rationale: String::new(),
            evidence: vec![],
            error: None,
            mixed: false, vacuous: false, blocked_by: None, observed: None,
        });
        j
    }

    /// A stuck-detector: run-set only (`in_dod: false` — machinery, never a goal, §12.1), carrying
    /// the `value` the expression compares and the `rationale` that becomes `{{reason}}`.
    fn detector(name: &str, value: f64, rationale: &str) -> Evaluator {
        let mut j = unverified(name, false);
        j.apply(Evaluation {
            met: value > 0.0,
            value: Some(value),
            max: Some(100.0),
            target: 100.0,
            rationale: rationale.into(),
            evidence: vec![],
            error: None,
            mixed: false, vacuous: false, blocked_by: None, observed: None,
        });
        j
    }

    /// The engine under test: an unmet DoD plus a guard that cannot trip on a default `RunState`,
    /// so `stop`/`halt` are false unless the thing under test moves them.
    fn engine(evaluators: Vec<Evaluator>, notify_if: Option<&str>) -> Engine {
        Engine::new(evaluators, Some("all_goals".into()), Some("over_iterations".into()), notify_if.map(String::from))
            .expect("the test engine's expressions must validate")
    }

    /// One cycle's evaluation without running a single evaluator (no subprocess, no ruler) — the same
    /// entry point the rollback attempt uses to re-derive a cycle from kept evaluator state.
    fn cycle(eng: &Engine) -> CycleResult {
        eng.conditions_only(&RunState::default())
    }

    /// THE feature, in one assertion (§2.1/§8.2): a fired `notify_if` is PURE SIGNAL. If this
    /// regresses, rlt has silently become the thing it exists to avoid — a loop that halts to ask a
    /// human. The reason travels on its own field; `stop`/`halt` do not move.
    #[test]
    fn a_fired_notify_if_is_non_terminal_the_loop_keeps_running() {
        let eng = engine(
            vec![goal("feature", false), detector("stuck", 92.0, "no evaluator moved in 5 sessions")],
            Some("stuck.value >= 85"),
        );
        let res = cycle(&eng);
        assert_eq!(res.notify.as_deref(), Some("no evaluator moved in 5 sessions"), "the detector's rationale is the reason");
        assert!(!res.stop, "notify is not success — it must never satisfy the Definition of Done");
        assert!(!res.halt, "notify is not abort — the loop KEEPS RUNNING while a human is pinged");
        assert!(res.halt_reason.is_none(), "nothing halted, so there is no halt reason to report");

        // the same detector below its threshold pings nobody.
        let quiet = engine(
            vec![goal("feature", false), detector("stuck", 40.0, "still moving")],
            Some("stuck.value >= 85"),
        );
        assert!(cycle(&quiet).notify.is_none(), "notify_if false ⇒ no signal at all");
    }

    /// §5/§12.3: under a compound guard, `{{reason}}` is the rationale of whichever NAMED detector
    /// is shouting loudest — highest `value`. Not the first one listed, and not the loudest evaluator
    /// in the run-set, or a `stuck.value >= 85 OR blocked` ladder would report the wrong stage.
    #[test]
    fn the_reason_comes_from_the_highest_value_evaluator_named_in_the_expression() {
        let expr = "stuck.value >= 85 OR blocked";

        // `stuck` (92) outranks `blocked` (1) even though `blocked` comes first in the run-set…
        let eng = engine(
            vec![
                goal("feature", false),
                detector("blocked", 1.0, "waiting on a prod credential"),
                detector("stuck", 92.0, "values flat for 5 sessions"),
                // …and a LOUDER evaluator the expression does not name must not supply the reason.
                detector("coverage", 100.0, "coverage is fine"),
            ],
            Some(expr),
        );
        assert_eq!(cycle(&eng).notify.as_deref(), Some("values flat for 5 sessions"));

        // the ranking is by VALUE, not position: flip the numbers, keep the order, get the other one.
        let flipped = engine(
            vec![
                goal("feature", false),
                detector("blocked", 99.0, "waiting on a prod credential"),
                detector("stuck", 90.0, "values flat for 5 sessions"),
            ],
            Some(expr),
        );
        assert_eq!(cycle(&flipped).notify.as_deref(), Some("waiting on a prod credential"));
    }

    /// §12.3 step 4 — the reason is never empty, so a detector with nothing to say falls back to
    /// the expression text: "why did I get paged" must always be answerable. Two shapes reach it —
    /// an evaluator that ran and said nothing, and an evaluator that has not run yet (the baseline pass).
    #[test]
    fn an_evaluator_with_no_usable_rationale_falls_back_to_the_expression_text() {
        let silent = engine(
            vec![goal("feature", false), detector("stuck", 92.0, "   ")],
            Some("stuck.value >= 85"),
        );
        assert_eq!(cycle(&silent).notify.as_deref(), Some("stuck.value >= 85"), "whitespace is not a rationale");

        // never graded: `NOT stuck` still fires (an unverified evaluator is not met) and there is no
        // evaluation to read a rationale from.
        let fresh = engine(vec![goal("feature", false), unverified("stuck", false)], Some("NOT stuck"));
        assert_eq!(cycle(&fresh).notify.as_deref(), Some("NOT stuck"));
    }

    /// §12.3: the reason lands in LINE-ORIENTED sinks (ntfy, a `>> log` tail, a push notification)
    /// and a rationale is free-form LLM prose that routinely wraps. Every interior break is
    /// collapsed before it can truncate the message or corrupt the sink.
    #[test]
    fn the_reason_is_always_a_single_line() {
        let rationale = "goal values flat since session 3.\nThe diff churns over the same\r\n  two files.\n";
        let eng = engine(vec![goal("feature", false), detector("stuck", 90.0, rationale)], Some("stuck.value >= 85"));
        let reason = cycle(&eng).notify.expect("notify_if fired");
        assert!(!reason.contains('\n'), "no newline may survive: {reason:?}");
        assert!(!reason.contains('\r'), "not a CR either — CRLF prose is the common case: {reason:?}");
        assert_eq!(reason, "goal values flat since session 3. The diff churns over the same two files.");
    }

    /// §8.1/§12.1: a `notify_if` naming an evaluator outside the run-set is a STARTUP error, not a
    /// surprise three sessions into an overnight run — the exact treatment `abort_if` already gets.
    /// (In production `assemble` puts `notify_if`'s evaluators INTO the run-set; this is the guard for
    /// when a name still fails to resolve.)
    #[test]
    fn engine_new_refuses_a_notify_if_naming_an_evaluator_outside_the_run_set() {
        let run_set = || vec![goal("feature", false)];

        // `.map(|_| ())` only so the failure path is printable — `Engine` is not `Debug`.
        let err = format!(
            "{:#}",
            Engine::new(run_set(), Some("all_goals".into()), None, Some("stuck.value >= 85".into()))
                .map(|_| ())
                .expect_err("an unresolvable notify_if must not build an Engine")
        );
        assert!(err.contains("unknown evaluator `stuck`"), "the error must name the evaluator that is missing: {err}");
        assert!(err.contains("stuck.value >= 85"), "…and quote the offending expression back: {err}");

        // identical treatment for the terminal twin — this is a mirror, not a new policy.
        assert!(Engine::new(run_set(), Some("all_goals".into()), Some("stuck".into()), None).is_err());

        // …and the very same expression builds clean once the detector IS in the run-set.
        let mut with_detector = run_set();
        with_detector.push(unverified("stuck", false));
        assert!(Engine::new(with_detector, Some("all_goals".into()), None, Some("stuck.value >= 85".into())).is_ok());
    }

    /// §12.7 row 4 / §12.8: with no `notify_if`, `CycleResult.notify` is `None` on EVERY cycle —
    /// including the one that succeeds and the one that halts. The field means exactly one thing,
    /// "notify_if fired this step"; success is not a cry for help ("ping me when the run ends" is
    /// spelled `hooks.on_stop`), and the terminal halt ping (§8.5) is keyed off `halt` by the
    /// delivery handler, not smuggled into this field.
    #[test]
    fn without_notify_if_no_cycle_ever_notifies() {
        let running = engine(vec![goal("feature", false), detector("stuck", 99.0, "hopelessly stuck")], None);
        let res = cycle(&running);
        assert!(res.notify.is_none(), "a detector pinned at 99 is silent when no notify_if reads it");
        assert!(!res.stop && !res.halt);

        let succeeded = engine(vec![goal("feature", true)], None);
        let res = cycle(&succeeded);
        assert!(res.stop, "the DoD is met");
        assert!(res.notify.is_none(), "reaching the DoD is not a notification");

        let over = RunState { sessions_done: 3, max_sessions: Some(3), ..RunState::default() };
        let res = engine(vec![goal("feature", false)], None).conditions_only(&over);
        assert!(res.halt, "the abort guard tripped");
        assert!(res.notify.is_none(), "an abort_if halt does not set `notify` — that is the handler's job");
    }

    /// §12.3's tie-break, which `Iterator::max_by` gets backwards (it returns the LAST of equal
    /// maxima). Two detectors, same `value`, both with a rationale: the FIRST in run-set order wins.
    /// Run-set order is the order the expression names them, so this is the tie-break a reader of
    /// `blocked OR escalated` would predict.
    #[test]
    fn a_tie_on_value_goes_to_the_first_evaluator_in_run_set_order() {
        let eng = engine(
            vec![
                goal("feature", false),
                detector("blocked", 1.0, "first — a human must unblock this"),
                detector("escalated", 1.0, "second — should lose the tie"),
            ],
            Some("blocked OR escalated"),
        );
        assert_eq!(cycle(&eng).notify.as_deref(), Some("first — a human must unblock this"));

        // …and it really is ORDER, not the name: flip the run-set and the other one wins.
        let flipped = engine(
            vec![
                goal("feature", false),
                detector("escalated", 1.0, "second — should lose the tie"),
                detector("blocked", 1.0, "first — a human must unblock this"),
            ],
            Some("blocked OR escalated"),
        );
        assert_eq!(cycle(&flipped).notify.as_deref(), Some("second — should lose the tie"));
    }

    /// §12.10b — the halt ping enriches the bare `abort_if` expression with the winning evaluator's
    /// rationale, so "stop + notify" delivers the blocker rather than a config line. A ceiling-only
    /// expression names no evaluator and must come back UNCHANGED (that is §8.5's contract, and the e2e
    /// asserts the exact `over_iterations` line).
    #[test]
    fn the_halt_reason_carries_the_blocker_but_a_ceiling_stays_bare() {
        let eng = engine(
            vec![goal("feature", false), detector("blocked", 1.0, "BLOCKED: need the prod deploy key")],
            None,
        );
        assert_eq!(
            eng.notify_reason("blocked OR over_iterations"),
            "BLOCKED: need the prod deploy key",
            "a named evaluator with a rationale supplies the detail the handler appends"
        );
        assert_eq!(
            eng.notify_reason("over_budget OR wall_hours >= 8"),
            "over_budget OR wall_hours >= 8",
            "a ceiling-only expression names no evaluator — echo it back so the handler leaves it bare"
        );
    }

    /// §12.3 — MET FIRST, and only then by value. Evaluator `value`s are on scales the evaluators choose
    /// (a rubric grades 0–100, a script answers 0–1), so ranking on the raw number alone pages the
    /// human with the rationale of the detector that is NOT complaining. This is the exact shape of
    /// the docs' flagship expression, and the reason the whole feature delivered the opposite of the
    /// truth: `blocked` fires at 1/1 and loses to a quiet `stuck` sitting at 10/100.
    #[test]
    fn a_firing_detector_outranks_a_louder_quiet_one_across_incomparable_scales() {
        let eng = engine(
            vec![
                goal("feature", false),
                detector_unmet("stuck", 10.0, "loop is progressing normally"),
                detector("blocked", 1.0, "MISSING CREDENTIAL: I need the prod deploy key"),
            ],
            Some("stuck.value >= 85 OR blocked"),
        );
        assert_eq!(
            cycle(&eng).notify.as_deref(),
            Some("MISSING CREDENTIAL: I need the prod deploy key"),
            "the 1/1 evaluator that MADE the expression true must win over a 10/100 evaluator that did not"
        );

        // The all-evaluators fallback still has to answer "why was I paged". `met` is the evaluator's own
        // rubric, not proof it made the expression true — `stuck.value >= 50` fires while a rubric
        // whose `met` bar is 85 stays unmet — so an expression that names NO met evaluator must still
        // produce that evaluator's rationale rather than falling through to the bare expression text.
        let threshold_mismatch = engine(
            vec![goal("feature", false), detector_unmet("stuck", 60.0, "values drifting, nothing landed")],
            Some("stuck.value >= 50"),
        );
        assert_eq!(cycle(&threshold_mismatch).notify.as_deref(), Some("values drifting, nothing landed"));
    }

    /// `{{reason}}` is worker-INFLUENCED text (the `blocked` detector echoes a line the worker wrote)
    /// that lands in an operator's terminal, a push notification and a `sh -c` command line.
    /// `core::memory` already control-strips and caps every worker string it ingests; [`sanitize_reason`]
    /// is that same discipline on the notify path, and this pins all four of its jobs.
    #[test]
    fn a_worker_authored_rationale_cannot_repaint_the_terminal_or_run_off_the_end() {
        // STRIPPED, not escaped: this rationale would clear the operator's screen (ESC[2J ESC[H),
        // ring the bell (BEL) and start a colour run via the C1 CSI — all from worker-authored text.
        let hostile = "\u{1b}[2J\u{1b}[Hall\u{7} is\t\t fine\u{9b}31m";
        let eng = engine(vec![goal("f", false), detector("stuck", 90.0, hostile)], Some("stuck.value >= 85"));
        let got = cycle(&eng).notify.expect("notify_if fired");
        assert!(!got.chars().any(char::is_control), "no control char may survive: {got:?}");
        assert_eq!(got, "[2J[Hall is fine31m", "…and the runs of whitespace collapse to one space");

        // Capped — and the cut lands on a CHAR boundary. A 600-char multi-byte rationale is where a
        // naive `&s[..400]` panics, which would turn a notification into a dead loop.
        let long = engine(vec![goal("f", false), detector("stuck", 90.0, &"é".repeat(600))], Some("stuck.value >= 85"));
        let got = cycle(&long).notify.expect("notify_if fired");
        assert_eq!(got.chars().count(), 401, "400 chars plus the ellipsis that says it was cut");
        assert!(got.ends_with('…') && got.starts_with("éé"));

        // A rationale that is ENTIRELY control characters sanitizes to nothing. Delivering an empty
        // `curl -d ''` is a notification that looks sent and says nothing — fall back to the
        // expression, the same answer an empty rationale already gets.
        let blank = engine(vec![goal("f", false), detector("stuck", 90.0, "\u{1b}\u{7}\0")], Some("stuck.value >= 85"));
        assert_eq!(cycle(&blank).notify.as_deref(), Some("stuck.value >= 85"));
    }

    /// The ATTEMPT moves its own state after the evaluators ran, so a cycle's evaluation is re-read against
    /// it: `rollbacks` in `abort_if` fires on the attempt that made it true, not one cycle later — and
    /// `any_evaluator_error` survives the re-read, because it is re-derived from the fresh evaluations.
    #[test]
    fn reevaluate_reads_the_attempt_state_the_attempt_just_moved() {
        use crate::core::ratchet::AttemptDecision;
        let mut eng = Engine::new(vec![goal("feature", false)], Some("all_goals".into()), Some("rollbacks >= 2".into()), None)
            .expect("the attempt terms validate");
        let mut res = cycle(&eng);
        res.fresh_evaluations = vec![("feature".into(), Evaluation::failed("boom"))];
        eng.attempt.record(AttemptDecision::RolledBack, &res.fresh_evaluations, &[], vec!["feature".into()]);
        eng.reevaluate(&RunState::default(), &mut res);
        assert!(!res.halt, "one rollback is under the guard");
        eng.attempt.record(AttemptDecision::RolledBack, &res.fresh_evaluations, &[], vec!["feature".into()]);
        eng.reevaluate(&RunState::default(), &mut res);
        assert!(res.halt, "the second rollback trips `rollbacks >= 2`");
        assert_eq!(res.halt_reason.as_deref(), Some("rollbacks >= 2"));

        let errs = Engine::new(vec![goal("feature", false)], Some("all_goals".into()), Some("any_evaluator_error".into()), None).unwrap();
        errs.reevaluate(&RunState::default(), &mut res);
        assert!(res.halt, "the errored fresh evaluation still reads as `any_evaluator_error`");
    }

    /// A detector that is LOUD but NOT firing — `met: false` with a non-zero `value`. `detector()`
    /// cannot express this (it derives `met` from `value > 0.0`), which is exactly why the raw-value
    /// ranking bug survived a six-test module: every named evaluator in those tests is met, so the
    /// met-first pass and the value-only pass agree and the difference is invisible.
    fn detector_unmet(name: &str, value: f64, rationale: &str) -> Evaluator {
        let mut j = unverified(name, false);
        j.apply(Evaluation {
            met: false,
            value: Some(value),
            max: Some(100.0),
            target: 100.0,
            rationale: rationale.into(),
            evidence: vec![],
            error: None,
            mixed: false, vacuous: false, blocked_by: None, observed: None,
        });
        j
    }
}

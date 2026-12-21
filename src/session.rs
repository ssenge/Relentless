//! One atom's session: the lifecycle every agent atom goes through when a run hands it to [`step_once`] (the facade's
//! `Relentless::run`, which every atom of a term reaches through the executor, [`crate::exec`]):
//!
//! ```text
//!   INJECT    the atom handed in → state + steering → the worker's prompt
//!   RUN       the fresh worker for THIS atom's (agent, model, effort) — the ONE stochastic stage
//!   EVALUATE  rlt runs the run-set evaluators itself, externally, against the (staged) filesystem
//!   ATTEMPT   keep / roll back / stage the span · check the run's goal / abort_if
//! ```
//!
//! Each stage is a hook of the lifecycle registry ([`Lifecycle`]); rlt's own features are its handlers.

use crate::bus::{Bus, Command};
use anyhow::Result;
use std::path::PathBuf;
use std::time::Duration;

/// The worker's ENTIRE pushed input. The full brief is composed into `rlt/private/INSTRUCTIONS.md`
/// every session and the worker is pointed at it — this kills the argv size ceiling AND the
/// argv-parse fragility (a huge `-p` value that could start with `-`), and makes the exact context
/// the worker saw inspectable on disk. The path is RELATIVE so it resolves from the worker's cwd
/// (the project dir) on every backend (Claude/Copilot `-p`, Codex positional) with no per-backend
/// special-casing — it is just a short, dash-free prompt value. It names the session and atom: a session
/// forked or resumed from an earlier atom's must see that a new brief began, or it answers from memory.
pub fn instructions_pointer(session: u32, step: &str) -> String {
    format!(
        "Read the file `rlt/private/INSTRUCTIONS.md` in full and follow it — it is your complete brief for session \
         {session}, atom `{step}`."
    )
}

/// How much of what is new a continued session's opening message carries; the rest is in its brief.
const NEWS_LIMIT: usize = 4_000;

/// The worker's opening message: the pointer to its brief, and for a session that continues its own (`news`
/// set) what is new for this attempt. Such a session takes the brief for one it read before and skims it, so
/// what is new must reach it unread. Bounded, so the message stays an argument and the brief the record.
pub fn opening(session: u32, step: &str, news: Option<&str>) -> String {
    let pointer = instructions_pointer(session, step);
    let Some(news) = news.map(str::trim).filter(|n| !n.is_empty()) else { return pointer };
    let cut = news.char_indices().nth(NEWS_LIMIT).map(|(i, _)| i);
    let news = match cut {
        Some(i) => format!("{}\n\n[… cut here; the rest is in your brief]", &news[..i]),
        None => news.to_string(),
    };
    format!("{pointer}\n\nWhat is new for this attempt (also in your brief):\n\n{news}")
}

/// The standing "Before you exit" footer of every session's brief (the wiki/OKF guidance lives here).
/// Kept as a real markdown file (`include_str!`'d, like the scaffolds + skills) rather than an inline
/// string; `{{STATE}}` is filled with the atom's state path when composed.
pub const EXIT_FOOTER: &str = include_str!("../plugin/scaffold/exit_footer.md");

/// The footer of a session whose atom keeps no working memory (`Atom::memory(false)`): no forward
/// state, no wiki.
pub const EXIT_FOOTER_NO_MEMORY: &str = include_str!("../plugin/scaffold/exit_footer_no_memory.md");

/// Whether the current atom's sessions keep the working memory (`ResolvedAtom::memory`); with no
/// current atom, as before atoms could say so: yes.
pub fn keeps_memory(ctx: &LoopState) -> bool {
    ctx.cur_atom.as_ref().is_none_or(|s| s.memory)
}

// ── the lifecycle registry (HOOK_REDESIGN §3.1/§5) ────────────────────────────────────────────
// Handlers are `.add()`ed to hook points in code and dispatched in order by the loop — the seed of
// "every task is a hook". rlt's own tasks (pick/compose/evaluators/attempt/memory) are handlers too; only
// the true scheduler control flow (over_max_sessions, worker_is_broken, the phase emits) stays core.
//
// The context a handler receives is the whole `LoopState` (§8: the context IS the run/session
// state). Handlers run STRICTLY SEQUENTIALLY, each with an exclusive `&mut LoopState`, so passing
// the whole state is legal with no borrow gymnastics. The `Lifecycle` is owned by `run()` and passed
// ALONGSIDE the state (never stored in it) — that disjointness is what keeps the borrow sound.

/// ALL of rlt's own per-run feature state, organised by feature (LOOPSTATE_REDESIGN §3.1) — the
/// built-in "plugin", stored in the per-run `ext`. Persists across sessions (git span, summarizer
/// window, memory tail, worker health); NEVER cleared mid-run.
// rlt's plugin state (RLTState/RLTScratch) lives in `features::state`; re-exported so the
// context + registry can name it. A third-party plugin defines its OWN state type the same way.
pub use crate::features::state::{RLTScratch, RLTState};
pub use crate::context::LoopState;
pub use crate::plugin::{Bootstrap, End, Extensions, Flow, Handler, LifecycleEvent, PreStart, RunOutcome};
pub use crate::registry::{run_hook, Lifecycle};
pub use crate::assembly::{assemble, Assembly};

// ── on_session_start handlers = the old INJECT stage, decomposed (HOOK_REDESIGN §4) ──────────────

// LaunchWorker moved to `crate::features::run::LaunchWorker`.

// ── on_evaluate handlers = the old EVALUATE stage, decomposed (HOOK_REDESIGN §4) ───────────────────────

// ── on_attempt handlers = the old ATTEMPT keep/rollback (HOOK_REDESIGN §4) ───────────────────────────────

// ── on_session_end handlers = the old ATTEMPT tail (HOOK_REDESIGN §4) ─────────────────────────────────

// The LLM summarizer moved to `crate::features::summary::Summarize` — rlt's first feature relocated
// out of the core as a plugin, reaching the core only through the public API.

pub fn wait_for_resume(bus: &Bus, pump: &dyn Fn()) -> Option<String> {
    loop {
        std::thread::sleep(Duration::from_secs(2));
        // a fork of a driver's run: the `resume` or `stop` is on the run's bus, which no one else may be reading
        pump();
        // a paused run is still a running one: SIGTERM ends it like a `stop`, not after a `resume`.
        if crate::os::signals::interrupted() {
            return Some("interrupted (SIGINT/SIGTERM) while paused".into());
        }
        for cmd in bus.drain() {
            match cmd {
                Command::Resume => {
                    eprintln!("  [bus] resume → continuing");
                    return None;
                }
                Command::Stop { reason } => {
                    eprintln!("  [bus] stop while paused → {reason}");
                    return Some(reason);
                }
                other => eprintln!("  [bus] (paused) ignoring {other:?} until resume"),
            }
        }
    }
}

/// Owns the registered `on_stop` handlers and fires them on Drop — so the teardown hook runs on
/// EVERY exit (normal return, early return, or panic-unwind), which a loop-body dispatch can't
/// guarantee. `on_stop` is a registry hook like the rest; the Drop guard is just its dispatcher.
pub(crate) struct StopHooks {
    pub(crate) handlers: Vec<Box<dyn Handler>>,
}
impl Drop for StopHooks {
    fn drop(&mut self) {
        for h in &self.handlers {
            h.fire();
        }
    }
}

/// Removes the project's evaluator scratch when the run ends, on every exit ([`crate::core::evaluator::sweep_scratch`]).
pub(crate) struct SweepScratch(pub(crate) PathBuf);
impl Drop for SweepScratch {
    fn drop(&mut self) {
        crate::core::evaluator::sweep_scratch(&self.0);
    }
}

pub(crate) struct RunPidGuard {
    pub(crate) dir: PathBuf,
}
impl Drop for RunPidGuard {
    fn drop(&mut self) {
        crate::os::detach::clear_run_pid(&self.dir);
    }
}

/// ONE session — the whole hook dispatch for a single atom, in order: every feature that hangs off these hooks (git
/// isolation, keep/rollback, memory, notify, accounting, the watchdog) applies to every atom of every run.
///
/// The decision of what an `End` MEANS belongs to the caller, so both are returned rather than acted
/// on. ⚠ The per-hook asymmetry is deliberate and load-bearing: `on_attempt` and `on_session_end` honour
/// only `End::Stop` and DROP a `NextSession`, because at those points the session's remaining work
/// (Finalize) must still run — a uniform "NextSession ⇒ next lap" would skip it. That asymmetry is
/// resolved HERE, so no caller can get it wrong.
pub(crate) fn step_once(st: &mut LoopState, lc: &Lifecycle) -> Result<AtomEnd> {
    // reset the per-session channel so no field (esp. `prompt`) leaks across sessions.
    st.scratch.clear();
    st.emit(LifecycleEvent::Inject);
    if let Some(end) = run_hook(&lc.on_session_start, st)? {
        return Ok(AtomEnd::ended(end));
    }
    st.emit(LifecycleEvent::Run);
    // SIGINT → finish_interrupted → Stopped
    if let Some(end) = run_hook(&lc.on_run, st)? {
        return Ok(AtomEnd::ended(end));
    }
    if let Some(e) = st.worker_is_broken() {
        return Err(e);
    }
    // the test hook for "rlt itself fails during EVALUATE" (`report::fault_point`); debug builds only.
    #[cfg(debug_assertions)]
    crate::report::fault_point("evaluate")?;
    // rate-limited: incomplete session — go round again. Ceiling tripped during backoff → Halt.
    if let Some(end) = run_hook(&lc.on_evaluate, st)? {
        return Ok(AtomEnd::ended(end));
    }
    // a staged session of a run that declares a run-set (its goal, `abort_if`, `notify_if`, its invariant) is held to
    // it before the attempt, as every session is
    if st.scratch.get::<RLTScratch>().stage_only && !st.eng.evaluators.is_empty() {
        if let Flow::Stop(outcome) = crate::features::evaluate::RunEvaluators.run(st)? {
            return Ok(AtomEnd::ended(End::Stop(outcome)));
        }
        // whether the goal holds and whether `abort_if` does are decided once the atom's own checks and its attempt are
        // done (`exec::term`, the attempt): the session only asks
        if let Some(res) = st.scratch.get::<RLTScratch>().res.as_mut() {
            (res.stop, res.halt) = (false, false);
        }
    }
    // ⚠ The outcome is snapshotted HERE, while the values still exist: `AttemptKeepRollback`
    // `take()`s `scratch.staged` and `CheckRunStop` `take()`s `scratch.res`, and `landed` cannot be
    // reconstructed from what is left (BUILD.md §3.4 item 6).
    let staged = AtomStaging::capture(st);
    // ATTEMPT keep/rollback → poison-pill Halt short-circuits here (CeilingPoisonGuard).
    if let Some(End::Stop(outcome)) = run_hook(&lc.on_attempt, st)? {
        return Ok(AtomEnd::ended(End::Stop(outcome)));
    }
    // session-end work (shell hook, summary, memory fold) then the run-stop check (CheckRunStop).
    if let Some(End::Stop(outcome)) = run_hook(&lc.on_session_end, st)? {
        return Ok(AtomEnd { end: Some(End::Stop(outcome)), outcome: Some(staged.finish(st)) });
    }
    Ok(AtomEnd { end: None, outcome: Some(staged.finish(st)) })
}

/// What one [`step_once`] produced: the loop-control answer, and — when the step got far enough to
/// have one — what it DID.
///
/// The `outcome` is what `rlt.run(&s)?` returns.
pub(crate) struct AtomEnd {
    pub end: Option<End>,
    /// `None` when the atom never reached EVALUATE — an early `Stop`/`NextSession` means nothing
    /// landed anywhere and there is no honest `Landing` to report.
    pub outcome: Option<crate::driver::AtomOutcome>,
}

impl AtomEnd {
    fn ended(end: End) -> AtomEnd {
        AtomEnd { end: Some(end), outcome: None }
    }
}

/// The per-atom values that do not survive the ATTEMPT, captured between EVALUATE and ATTEMPT.
struct AtomStaging {
    step: String,
    session: u32,
    evaluations: Vec<(String, crate::core::model::Evaluation)>,
    tokens: u64,
    cost: f64,
    secs: u64,
    exit: i32,
    attempts: u32,
    agent_session: Option<crate::driver::AgentSession>,
    staged: Option<(String, crate::git::StagedSession)>,
    on_span: bool,
    span_empty: bool,
}

impl AtomStaging {
    fn capture(st: &mut LoopState) -> AtomStaging {
        let agent = st.cur_atom.as_ref().map(|s| s.agent.clone()).unwrap_or_default();
        let (evaluations, staged, secs, exit, agent_session, attempts) = {
            let sc = st.scratch.get::<RLTScratch>();
            let (secs, exit) = sc
                .outcome
                .as_ref()
                .map(|o| (o.duration_secs, o.exit_code.unwrap_or(-1)))
                .unwrap_or((0, -1));
            let session = sc.outcome.as_ref().and_then(|o| o.session_id.clone());
            let agent_session = session.map(|id| crate::driver::AgentSession { agent, id });
            let evaluations = sc.res.as_ref().map(|r| r.fresh_evaluations.clone()).unwrap_or_default();
            (evaluations, sc.staged.clone(), secs, exit, agent_session, sc.outcome.as_ref().map_or(1, |o| o.attempts.max(1)))
        };
        AtomStaging {
            step: st.cur_atom.as_ref().map(|s| s.name.clone()).unwrap_or_default(),
            session: st.session,
            evaluations,
            tokens: st.tokens_spent,
            cost: st.cost_spent,
            secs,
            exit,
            attempts,
            agent_session,
            staged,
            on_span: st.ext.get::<RLTState>().git.span_tip.is_some(),
            span_empty: st.scratch.get::<RLTScratch>().span_empty,
        }
    }

    fn finish(self, st: &mut LoopState) -> crate::driver::AtomOutcome {
        use crate::driver::Landing;
        let rolled_back = st.scratch.get::<RLTScratch>().rolled_back;
        let landed = match &self.staged {
            // a verified atom whose merge was staged: the attempt either kept it (it is on base now) or
            // discarded it.
            Some((_, crate::git::StagedSession::Staged)) if !rolled_back => Landing::Base,
            Some((_, crate::git::StagedSession::Staged)) => Landing::RolledBack,
            // Vetoed / NoChanges / Conflict / CheckoutFailed — nothing merged (and, but for
            // NoChanges, whose evaluations already describe base, `AttemptKeepRollback` restored base
            // truth). No work landed anywhere.
            Some(_) => Landing::Nothing,
            // no merge was staged: the driver/`stage_only` path. The span tip says whether this
            // session's branch joined the open span or was discarded (a red_file veto); a session
            // that committed nothing joined it but brought nothing.
            None if self.on_span && !self.span_empty => Landing::Span,
            None => Landing::Nothing,
        };
        crate::driver::AtomOutcome {
            atom: self.step,
            session: self.session,
            landed,
            evaluations: self.evaluations,
            tokens: self.tokens,
            cost: self.cost,
            secs: self.secs,
            exit: self.exit,
            agent_session: self.agent_session,
            attempts: self.attempts,
        }
    }
}

pub fn indent(s: &str) -> String {
    s.lines().map(|l| format!("    {l}\n")).collect()
}


#[cfg(test)]
mod tests {
    use super::*;

    /// The pointer that becomes the worker's actual `-p` must be short and dash-free — the whole
    /// point of moving the brief into `INSTRUCTIONS.md` (§2) is that the argv value can never again
    /// hit the size ceiling or be parsed as a flag.
    #[test]
    fn the_instructions_pointer_is_tiny_and_arg_safe() {
        let pointer = instructions_pointer(6, "user-docs");
        assert!(!pointer.starts_with('-'), "pointer must never look like a flag");
        assert!(pointer.len() < 200, "pointer must stay tiny (no argv ceiling)");
        assert!(pointer.ends_with("session 6, atom `user-docs`."), "a fork must see that a new atom began: {pointer}");
        assert_ne!(pointer, instructions_pointer(7, "user-docs"), "a repair round is a new session too");
        // derived from `paths`, not restated: the pointer is a LITERAL (a const can't call a fn), so
        // this is the only thing standing between a layout move and a worker sent to a missing brief.
        let rel = crate::paths::instructions_md(std::path::Path::new(""));
        assert!(
            pointer.contains(&*rel.to_string_lossy()),
            "pointer must name the file rlt actually writes ({})",
            rel.display()
        );
    }

    /// A continued session's opening message carries what is new after the pointer, cut at the limit with a
    /// pointer to the brief; without news (a fresh or forked session) it is the pointer alone.
    #[test]
    fn a_continued_sessions_opening_carries_what_is_new() {
        let pointer = instructions_pointer(3, "7.1");
        assert_eq!(opening(3, "7.1", None), pointer);
        assert_eq!(opening(3, "7.1", Some("  ")), pointer);
        let short = opening(3, "7.1", Some("## Review to address\n\nfix A"));
        assert!(short.starts_with(&pointer) && short.ends_with("(also in your brief):\n\n## Review to address\n\nfix A"));
        let long = opening(3, "7.1", Some(&"é".repeat(NEWS_LIMIT + 10)));
        assert!(long.ends_with("[… cut here; the rest is in your brief]"), "{long}");
        assert_eq!(long.matches('é').count(), NEWS_LIMIT);
    }

    /// The registry reads as HIGH-LEVEL FEATURES — one (or a couple) per lifecycle phase — so a human
    /// understands the loop's structure at a glance (Inject / Run / Verify / Attempt / Finalize …). And
    /// EVERY lifecycle point is a registry hook: an empty list here means a lifecycle task escaped the
    /// registry. Each feature's internal atom order is source-visible in `with_hooks` and dispatched
    /// verbatim by `run_hook` (grouping changed no behavior).
    #[test]
    fn the_registry_reads_as_high_level_features() {
        let l = Lifecycle::with_hooks(&crate::core::config::Hooks::default(), std::path::Path::new("."), crate::isolation::Isolation::None);
        let names = |hs: &[Box<dyn Handler>]| hs.iter().map(|h| h.name()).collect::<Vec<_>>();
        assert_eq!(names(&l.on_start), ["on_start"]);
        assert_eq!(names(&l.on_run_start), ["Baseline", "Setup"]);
        assert_eq!(names(&l.background), ["BackgroundSpawn"]);
        assert_eq!(names(&l.on_session_start), ["Inject"]);
        assert_eq!(names(&l.on_run), ["Run"]);
        assert_eq!(names(&l.on_evaluate), ["Verify"]);
        assert_eq!(names(&l.on_attempt), ["Attempt"]);
        assert_eq!(names(&l.on_session_end), ["Finalize"]);
        assert_eq!(names(&l.on_stop), ["on_stop"]);
        assert_eq!(l.pre_start.len(), 1); // GitSetup (the PreStart protocol carries no name())
    }

    /// The one non-trivial bit of the extension store is the type-keyed downcast — verify each type
    /// gets its OWN slot, values persist across `get`s, and `clear()` drops everything (per-session).
    #[test]
    fn extensions_is_one_slot_per_type() {
        #[derive(Default, PartialEq, Debug)]
        struct A(u32);
        #[derive(Default, PartialEq, Debug)]
        struct B(String);
        let mut ext = Extensions::default();
        ext.get::<A>().0 = 7;
        ext.get::<B>().0 = "x".into();
        assert_eq!(ext.get::<A>(), &A(7)); // persists + downcasts to its own type, not B's
        assert_eq!(ext.get::<B>(), &B("x".into()));
        ext.clear();
        assert_eq!(ext.get::<A>(), &A(0)); // clear() → default re-inserted (the per-session reset)
    }

}

//! The RUN feature — launch the fresh worker for this atom's (agent, model, effort). ONE plugin on
//! `on_run`: the unknown-agent and SIGINT early returns forbid splitting. Reads `RLTScratch::prompt`,
//! writes `RLTScratch::outcome`. `Flow::Stop(finish_interrupted())` on SIGINT is the RUN stage's only
//! control-flow exit.

use anyhow::Result;

use crate::backend::worker::{self, SessionOutcome};
use crate::session::{RLTScratch, RLTState, Flow, Handler, LoopState};

/// A session that failed without a word: not rate-limited, a non-zero exit, no output.
fn is_dud(outcome: &SessionOutcome) -> bool {
    !outcome.rate_limited && outcome.exit_code != Some(0) && outcome.usage.tokens.output_or_zero() == 0
}

/// A session that did not end well: a non-zero exit, a kill by the watchdog or the atom's timeout.
fn failed(outcome: &SessionOutcome) -> bool {
    outcome.exit_code != Some(0) || outcome.killed_by_watchdog || outcome.timed_out
}

/// The flags that run inline evaluators at this session's stop, when the atom has inline evaluators and its agent can run them: those of the atom
/// (a driver's `Atom::inline`) and those of the run-set. An inline evaluator that cannot be set says why and the session
/// runs without it: the attempt is the contract, the inline evaluator only a nudge.
fn inline_args(ctx: &mut LoopState, agent: &crate::backend::BackendRef, step: &crate::core::config::ResolvedAtom) -> Vec<String> {
    let mut evaluators = step.inline.clone();
    // every session is held to the run-set (`session::step_once`), so its inline evaluators nudge every session
    evaluators.extend(ctx.eng.evaluators.iter().filter(|v| v.inline.is_some()).cloned());
    if evaluators.is_empty() {
        return vec![];
    }
    if !agent.capabilities().supports_inline {
        eprintln!("  ⚠ atom `{}` runs without its inline evaluator: agent `{}` has no stop hook", step.name, step.agent);
        return vec![];
    }
    // absolute: the hook runs from the agent's folder and reads the spec by this path
    let dir = std::fs::canonicalize(&ctx.dir).unwrap_or_else(|_| ctx.dir.clone());
    let ruler = crate::inline::Ruler { agent: ctx.cfg.evaluator.agent.clone(), model: ctx.evaluator_model.clone(), effort: String::new() };
    let defaults = crate::inline::Defaults { timeout: ctx.evaluator_timeout, ruler };
    let base = Some(ctx.ext.get::<RLTState>().git.iso_base.clone()).filter(|b| !b.is_empty());
    let site = crate::inline::Site { base, container: step.isolation == crate::isolation::Isolation::Container };
    let launched = crate::inline::plan(&evaluators, &dir, &defaults).and_then(|planned| crate::inline::launch(&planned, &dir, ctx.session, &site));
    launched.unwrap_or_else(|why| {
        eprintln!("  ⚠ atom `{}` runs without its inline evaluators: {why}", step.name);
        vec![]
    })
}

/// One try of the atom's worker.
#[allow(clippy::too_many_arguments)]
fn launch(
    ctx: &LoopState,
    agent: &crate::backend::BackendRef,
    model: &str,
    effort: &str,
    step: &crate::core::config::ResolvedAtom,
    prompt: &str,
    denied: &[String],
    resume: Option<&(String, bool)>,
) -> SessionOutcome {
    worker::run_session(
        &ctx.cfg,
        agent,
        model,
        effort,
        &step.worker_args,
        prompt,
        &ctx.dir,
        ctx.session,
        &ctx.live,
        step.isolation,
        denied,
        &step.write_deny,
        &step.image,
        resume,
        step.user_settings,
        step.system_prompt.as_deref(),
        step.timeout_secs,
    )
}

pub struct LaunchWorker;
impl Handler for LaunchWorker {
    fn run(&self, ctx: &mut LoopState) -> Result<Flow> {
        let prompt = ctx.scratch.get::<RLTScratch>().prompt.take().expect("WriteInstructions set scratch.prompt");
        let mut step = ctx.cur_atom.clone().expect("PickAtom set cur_atom");
        // `backend_ref`: an owned handle, so the stream-reader thread can hold a driver's own backend too
        let agent = match step.backend_ref() {
            Ok(a) => a,
            Err(e) => {
                eprintln!("  atom `{}` names an unknown agent: {e}", step.name);
                ctx.ext.get::<RLTState>().worker.dud_streak += 1;
                ctx.scratch.get::<RLTScratch>().outcome = Some(SessionOutcome::failed());
                return Ok(Flow::Continue);
            }
        };
        let inline = inline_args(ctx, &agent, &step);
        step.worker_args.extend(inline);
        let model = step.model(&*agent).to_string();
        let effort = step.effort(&*agent).to_string();
        let isolation = step.isolation;
        // The atom's own deny list, on its way to the OS wrapper. Under `Isolation::None` there is
        // no wrapper to deliver it to — say so, in the operator's terms ("the atom CAN WRITE these
        // paths"), because the failure mode is an atom that believes it is protected.
        //
        // ponytail: this fires once per SESSION, so a long run repeats it. The ceiling is noise, not
        // correctness; the upgrade path when it bites is a once-per-atom-name set on `RLTState`.
        if let Some(w) =
            crate::isolation::unenforced_denies(&step.name, isolation, &step.readonly, &step.writable)
        {
            eprintln!("{w}");
        }
        let denied = step.denied();
        // ⛔ The protected-path bracket: snapshot IMMEDIATELY before the worker, check IMMEDIATELY
        // after it — before the interrupt return below, so even a Ctrl-C'd session cannot leave a
        // changed oracle on disk. Done here rather than as separate handlers because a `Flow::Stop`
        // out of this handler would skip a handler registered after it.
        if let Some(why) = crate::os::disk::run_shortfall(ctx.cfg.min_free_disk, &ctx.dir) {
            return Ok(Flow::Stop(ctx.disk_halt(&why)));
        }
        // another lane's rate limit closes the attempt for this agent: no session starts before it reopens
        if let Some((lane, key)) = &ctx.lane {
            lane.note_step(key, &step.name);
            lane.wait_rate(&step.agent);
        }
        crate::features::protect::before_worker(ctx, &step)?;
        crate::features::partial::note_untracked_before(ctx);
        let mut outcome = launch(ctx, &agent, &model, &effort, &step, &prompt, &denied, step.resume.as_ref());
        // A session the agent no longer has fails before any work: the context was only a cache, so
        // the atom starts fresh rather than failing (A-33).
        if let Some((id, _)) = step.resume.as_ref().filter(|_| is_dud(&outcome) && !crate::os::signals::interrupted()) {
            eprintln!("  resuming session {id} failed (exit {:?}); starting fresh", outcome.exit_code);
            outcome = launch(ctx, &agent, &model, &effort, &step, &prompt, &denied, None);
        }
        // A failure that is not the work's fault (an overload, a dropped connection, a crash, a timeout) is tried again
        // inside this session: one ledger record, no new session branch, nothing counted toward `stalled`, the repair
        // budget or the dud streak. What the failed tries spent is charged.
        let mut made = 1;
        let mut spent = crate::usage::Usage::default();
        while let Some(policy) = step.retry.as_ref().filter(|_| failed(&outcome) && !crate::os::signals::interrupted()) {
            let class = agent.classify(&outcome);
            if !policy.again(class, made) {
                break;
            }
            let wait = policy.backoff.wait(made + 1, crate::util::unit_random());
            eprintln!("  ↻ try {made} of {} failed ({}): trying again in {}s", policy.attempts, class.word(), wait.as_secs());
            spent.absorb(&outcome.usage);
            if let Some(end) = crate::features::backoff::wait_between_tries(ctx, wait.as_secs()) {
                outcome.usage.absorb(&spent);
                ctx.charge_usage(crate::usage::Role::Worker, &step.agent, &outcome.usage);
                return Ok(Flow::Stop(end));
            }
            made += 1;
            let note = format!("{prompt}\n\nAn earlier try was cut off ({}); its work is in place: continue, and change nothing that holds.", class.word());
            outcome = launch(ctx, &agent, &model, &effort, &step, &note, &denied, None);
        }
        outcome.usage.absorb(&spent);
        outcome.attempts = made;
        crate::features::protect::after_worker(ctx, &step)?;
        ctx.charge_usage(crate::usage::Role::Worker, &step.agent, &outcome.usage);

        if crate::os::signals::interrupted() {
            // an interrupted session is incomplete: never verified, never lost (A-18.3).
            crate::features::partial::save_and_reset(ctx);
            return Ok(Flow::Stop(ctx.finish_interrupted()));
        }
        eprintln!(
            "  session #{} exited (code {:?}) after {}s{}{}{}  (+{} out-tok, {} total; +${:.4}, ${:.4} total)",
            ctx.session,
            outcome.exit_code,
            outcome.duration_secs,
            if outcome.rate_limited { "  [RATE-LIMITED]" } else { "" },
            if outcome.killed_by_watchdog { "  [WATCHDOG-KILLED: hung worker]" } else { "" },
            if outcome.attempts > 1 { format!("  [{} tries]", outcome.attempts) } else { String::new() },
            outcome.usage.tokens.output_or_zero(),
            ctx.tokens_spent,
            outcome.usage.cost_usd.unwrap_or(0.0),
            ctx.cost_spent,
        );
        if let Some(said) = crate::inline::summary(&ctx.dir, ctx.session) {
            eprintln!("  🛡 {said}");
        }
        // what a rubric inline evaluator's ruler spent in the hook counts against the ceilings, as a rubric evaluator at the attempt does
        for (agent, usage) in crate::inline::spent(&ctx.dir, ctx.session) {
            ctx.charge_ruler_as(&agent, &[usage]);
        }
        // warn (loudly) if the agent never touched its forward state file (§5.6 / OQ3).
        if let (Some(step), false) = (ctx.cur_atom.as_ref().filter(|s| s.memory), outcome.rate_limited) {
            let now = std::fs::read_to_string(crate::paths::config_base(&ctx.dir).join(&step.state)).ok();
            if now == ctx.ext.get::<RLTState>().inject.state_before {
                eprintln!("  ⚠ the worker did not update `{}` this session — the next session inherits stale forward-state.", step.state);
            }
        }

        let dud = is_dud(&outcome);
        let w = &mut ctx.ext.get::<RLTState>().worker;
        w.dud_streak = if dud { w.dud_streak + 1 } else { 0 };
        ctx.scratch.get::<RLTScratch>().outcome = Some(outcome);
        Ok(Flow::Continue)
    }
    fn name(&self) -> &'static str {
        "LaunchWorker"
    }
}

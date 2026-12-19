//! An atom's contract on the process runner ([`crate::core::contract`] holds the rules): its precondition, read before
//! the step runs (one that does not hold halts the run, exit 3), and the checks of its contract after it — the write
//! check (when it declares `writes`), its invariant's conditions (met at its start: still met) and ratchets (no worse
//! than at its start). Those run with the step's hooks, so one that is unmet fails the step like an unmet postcondition: its
//! worker repairs it, or the repair takes over.

use super::exec::Ctx;
use super::proc::{Proc, Shared};
use crate::core::contract;
use crate::core::model::{Evaluation, Evaluator, EvaluatorKind};
use crate::driver::Fatal;
use super::hooks::When;
use crate::workflow::term::Invariant;

/// What step `key`'s checks after it hold it to: its `writes` (rendered for it) and its invariant.
pub type Registered = (Option<Vec<String>>, Invariant);

impl Proc {
    /// Halts the run when a condition of the step's precondition does not hold, or can't be told: the step does not run.
    pub fn precondition(&self, ctx: &Ctx) -> Result<(), Fatal> {
        for c in &ctx.step.precondition {
            let held = contract::holds(c, |name| {
                let mut e = named(&self.shared, name)?;
                let evaluation = self.condition(&e);
                if let Some(error) = evaluation.error() {
                    return Err(format!("`{name}` can't tell: {error}"));
                }
                e.apply(evaluation);
                Ok(e)
            });
            match held {
                Ok(true) => {}
                Ok(false) => return self.halt(contract::unmet_precondition(&ctx.label, c)),
                Err(e) => return self.halt(format!("`{}` does not run: its precondition `{c}` can't be told: {e}", ctx.label)),
            }
        }
        Ok(())
    }

    /// Registers what the checks after step `ctx` hold it to: its `writes` with its names filled in, and its invariant.
    pub fn register_contract(&self, ctx: &Ctx) -> Result<(), Fatal> {
        let writes = self.settings.for_step(&ctx.key, ctx.id()).outputs;
        let writes = writes.map(|w| w.iter().map(|g| self.render(ctx, g)).collect::<Result<Vec<_>, _>>()).transpose()?;
        self.shared.contracts.borrow_mut().insert(ctx.key.clone(), (writes, ctx.step.invariant.clone()));
        Ok(())
    }
}

/// Each invariant evaluator's evaluation at the start of a step, by `<key>/<name>`: what the checks after it compare to.
pub type Started = std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, Evaluation>>>;

/// The checks of step `key`'s contract. Before it: each invariant evaluator asked, its evaluation kept for after (always
/// met: it only measures). After it: the write check against where the step started (`refs/rlt/before/<key>`), the
/// run's own records exempt, then each invariant condition and ratchet against its evaluation at the start. Each is
/// named for the step and asked under a name of its own, so an evaluation asked for another step is never reused.
pub fn evaluators(shared: &Shared, key: &str, when: When) -> Vec<Evaluator> {
    let Some((writes, inv)) = shared.contracts.borrow().get(key).cloned() else { return vec![] };
    let names: Vec<&String> = inv.conditions.iter().chain(inv.ratchet.keys()).collect();
    if when == When::Before {
        return names.into_iter().map(|n| started(shared, key, n)).collect();
    }
    let mut out = vec![];
    if let Some(writes) = writes {
        out.push(writes_check(key, writes, records(shared)));
    }
    for name in inv.conditions {
        let n = name.clone();
        out.push(after(shared, key, &name, move |now, before| contract::broken_condition(&n, before, now)));
    }
    for (name, cfg) in inv.ratchet {
        let n = name.clone();
        out.push(after(shared, key, &name, move |now, before| contract::broken_ratchet(&n, &cfg, before.and_then(|e| e.value), now.value)));
    }
    out
}

/// After step `key`: its write check, from where it started; what a repair in place changed since it began (the ref
/// [`crate::workflow::repaired`], when it is past the step's start) is the repair's work, not the step's.
fn writes_check(key: &str, writes: Vec<String>, exempt: Vec<String>) -> Evaluator {
    let (since, repaired) = (crate::workflow::before(key), crate::workflow::repaired(key));
    Evaluator::native(format!("writes:{key}"), move |ctx| {
        let git_ok = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(ctx.dir()).args(args).output().is_ok_and(|o| o.status.success());
        let mut exempt = exempt.clone();
        // shortcut: the repair's commits are exempt whole, so a file the step left uncommitted and a repair session
        // committed counts as the repair's; tell them apart by the repair's own session branches if that matters
        if git_ok(&["merge-base", "--is-ancestor", &since, &repaired]) {
            exempt.extend(contract::changed(ctx.dir(), &repaired, Some("HEAD")).unwrap_or_default());
        }
        contract::write_check(ctx.dir(), (&since, None), &writes, &exempt)
    })
}

/// Before step `key`: invariant evaluator `name` asked, its evaluation kept in `shared.started`.
fn started(shared: &Shared, key: &str, name: &str) -> Evaluator {
    let (slot, store) = (format!("{key}/{name}"), shared.started.clone());
    let inner = named(shared, name).map(|e| renamed(e, &format!("{name} (at the start of {key})")));
    Evaluator::native(format!("invariant-start:{name}:{key}"), move |ctx| {
        if let Ok(inner) = &inner {
            let evaluation = ctx.evaluation(inner);
            store.lock().unwrap_or_else(|p| p.into_inner()).insert(slot.clone(), evaluation);
        }
        Evaluation::binary(true).with_rationale("measured for the invariant after the step")
    })
}

/// After step `key`: invariant evaluator `name` asked again, `broken` telling from its evaluation now and at the start
/// why the invariant broke (unmet), or that it holds.
fn after(shared: &Shared, key: &str, name: &str, broken: impl Fn(&Evaluation, Option<&Evaluation>) -> Option<String> + Send + Sync + 'static)
         -> Evaluator {
    let inner = match named(shared, name) {
        Ok(e) => renamed(e, &format!("{name} (after {key})")),
        Err(why) => return Evaluator::native(format!("invariant:{name}:{key}"), move |_| Evaluation::failed(why.clone())),
    };
    let (slot, store) = (format!("{key}/{name}"), shared.started.clone());
    Evaluator::native(format!("invariant:{name}:{key}"), move |ctx| {
        let now = ctx.evaluation(&inner);
        if now.error().is_some() {
            return now;
        }
        let before = store.lock().unwrap_or_else(|p| p.into_inner()).get(&slot).cloned();
        match broken(&now, before.as_ref()) {
            Some(why) => Evaluation::binary(false).with_rationale(why),
            None => Evaluation::binary(true).with_rationale("the invariant holds"),
        }
    })
}

/// `e` under the name `name`.
fn renamed(mut e: Evaluator, name: &str) -> Evaluator {
    e.name = name.to_string();
    e
}

/// The run's own records in the project (history, notes, open points, the files `--reset` keeps): no step's write.
fn records(shared: &Shared) -> Vec<String> {
    let run = &shared.spec.run;
    let files = run.history.iter().chain(&run.notes).chain(&run.open_points).chain(&run.own);
    files.filter_map(|f| super::template::render(f, &shared.vars).ok()).collect()
}

/// The evaluator a name of a condition stands for: one the process file declares, else the project's file of that name
/// (`rlt/evaluators/<name>.sh` or `.md`).
fn named(shared: &Shared, name: &str) -> Result<Evaluator, String> {
    if shared.spec.evaluators.contains_key(name) {
        return super::declared::evaluator(shared, name);
    }
    let base = crate::paths::config_base(&shared.project);
    match crate::core::evaluators::resolve(name, &base, &shared.project).map_err(|e| format!("{e:#}"))? {
        EvaluatorKind::Llm { path, .. } => Ok(Evaluator::rubric(name, path)),
        EvaluatorKind::Script { path } => Ok(Evaluator::script(name, path)),
        _ => Err(format!("evaluator `{name}`: a file is a script or a rubric")),
    }
}

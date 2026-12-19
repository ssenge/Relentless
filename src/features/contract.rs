//! The loop engine's half of an atom's contract at its attempt ([`crate::core::contract`] holds the rules): its
//! postcondition (its own conditions beside the workflow's `until`), its invariant (conditions that stay met, ratchets,
//! `no_regression`) and its write check. A broken one rejects the staged merge, which rolls the atom's work back as an
//! unmet postcondition does. The precondition is `PickAtom`'s, before the atom runs.

use crate::core::contract;
use crate::core::engine::GoalRuntime;
use crate::core::stop;
use crate::features::inject::stop_context;
use crate::loop_engine::{LoopState, RLTState};

/// Why the current atom's contract is broken by the staged merge of its session branch `branch`, or none. `pre` is the
/// evaluators' state before the session, `regressed` whether the attempt found a regression.
pub(crate) fn broken(ctx: &mut LoopState, pre: &[GoalRuntime], regressed: bool, branch: &str) -> Option<String> {
    let step = ctx.cur_atom.clone()?;
    let c = &step.contract;
    let rs = ctx.run_state();
    let mut why: Vec<String> = c.postcondition.iter().filter_map(|expr| match stop::evaluate(expr, &stop_context(&ctx.eng, &rs, &[])) {
        Ok(true) => None,
        Ok(false) => Some(format!("its postcondition `{expr}` does not hold")),
        Err(e) => Some(format!("its postcondition `{expr}` can't be read: {e:#}")),
    }).collect();
    why.extend(invariant(ctx, c, pre));
    if c.no_regression && regressed {
        why.push("it regressed a met evaluator (its invariant's `no_regression`)".into());
    }
    if let Some(writes) = &c.writes {
        why.extend(writes_broken(ctx, writes, branch));
    }
    (!why.is_empty()).then(|| format!("atom `{}`: {}", step.name, why.join("; ")))
}

/// The invariant's conditions that were met before the session and are not now, and its ratchets that got worse.
fn invariant(ctx: &LoopState, c: &contract::AtomContract, pre: &[GoalRuntime]) -> Vec<String> {
    let at = |name: &str| ctx.eng.evaluators.iter().position(|e| e.name == name);
    let before = |i: usize| pre.get(i).and_then(|g| g.last_evaluation.clone());
    let mut out = vec![];
    for name in &c.stays {
        let Some(i) = at(name) else { continue };
        if let Some(now) = &ctx.eng.evaluators[i].last_evaluation {
            out.extend(contract::broken_condition(name, before(i).as_ref(), now));
        }
    }
    for (name, cfg) in &c.ratchet {
        let Some(i) = at(name) else { continue };
        let now = ctx.eng.evaluators[i].last_evaluation.as_ref().and_then(|e| e.value);
        out.extend(contract::broken_ratchet(name, cfg, before(i).and_then(|e| e.value), now));
    }
    out
}

/// The write check of the session: what its branch changed since it was cut, held to `writes`.
fn writes_broken(ctx: &mut LoopState, writes: &[String], branch: &str) -> Option<String> {
    let Some(base) = ctx.ext.get::<RLTState>().git.session_base.clone() else {
        return Some("the write check can't tell where its session started".into());
    };
    let check = contract::write_check(&ctx.dir, (&base, Some(branch)), writes, &[]);
    (!check.met()).then(|| check.error().map(String::from).unwrap_or_else(|| check.rationale().to_string()))
}

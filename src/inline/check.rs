//! What `rlt check` says about evaluators marked `observe` or `inline`.

use crate::core::config::RelentlessConfig;
use crate::core::model::Evaluator;
use crate::problem::Problem;

/// The problems (nothing would work as written) and the warnings (it works, but not as the mark suggests) of the `observe` and
/// `inline` marks of a workflow file.
pub fn findings(cfg: &RelentlessConfig, run_set: &[Evaluator]) -> (Vec<Problem>, Vec<Problem>) {
    let (mut problems, mut warnings) = (vec![], vec![]);
    for (name, block) in &cfg.evaluators {
        let at = format!("evaluators.{name}");
        let inline = block.inline.as_ref().is_some_and(|g| g.inline().is_some());
        if block.observe && inline {
            problems.push(Problem::new(&at, "`observe` and `inline` together: an observe-only evaluator never blocks, an inline evaluator does. Pick one"));
        }
        if block.observe && (cfg.sequence.invariants.contains(name) || cfg.sequence.ratchet.contains_key(name)) {
            problems.push(Problem::new(&at, "an observe-only evaluator never decides, so it cannot be an invariant or hold a ratchet"));
        }
        if inline && !run_set.iter().any(|v| &v.name == name) {
            warnings.push(Problem::new(format!("{at}.inline"), format!(
                "`{name}` is only an inline evaluator: no condition names it, so the attempt never runs it and nothing holds the work to it. \
                 Name it in `until` (or `invariants`) to make it part of the contract")));
        }
    }
    for v in run_set.iter().filter(|v| v.inline.is_some()) {
        problems.extend(super::refusal(v).map(|why| Problem::new(format!("evaluators.{}.inline", v.name), why)));
    }
    if run_set.iter().any(|v| v.inline.is_some()) {
        warnings.extend(atoms_without_a_hook(cfg));
    }
    (problems, warnings)
}

/// The atoms whose agent cannot run an inline evaluator, or that run in a container whose image may have no `rlt`.
fn atoms_without_a_hook(cfg: &RelentlessConfig) -> Vec<Problem> {
    let mut out = vec![];
    for (name, body) in &cfg.atoms {
        let Ok(step) = cfg.resolve_atom(name) else { continue };
        if body.stage_only {
            continue;
        }
        let hook = crate::backend::for_name(&step.agent).map(|b| b.capabilities().supports_inline).unwrap_or(true);
        let message = if !hook {
            format!("the inline evaluators do nothing here: agent `{}` has no stop hook; the attempt still runs every evaluator", step.agent)
        } else if step.isolation == crate::isolation::Isolation::Container {
            "the inline evaluators run `rlt inline-hook` in the atom's image: it needs `rlt` on PATH (the reference images have it: `rlt images build`)".to_string()
        } else {
            continue;
        };
        out.push(Problem::new(format!("atoms.{name}"), message));
    }
    out
}

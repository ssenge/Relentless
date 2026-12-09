//! What `rlt check` says about verifiers marked `observe` or `guard`.

use crate::core::config::RelentlessConfig;
use crate::core::model::Verifier;
use crate::problem::Problem;

/// The problems (nothing would work as written) and the warnings (it works, but not as the mark suggests) of the `observe` and
/// `guard` marks of a loop file.
pub fn findings(cfg: &RelentlessConfig, run_set: &[Verifier]) -> (Vec<Problem>, Vec<Problem>) {
    let (mut problems, mut warnings) = (vec![], vec![]);
    for (name, block) in &cfg.verifiers {
        let at = format!("verifiers.{name}");
        let guard = block.guard.as_ref().is_some_and(|g| g.guard().is_some());
        if block.observe && guard {
            problems.push(Problem::new(&at, "`observe` and `guard` together: an observe-only verifier never blocks, a guard does. Pick one"));
        }
        if block.observe && (cfg.sequence.invariants.contains(name) || cfg.sequence.ratchet.contains_key(name)) {
            problems.push(Problem::new(&at, "an observe-only verifier never decides, so it cannot be an invariant or hold a ratchet"));
        }
        if guard && !run_set.iter().any(|v| &v.name == name) {
            warnings.push(Problem::new(format!("{at}.guard"), format!(
                "`{name}` is only a stop guard: no condition names it, so the gate never runs it and nothing holds the work to it. \
                 Name it in `done_if` (or `invariants`) to make it part of the contract")));
        }
    }
    for v in run_set.iter().filter(|v| v.guard.is_some()) {
        problems.extend(super::refusal(v).map(|why| Problem::new(format!("verifiers.{}.guard", v.name), why)));
    }
    if run_set.iter().any(|v| v.guard.is_some()) {
        warnings.extend(steps_without_a_hook(cfg));
    }
    (problems, warnings)
}

/// The steps whose agent cannot run a stop guard, or that run in a container whose image may have no `rlt`.
fn steps_without_a_hook(cfg: &RelentlessConfig) -> Vec<Problem> {
    let mut out = vec![];
    for name in cfg.steps.keys() {
        let Ok(step) = cfg.resolve_step(name) else { continue };
        if step.skip_verifiers {
            continue;
        }
        let hook = crate::backend::for_name(&step.agent).map(|b| b.capabilities().supports_stop_guard).unwrap_or(true);
        let message = if !hook {
            format!("the stop guards do nothing here: agent `{}` has no stop hook; the gate still runs every verifier", step.agent)
        } else if step.isolation == crate::isolation::Isolation::Container {
            "the stop guards run `rlt guard` in the step's image: it needs `rlt` on PATH (the reference images have it: `rlt images build`)".to_string()
        } else {
            continue;
        };
        out.push(Problem::new(format!("steps.{name}"), message));
    }
    out
}

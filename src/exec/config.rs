//! The run a workflow file configures: its run-level keys as the run's settings ([`RelentlessConfig`]): the roles, the
//! agents' defaults, the declared evaluators, the ceilings (`limits`, `abort_if`), `notify_if`, the run's invariant and
//! groups, the session isolation, the memory, the watchdog and the rest. The run's goal is the condition of the
//! workflow's outermost `until`: what the run is done at, the evaluators every session is held to.

use std::collections::BTreeMap;

use crate::core::config::{AtomBody, Defaults, RelentlessConfig, Sequence};
use crate::workflow::term::file::{AtomDefaults, WorkflowFile};
use crate::workflow::term::{Invariant, TaskAtom, Workflow};

/// The settings of a workflow file's text (`project` left empty), every problem of its parse in one error.
pub fn of_text(text: &str) -> anyhow::Result<RelentlessConfig> {
    let f = crate::workflow::term::parse(text).map_err(crate::workflow::term::render)?;
    Ok(of(&f, ""))
}

/// The settings of the run of `f` on the project named `project`.
pub fn of(f: &WorkflowFile, project: &str) -> RelentlessConfig {
    let mut cfg = RelentlessConfig {
        project: project.to_string(),
        roles: f.roles.clone(),
        defaults: defaults(&f.defaults, &f.invariant),
        evaluators: f.evaluators.clone(),
        atoms: atoms(&f.atoms),
        sequence: sequence(f),
        agents: f.agents.clone(),
        prompt_includes: f.prompt_includes.clone(),
        context: f.context.clone(),
        ..RelentlessConfig::default()
    };
    run_settings(f, &mut cfg);
    cfg
}

/// The run settings beside the term: each one given replaces the default.
fn run_settings(f: &WorkflowFile, cfg: &mut RelentlessConfig) {
    let e = &f.evaluator;
    if let Some(t) = e.timeout {
        cfg.evaluator.timeout = t;
    }
    if let Some(m) = e.evidence_max_mb {
        cfg.evaluator.evidence_max_mb = m;
    }
    cfg.evaluator.image = e.image.clone();
    set(&mut cfg.heartbeat_secs, f.heartbeat_secs);
    set(&mut cfg.watchdog, f.watchdog.clone());
    set(&mut cfg.ratelimit_backoff_secs, f.ratelimit_backoff_secs);
    set(&mut cfg.ratelimit_min_gap_secs, f.ratelimit_min_gap_secs);
    set(&mut cfg.min_free_disk, f.min_free_disk);
    set(&mut cfg.memory, f.memory.clone());
    set(&mut cfg.hooks, f.hooks.clone());
    set(&mut cfg.summary, f.summary.clone());
    set(&mut cfg.session_isolation, f.session_isolation.clone());
    set(&mut cfg.instructions, f.instructions.clone());
    set(&mut cfg.isolation_policy, f.isolation_policy.clone());
}

/// `slot` takes `value` when one is given.
fn set<T>(slot: &mut T, value: Option<T>) {
    if let Some(v) = value {
        *slot = v;
    }
}

/// The defaults every agent's session takes, and the run's protected paths.
fn defaults(d: &AtomDefaults, inv: &Invariant) -> Defaults {
    let (role_prompt, role_prompt_file) = crate::core::prompts::split(&d.role_prompt);
    let mut out = Defaults { retry: d.retry.clone(), timeout: d.timeout, role_prompt, role_prompt_file, isolation: d.isolation,
                             image: d.image.clone(), write_deny: inv.protected.clone(), ..Defaults::default() };
    set(&mut out.worker_args, d.worker_args.clone());
    set(&mut out.state, d.state.clone());
    out
}

/// The run-level conditions: the goal (the outermost `until`), the ceilings, the invariant, the groups.
fn sequence(f: &WorkflowFile) -> Sequence {
    let inv = &f.invariant;
    let mut seq = Sequence { limits: f.limits.clone().unwrap_or_default(), invariants: inv.conditions.clone(),
                             abort_if: f.abort_if.clone(), notify_if: f.notify_if.clone(), notify: f.notify.clone(),
                             ratchet: inv.ratchet.clone(), groups: f.groups.clone(),
                             merge_requires_improvement: f.merge_requires_improvement, ..Sequence::default() };
    set(&mut seq.gate_regressions, inv.no_regression);
    set(&mut seq.oscillation_window, f.oscillation_window);
    seq.until = goal(f.workflow.as_ref());
    seq
}

/// The named atoms as the settings their sessions take (their agents, tiers and images, which a run checks before it
/// starts).
fn atoms(atoms: &BTreeMap<String, TaskAtom>) -> BTreeMap<String, AtomBody> {
    atoms.iter().map(|(name, a)| (name.clone(), body(a))).collect()
}

/// One named atom's session settings.
fn body(a: &TaskAtom) -> AtomBody {
    let protected = a.invariant.as_ref().map(|i| i.protected.clone()).unwrap_or_default();
    let ((prompt, prompt_file), (role_prompt, role_prompt_file)) =
        (crate::core::prompts::split(&a.prompt), crate::core::prompts::split(&a.role_prompt));
    AtomBody { role: a.role.clone(), worker_args: a.worker_args.clone(), state: a.state.clone(), retry: a.retry.clone(),
               timeout: a.timeout, role_prompt, role_prompt_file, prompt, prompt_file, stage_only: a.stage_only, isolation: a.isolation,
               image: a.image.clone(), readonly: a.readonly.clone(), writable: a.writable.clone(), write_deny: protected,
               ..AtomBody::default() }
}

/// The run's goal: the condition of the term's outermost `until`.
pub fn goal(w: Option<&Workflow>) -> Option<String> {
    match w? {
        Workflow::Until { condition, .. } => Some(condition.as_str().to_string()),
        _ => None,
    }
}

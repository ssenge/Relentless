//! Lowering onto the loop engine: a term of the loop shape — a top-level `until` over a `seq` of atom names, each
//! optionally `{ seq: [<name>], until, max }` — becomes the loop engine's config. The condition of the top-level `until`
//! is the run's Definition of Done; the named atoms are the palette the walk dispatches. Anything else of the file the
//! loop engine can't run is a located "not interpretable yet" problem.

use std::collections::BTreeMap;

use super::atoms::{TaskAtom, Invariant};
use super::file::{AtomDefaults, WorkflowFile};
use super::node::Workflow;
use super::{foreign, not_yet, ENGINE_LOOP};
use crate::core::config::{Defaults, RelentlessConfig, WalkEntry, Sequence, AtomBody};
use crate::core::contract::AtomContract;
use crate::workflow::runner::format::Check;
use crate::problem::Problem;

/// The loop engine's config for `f`, or every problem found.
pub fn lower(f: &WorkflowFile) -> Result<RelentlessConfig, Vec<Problem>> {
    let mut p = vec![];
    foreign(&mut p, ENGINE_LOOP, &process_keys(f));
    let mut cfg = RelentlessConfig {
        roles: f.roles.clone(),
        defaults: defaults(&f.defaults, &f.invariant, &mut p),
        evaluators: f.evaluators.clone(),
        atoms: atoms(&f.atoms, &mut p),
        sequence: sequence(f, &mut p),
        agents: f.agents.clone(),
        prompt_includes: f.prompt_includes.clone(),
        context: f.context.clone(),
        ..RelentlessConfig::default()
    };
    run_settings(f, &mut cfg);
    if p.is_empty() {
        Ok(cfg)
    } else {
        Err(p)
    }
}

/// The keys of the runner `f` sets, each with whether it does.
fn process_keys(f: &WorkflowFile) -> Vec<(&'static str, bool)> {
    vec![("vars", !f.vars.is_empty()), ("vars_file", f.vars_file.is_some()), ("dirs", f.dirs.is_some()),
         ("settings", f.settings.is_some()), ("user_settings", f.user_settings), ("user_env", f.user_env.is_some()),
         ("preflight", f.preflight.is_some()), ("run", f.run.is_some()), ("deny", !f.deny.is_empty()),
         ("tools", f.tools.is_some()), ("ui", f.ui.is_some()), ("repair", f.repair.is_some()),
         ("modules", !f.modules.is_empty())]
}

/// The run settings the loop engine takes beside its flow: each one given replaces the engine's default.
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

/// The loop's defaults: the agent atoms' defaults the loop engine runs, and the run's protected paths.
fn defaults(d: &AtomDefaults, inv: &Invariant, p: &mut Vec<Problem>) -> Defaults {
    foreign(p, ENGINE_LOOP, &[("defaults.worker", d.worker.is_some()), ("defaults.critic", d.critic.is_some()),
                              ("defaults.max", d.max.is_some()), ("defaults.reads", d.reads.is_some()),
                              ("defaults.writes", d.writes.is_some()), ("defaults.tools", d.tools.is_some()),
                              ("defaults.first", d.first.is_some()), ("defaults.note", d.note.is_some())]);
    let (role_prompt, role_prompt_file) = crate::core::prompts::split(&d.role_prompt);
    let mut out = Defaults { retry: d.retry.clone(), timeout: d.timeout, role_prompt,
                             role_prompt_file, isolation: d.isolation, image: d.image.clone(),
                             write_deny: inv.protected.clone(), ..Defaults::default() };
    set(&mut out.worker_args, d.worker_args.clone());
    set(&mut out.state, d.state.clone());
    out
}

/// The palette: each named atom as the atom body the walk dispatches.
fn atoms(atoms: &BTreeMap<String, TaskAtom>, p: &mut Vec<Problem>) -> BTreeMap<String, AtomBody> {
    atoms.iter().map(|(name, a)| (name.clone(), step(&format!("atoms.{name}"), a, p))).collect()
}

/// The keys of an agent atom the loop engine runs.
const LOOP_KEYS: [&str; 17] = ["role", "prompt", "role_prompt", "retry", "timeout", "worker_args",
                               "state", "stage_only", "isolation", "image", "readonly", "writable", "invariant", "precondition",
                               "postcondition", "reads", "writes"];

/// One atom as an atom body; a key the loop engine doesn't run is a problem at its path.
fn step(at: &str, a: &TaskAtom, p: &mut Vec<Problem>) -> AtomBody {
    let keys: Vec<(String, bool)> = a.keys().into_iter().map(|k| (format!("{at}.{k}"), !LOOP_KEYS.contains(&k))).collect();
    foreign(p, ENGINE_LOOP, &keys);
    let inv = a.invariant.clone().unwrap_or_default();
    let ((prompt, prompt_file), (role_prompt, role_prompt_file)) =
        (crate::core::prompts::split(&a.prompt), crate::core::prompts::split(&a.role_prompt));
    AtomBody { role: a.role.clone(), worker_args: a.worker_args.clone(), state: a.state.clone(), retry: a.retry.clone(),
               timeout: a.timeout, role_prompt, role_prompt_file, prompt, prompt_file, stage_only: a.stage_only, isolation: a.isolation,
               image: a.image.clone(), readonly: a.readonly.clone(), writable: a.writable.clone(), write_deny: inv.protected.clone(),
               contract: contract(at, a, inv, p), ..AtomBody::default() }
}

/// An atom's contract as the loop engine checks it: its postcondition a list of conditions (an evaluator's name or an
/// expression), its invariant's conditions, ratchets and regression rule added to the run's. A `stage_only` atom is
/// verified with the span it stages into, never on its own: a postcondition or `writes` on it is a problem.
fn contract(at: &str, a: &TaskAtom, inv: Invariant, p: &mut Vec<Problem>) -> AtomContract {
    let mut post = vec![];
    for (i, c) in a.postcondition.iter().enumerate() {
        match c {
            Check::Command(expr) => post.push(expr.clone()),
            _ => p.push(not_yet(&format!("{at}.postcondition[{i}]"), "the loop engine reads a postcondition of conditions (an evaluator's name or an expression)")),
        }
    }
    if a.stage_only {
        foreign(p, "a `stage_only` atom (it is verified with the span it stages into)",
                &[(format!("{at}.postcondition"), !post.is_empty()), (format!("{at}.writes"), a.writes.is_some())]);
    }
    AtomContract { precondition: a.precondition.iter().map(|c| c.0.clone()).collect(), postcondition: post, reads: a.reads.clone(),
                   writes: a.writes.clone(), stays: inv.conditions, ratchet: inv.ratchet, no_regression: inv.no_regression == Some(true) }
}

/// The walk and the run-level conditions.
fn sequence(f: &WorkflowFile, p: &mut Vec<Problem>) -> Sequence {
    let inv = &f.invariant;
    let mut seq = Sequence { limits: f.limits.clone().unwrap_or_default(), invariants: inv.conditions.clone(),
                             abort_if: f.abort_if.clone(), notify_if: f.notify_if.clone(), notify: f.notify.clone(),
                             ratchet: inv.ratchet.clone(), groups: f.groups.clone(),
                             merge_requires_improvement: f.merge_requires_improvement, ..Sequence::default() };
    set(&mut seq.gate_regressions, inv.no_regression);
    set(&mut seq.oscillation_window, f.oscillation_window);
    match &f.workflow {
        None => {}
        Some(Workflow::Until { condition, body, max }) => {
            seq.until = condition.0.clone();
            if max.is_some() {
                p.push(not_yet("workflow.max", "a bound on the loop's own `until` (use `limits:` or `abort_if:`)"));
            }
            entries(body, "workflow", &mut seq, p);
        }
        Some(_) => p.push(not_yet("workflow", "the loop engine runs a top-level `until`")),
    }
    seq
}

/// The walk's entries: the items of a `seq`, or the one term.
fn entries(body: &Workflow, at: &str, seq: &mut Sequence, p: &mut Vec<Problem>) {
    match body {
        Workflow::Seq { head, items } if head.id.is_none() && head.name.is_none() => {
            for (i, item) in items.iter().enumerate() {
                entry(item, &format!("{at}.seq[{i}]"), seq, p);
            }
        }
        one => entry(one, at, seq, p),
    }
}

/// One entry: an atom's name, or `{ seq: [<name>], until, max }`.
fn entry(t: &Workflow, at: &str, seq: &mut Sequence, p: &mut Vec<Problem>) {
    let e = match t {
        Workflow::Ref(name) => WalkEntry { atom: name.clone(), until: None, max: None },
        Workflow::Until { condition, body, max } => match one_name(body) {
            Some(name) => WalkEntry { atom: name.clone(), until: Some(condition.0.clone()), max: *max },
            None => return p.push(not_yet(at, "the loop engine repeats one atom by its name (`{ seq: [<atom name>], until, max }`)")),
        },
        _ => return p.push(not_yet(at, "the loop engine runs an atom's name or `{ seq: [<atom name>], until, max }` here")),
    };
    seq.walk.push(e);
    seq.paths.push(at.to_string());
}

/// The one atom name `body` is: a name, or a plain `seq` of one name.
fn one_name(body: &Workflow) -> Option<&String> {
    match body {
        Workflow::Ref(name) => Some(name),
        Workflow::Seq { head, items } if head.id.is_none() && head.name.is_none() => match items.as_slice() {
            [Workflow::Ref(name)] => Some(name),
            _ => None,
        },
        _ => None,
    }
}

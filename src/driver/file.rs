//! A workflow file on the Rust interpreter: the shape neither the loop engine nor the runner takes (a term that is no
//! top-level `until` and no `seq` of phases) runs as `Workflow::run` would run it in Rust, on a [`Relentless`] the file's
//! run-level keys configure. `rlt run` and `rlt check` come here for it; a key this route has no meaning for is a located
//! "not interpretable yet" problem.

use std::path::Path;
use std::process::ExitCode;

use super::{Fatal, OnRegression, Relentless};
use crate::problem::Problem;
use crate::workflow::term::{Workflow, WorkflowFile};

/// The top-level keys this route reads; every other key set is a problem.
fn foreign(f: &WorkflowFile) -> Vec<(&'static str, bool)> {
    let set = |d: &dyn std::fmt::Debug, empty: &dyn std::fmt::Debug| format!("{d:?}") != format!("{empty:?}");
    vec![("evaluators", !f.evaluators.is_empty()), ("defaults", set(&f.defaults, &crate::workflow::term::file::AtomDefaults::default())),
         ("invariant.conditions", !f.invariant.conditions.is_empty()), ("invariant.ratchet", !f.invariant.ratchet.is_empty()),
         ("invariant.protected", !f.invariant.protected.is_empty()), ("repair", f.repair.is_some()), ("abort_if", f.abort_if.is_some()),
         ("notify_if", f.notify_if.is_some()), ("notify", f.notify.is_some()), ("groups", !f.groups.is_empty()),
         ("oscillation_window", f.oscillation_window.is_some()), ("merge_requires_improvement", f.merge_requires_improvement),
         ("agents", !f.agents.is_empty()), ("heartbeat_secs", f.heartbeat_secs.is_some()), ("watchdog", f.watchdog.is_some()),
         ("ratelimit_backoff_secs", f.ratelimit_backoff_secs.is_some()), ("ratelimit_min_gap_secs", f.ratelimit_min_gap_secs.is_some()),
         ("hooks", f.hooks.is_some()), ("prompt_includes", !f.prompt_includes.is_empty()), ("summary", f.summary.is_some()),
         ("session_isolation", f.session_isolation.is_some()), ("instructions", f.instructions.is_some()), ("context", !f.context.is_empty()),
         ("isolation_policy", f.isolation_policy.is_some()), ("vars_file", f.vars_file.is_some()), ("dirs", f.dirs.is_some()),
         ("settings", f.settings.is_some()), ("user_env", f.user_env.is_some()), ("preflight", f.preflight.is_some()), ("run", f.run.is_some()),
         ("deny", !f.deny.is_empty()), ("tools", f.tools.is_some()), ("ui", f.ui.is_some()),
         ("evaluator.evidence_max_mb", f.evaluator.evidence_max_mb.is_some()), ("evaluator.image", f.evaluator.image.is_some())]
}

/// Every problem of the file at `path` on this route: reading, parsing and imports, the keys it takes no part of, an atom's
/// key the interpreter refuses, and the term's own check (what it `reads` traced, its conditions' names resolved).
pub fn problems(path: &Path, project: &Path) -> (Vec<Problem>, Vec<Problem>) {
    let f = match crate::workflow::term::load(path) {
        Ok(f) => f,
        Err(p) => return (p, vec![]),
    };
    let mut p: Vec<Problem> = foreign(&f).into_iter().filter(|(_, on)| *on)
        .map(|(k, _)| Problem::new(k, "not interpretable yet: the Rust interpreter takes no such key")).collect();
    if let Some(w) = &f.workflow {
        refused(&mut p, "workflow", w);
    }
    for (name, a) in &f.atoms {
        refused(&mut p, &format!("atoms.{name}"), &Workflow::Task(Box::new(a.clone())));
    }
    let (errors, warnings) = crate::check::term::split(crate::check::term::file(path, project));
    p.extend(errors);
    (p, warnings)
}

/// A problem at each atom of `w` (at `at`) for each key the interpreter refuses.
fn refused(p: &mut Vec<Problem>, at: &str, w: &Workflow) {
    let mut w = w.clone();
    let head = crate::algebra::head(&w);
    for (k, _) in super::facade::foreign_keys(&w).into_iter().filter(|(_, on)| *on) {
        p.push(Problem::new(format!("{at}.{head}.{k}"), "not interpretable yet: the Rust interpreter takes no such key (the runner's)"));
    }
    for (key, child) in w.children_mut() {
        refused(p, &crate::workflow::term::node::path(at, &key), child);
    }
}

/// `rlt check` of the file: its problems and warnings printed, the evaluation JSON last; exit 1 on a problem.
pub fn check(path: &Path, project: &Path) -> ExitCode {
    let (problems, warnings) = problems(path, project);
    let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
    for w in &warnings {
        eprintln!("⚠ {w}");
    }
    for p in &problems {
        eprintln!("{p}");
    }
    let warnings: Vec<String> = warnings.iter().map(ToString::to_string).collect();
    let evaluation = serde_json::json!({"met": problems.is_empty(),
        "rationale": if problems.is_empty() { "the workflow file is sound".to_string() } else { problems.join("; ") },
        "problems": problems, "warnings": warnings});
    println!("{evaluation}");
    if problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(1) }
}

/// `rlt run` of the file on `project`: checked first (a problem refuses it, exit 1), then its term run on a run its keys
/// configure; the exit code is how it ended.
pub fn run(path: &Path, project: &Path, resume: bool) -> ExitCode {
    let (problems, _) = problems(path, project);
    if !problems.is_empty() {
        eprintln!("{}", crate::problem::render(&problems));
        return ExitCode::from(1);
    }
    let f = crate::workflow::term::load(path).expect("checked");
    let rlt = match configured(&f, path, project, resume) {
        Ok(r) => r.enter(),
        Err(e) => return super::current::exit(Err(e)),
    };
    let outcome = match &f.workflow {
        Some(w) => w.run(),
        None => Ok(()),
    };
    if let Err(Fatal::Unmet(why) | Fatal::Blocked(why)) = &outcome {
        rlt.finish_with(crate::plugin::RunOutcome::Halt, why.clone());
    }
    drop(rlt);
    super::current::exit(outcome)
}

/// The run the file's keys configure on `project`: the file's folder its workflow's folder, its atoms, variables, roles,
/// ceilings and run settings.
fn configured(f: &WorkflowFile, path: &Path, project: &Path, resume: bool) -> Result<Relentless, Fatal> {
    let mut r = Relentless::open_with(project, super::Opts { resume })?
        .folder(crate::paths::inputs_base(path))
        .atoms(f.atoms.iter().map(|(n, a)| (n.clone(), Workflow::named_atom(a))))
        .vars(f.vars.clone())
        .user_settings(f.user_settings)
        .on_regression(if f.invariant.no_regression == Some(false) { OnRegression::Annotate } else { OnRegression::Rollback });
    if let Some(roles) = &f.roles {
        r = r.roles(roles.clone());
    }
    if let Some(l) = &f.limits {
        r = r.limits(l.clone());
    }
    if let Some(m) = &f.memory {
        r = r.memory(m.enabled);
    }
    if let Some(d) = f.min_free_disk {
        r = r.min_free_disk(d);
    }
    if let Some(t) = f.evaluator.timeout {
        r = r.evaluator_timeout(t);
    }
    Ok(r)
}

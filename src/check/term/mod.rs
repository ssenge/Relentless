//! Static analysis of a workflow term (rework stage 5): what can be told of a [`Workflow`] without running it, each
//! finding at its dotted path with its [`Severity`]. One function, [`workflow`], for a term built in Rust or read from a
//! file ([`file`]):
//!
//! - WIRING: every declared `reads` of an atom is covered by the workflow's `inputs` or by the `writes` of an atom that
//!   runs before it on every path (`when`, `choice`: only what every branch writes; `until`, `each`, `attempt`: the
//!   body's; `par`: a branch never relies on a sibling's). Not covered: an error; covered or not, undecidable: a warning.
//!   An atom without `writes` may write anything; one without `reads` has nothing to check.
//! - PARALLEL SAFETY: the branches of a `par` (and the lanes of an `each` with `lanes`) write disjoint paths: overlapping
//!   or undecidable `writes` are an error, a branch without `writes` a warning.
//! - CONDITIONS: each condition parses and every evaluator it names resolves, where the engine reads conditions (the
//!   loop engine's are the assembly's, a process's `when` is a command its own check reads).
//!
//! The "not interpretable yet" problems of a workflow file are the lowering's ([`crate::workflow::term`]): a term built in
//! Rust runs on the interpreter, which runs every shape, so they never apply to it.

mod conditions;
mod walk;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::problem::Problem;
use crate::workflow::term::{Workflow, WorkflowFile};
use crate::workflow_file::Type;

/// How bad a finding is: an error fails `rlt check`, a warning is reported only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

/// One finding of the check: how bad, where and what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub severity: Severity,
    pub problem: Problem,
}

impl Finding {
    /// Whether it fails the check.
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

/// What runs the term, which decides where its conditions are conditions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Engine {
    /// the Rust interpreter (`Relentless::run_term`): every condition of every shape
    #[default]
    Interpreter,
    /// the loop engine: its conditions are checked by the assembly
    Loop,
    /// the runner: preconditions and invariants (a `when` is a command, a postcondition its own check's)
    Program,
}

/// What a term's names resolve to and what it may read from the start.
#[derive(Debug, Clone, Default)]
pub struct Scope {
    /// globs the workflow takes from outside: readable before any atom writes them
    pub inputs: Vec<String>,
    /// the atoms a [`Workflow::Ref`] names
    pub atoms: BTreeMap<String, Workflow>,
    /// the evaluators given by name; any other name is looked up as a file (`rlt/evaluators/<name>.sh|.md`)
    pub evaluators: BTreeSet<String>,
    /// the project the evaluator files are looked up in
    pub project: PathBuf,
    /// the workflow's folder, where an evaluator's file is looked up first (none: the project's `rlt/`)
    pub folder: Option<PathBuf>,
    pub engine: Engine,
    /// the `reads` and `writes` an atom without its own inherits (a file's `defaults:`)
    pub default_reads: Option<Vec<String>>,
    pub default_writes: Option<Vec<String>>,
    /// the modules an `import` not yet resolved is resolved against
    pub modules: crate::workflow::modules::Modules,
}

/// Every finding of the term `w` (rooted at `workflow`) in `scope`: its imports resolved against `scope.modules` first
/// (one that can't be is an error), so the imported atoms are checked where they run.
pub fn workflow(w: &Workflow, scope: &Scope) -> Vec<Finding> {
    let mut w = w.clone();
    let unresolved = scope.modules.resolve(&mut w, "workflow");
    let mut walk = walk::Walk::new(scope);
    walk.out.extend(unresolved.into_iter().map(|problem| Finding { severity: Severity::Error, problem }));
    walk.term("workflow", &w, scope.inputs.clone());
    walk.out
}

/// Every finding of the workflow file at `path` checked for `project`: its term, its imports resolved (so what an
/// imported atom reads and writes counts), and its run-level invariant. A file that can't be read, parsed or have its
/// imports resolved has none here (its problems are the other stages').
pub fn file(path: &Path, project: &Path) -> Vec<Finding> {
    let Ok(f) = crate::workflow::term::load(path) else { return vec![] };
    let mut scope = scope_of(&f, project);
    scope.folder = Some(crate::paths::inputs_base(path));
    let mut walk = walk::Walk::new(&scope);
    if scope.engine == Engine::Program {
        walk.invariant("invariant", &f.invariant);
    }
    if let Some(w) = &f.workflow {
        walk.term("workflow", w, scope.inputs.clone());
    }
    walk.out
}

/// The scope of a workflow file: its inputs, named atoms, declared evaluators, defaults and engine.
fn scope_of(f: &WorkflowFile, project: &Path) -> Scope {
    let engine = match crate::workflow::term::shape(f) {
        Type::Loop => Engine::Loop,
        Type::Runner => Engine::Program,
        Type::Rust => Engine::Interpreter,
    };
    let atoms = f.atoms.iter().map(|(n, a)| (n.clone(), Workflow::Agent(Box::new(a.clone())))).collect();
    let inputs = f.workflow.as_ref().map(inputs_of).unwrap_or_default();
    Scope { inputs, atoms, evaluators: f.evaluators.keys().cloned().collect(), project: project.to_path_buf(),
            engine, default_reads: f.defaults.reads.clone(), default_writes: f.defaults.writes.clone(), ..Scope::default() }
}

/// What the workflow `w` reads from outside it: the `reads` of its outermost term (a `seq`'s, or an atom's own).
pub fn inputs_of(w: &Workflow) -> Vec<String> {
    let reads = match w {
        Workflow::Seq { head, .. } => head.reads.clone(),
        other => walk::contract_of(other).and_then(|(_, c)| c.reads),
    };
    reads.unwrap_or_default()
}

/// The findings split into errors and warnings, as `rlt check` lists them.
pub fn split(findings: Vec<Finding>) -> (Vec<Problem>, Vec<Problem>) {
    let (errors, warnings): (Vec<Finding>, Vec<Finding>) = findings.into_iter().partition(Finding::is_error);
    (errors.into_iter().map(|f| f.problem).collect(), warnings.into_iter().map(|f| f.problem).collect())
}

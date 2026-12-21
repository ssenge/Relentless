//! The workflow file, one form (rework stage 2): run-level settings and `workflow:`, a TERM of the algebra — atoms
//! (`task`, `script`, `gate`, `condition`, `exam`, `skip`, `block`, or an atom's name) combined by `seq`, `when`,
//! `choice`, `par`, `each` and `attempt`, `until` on any of them, each atom with its contract (precondition, postcondition, invariant, reads,
//! writes).
//!
//! The interpreter is a LOWERING onto the machinery rlt already has: a term of the loop shape (a top-level `until`
//! over atom names) becomes the loop engine's config ([`to_loop`]), every other shape the runner's phases
//! ([`to_runner`]). A shape neither can run is a located "not interpretable yet" problem, which `rlt check` lists.

pub mod atoms;
pub mod file;
pub mod import;
pub mod node;
mod to_loop;
mod to_runner;

#[cfg(test)]
mod tests;

pub use atoms::{TaskAtom, ConditionAtom, Contract, ExamAtom, GateAtom, Invariant, ScriptAtom, SkipAtom};
pub use file::WorkflowFile;
pub use import::{Import, Slots};
pub use node::{Condition, Conditions, Workflow};

use crate::core::config::RelentlessConfig;
use crate::problem::Problem;
use crate::workflow::runner::format::Program;
use crate::workflow_file::Type;

/// The engine named in a problem of the loop shape.
const ENGINE_LOOP: &str = "the loop engine (a top-level `until`)";
/// The engine named in a problem of the process shape.
const ENGINE_PROCESS: &str = "the runner";

/// A problem of a shape the engines can't run yet, at `at`.
fn not_yet(at: &str, why: &str) -> Problem {
    Problem::new(at, format!("not interpretable yet: {why}"))
}

/// A problem at each key given (`on`) that `engine` takes no part of.
fn foreign<K: AsRef<str>>(p: &mut Vec<Problem>, engine: &str, keys: &[(K, bool)]) {
    for (k, _) in keys.iter().filter(|(_, on)| *on) {
        let key = k.as_ref().rsplit('.').next().unwrap_or_default();
        p.push(not_yet(k.as_ref(), &format!("{engine} takes no `{key}`")));
    }
}

/// The file's text read into a [`WorkflowFile`], or its problems: every unknown key at once (with its path), else the
/// first value serde refuses (with its path).
pub fn parse(text: &str) -> Result<WorkflowFile, Vec<Problem>> {
    let first = match serde_path_to_error::deserialize::<_, WorkflowFile>(serde_yaml::Deserializer::from_str(text)) {
        Ok(f) => return Ok(f),
        Err(e) => e,
    };
    let unknown = serde_yaml::from_str::<serde_yaml::Value>(text).map(|doc| crate::schema::unknown_keys(&doc)).unwrap_or_default();
    if !unknown.is_empty() {
        return Err(unknown);
    }
    Err(vec![Problem::new(dotted(first.path()), first.inner().to_string())])
}

/// The workflow file at `path`: parsed, then each `import` of its term resolved against the modules its `modules:` names
/// (folders relative to the file's), or every problem of either.
pub fn load(path: &std::path::Path) -> Result<WorkflowFile, Vec<Problem>> {
    let text = std::fs::read_to_string(path).map_err(|e| vec![Problem::new("", format!("reading it: {e}"))])?;
    let mut f = parse(&text)?;
    let p = resolve_imports(&mut f, path.parent().unwrap_or(std::path::Path::new(".")));
    if p.is_empty() {
        Ok(f)
    } else {
        Err(p)
    }
}

/// Each `import` of `f`'s term resolved against the modules of its `modules:` (relative to `base`): the problems.
pub fn resolve_imports(f: &mut WorkflowFile, base: &std::path::Path) -> Vec<Problem> {
    let (set, mut p) = crate::workflow::modules::Modules::load(base, &f.modules);
    if let Some(w) = &mut f.workflow {
        p.extend(set.resolve(w, "workflow"));
    }
    p
}

/// `serde_path_to_error`'s path in our spelling: the root (`.`) is the empty string.
pub fn dotted(p: &serde_path_to_error::Path) -> String {
    match p.to_string().as_str() {
        "." => String::new(),
        s => s.to_string(),
    }
}

/// Which engine runs `f`: the loop engine for a top-level `until` on a `seq` (or a name), the loop shape (or no term at
/// all: a file of evaluators), the runner for a `seq` of phases (each a `seq` with an `id`, or an `import`), the Rust
/// interpreter for every other term (an `until` on a task or a `choice` too).
pub fn shape(f: &WorkflowFile) -> Type {
    match &f.workflow {
        None => Type::Loop,
        Some(Workflow::Until { body, .. }) if matches!(body.as_ref(), Workflow::Ref(_) | Workflow::Seq { .. }) => Type::Loop,
        Some(Workflow::Seq { items, .. }) if items.iter().all(is_phase) => Type::Runner,
        Some(_) => Type::Rust,
    }
}

/// Whether `w` is a phase of the runner's: a `seq` with an `id`, or an import (of one).
fn is_phase(w: &Workflow) -> bool {
    matches!(w, Workflow::Seq { head, .. } if head.id.is_some()) || matches!(w, Workflow::Import(_))
}

/// [`shape`] of a file's text, read loosely so a broken file still has one (whose parser then says what is wrong).
pub fn shape_of_text(text: &str) -> Type {
    if let Ok(f) = parse(text) {
        return shape(&f);
    }
    let doc: Option<serde_yaml::Value> = serde_yaml::from_str(text).ok();
    match doc.as_ref().and_then(|d| d.get("workflow")) {
        Some(serde_yaml::Value::Mapping(m)) if !(m.contains_key("until") && m.contains_key("seq")) => Type::Runner,
        Some(serde_yaml::Value::String(_)) => Type::Runner,
        _ => Type::Loop,
    }
}

/// The loop engine's config of a parsed file; a file of the process shape is a problem.
pub fn to_loop(f: &WorkflowFile) -> Result<RelentlessConfig, Vec<Problem>> {
    to_loop::lower(f)
}

/// The runner's phases of a parsed file.
pub fn to_runner(f: &WorkflowFile) -> Result<Program, Vec<Problem>> {
    to_runner::lower(f)
}

/// The process of a workflow file's text, every problem rendered into one error. Its imports, if it has any, stay
/// unresolved (a problem): [`program_file`] reads them from the file's folder.
pub fn program(text: &str) -> anyhow::Result<Program> {
    lowered(parse(text).map_err(render)?)
}

/// The process of the workflow file at `path`, its imports resolved ([`load`]), every problem rendered into one error.
pub fn program_file(path: &std::path::Path) -> anyhow::Result<Program> {
    lowered(load(path).map_err(render)?)
}

/// The process of a parsed file, every problem rendered into one error.
fn lowered(f: WorkflowFile) -> anyhow::Result<Program> {
    match shape(&f) {
        Type::Loop => anyhow::bail!("this workflow has a top-level `until`: it runs on the loop engine, not as a process"),
        Type::Rust => anyhow::bail!("this workflow is no `seq` of phases: it runs on the Rust interpreter, not as a process"),
        Type::Runner => {}
    }
    to_runner(&f).map_err(render)
}

/// The loop config of a workflow file's text (before the project fills it in), every problem rendered into one error.
pub fn loop_config(text: &str) -> anyhow::Result<RelentlessConfig> {
    let f = parse(text).map_err(render)?;
    if shape(&f) != Type::Loop {
        anyhow::bail!("this workflow has no top-level `until`: it runs on the runner, not the loop engine");
    }
    to_loop(&f).map_err(render)
}

/// Problems as one error, each located.
fn render(problems: Vec<Problem>) -> anyhow::Error {
    let lines: Vec<String> = problems.iter().map(Problem::to_string).collect();
    anyhow::anyhow!("{}", lines.join("\n"))
}

/// The JSON Schema of a workflow file, derived from the types the parser reads.
pub fn schema() -> serde_json::Value {
    let mut s = schemars::schema_for!(WorkflowFile).to_value();
    if let Some(o) = s.as_object_mut() {
        o.insert("title".into(), "workflow file".into());
        o.insert("$comment".into(), format!("generated by rlt {}", env!("CARGO_PKG_VERSION")).into());
    }
    s
}

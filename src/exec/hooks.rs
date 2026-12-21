//! Hooks (A-37): lists of scripts that run before and after every atom and every phase, the workflow's
//! (`run.hooks.process`, paths relative to the workflow's folder) and the project's (`run.hooks.project`, paths relative
//! to the project, which an agent may add to). A hook reads files and prints an evaluation; its evaluation goes to the run
//! record. Per atom by its id (an `each`'s child: for every instance), per phase by its id.

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use crate::core::model::Evaluator;
use crate::workflow::Flow;

/// One entry of a hooks list: a script (with its arguments), or an evaluator the workflow file declares.
#[derive(Deserialize, Clone)]
#[serde(untagged)]
enum Entry {
    Command(String),
    Evaluator(Declared),
}

/// `{ evaluator: <name> }`: an evaluator declared under the workflow file's `evaluators:`.
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Declared {
    evaluator: String,
}

impl Entry {
    /// The entry as the command lists the hooks pass around: a declared evaluator is its marker and name.
    fn text(&self) -> String {
        match self {
            Entry::Command(c) => c.clone(),
            Entry::Evaluator(d) => format!("{}{}", super::declared::HOOK, d.evaluator),
        }
    }
}

/// The scripts before and after one scope.
#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields)]
struct Lists {
    #[serde(default)]
    before: Vec<Entry>,
    #[serde(default)]
    after: Vec<Entry>,
}

/// A hooks file: for every atom, per atom by its id, per phase by its id.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct File {
    #[serde(default)]
    step: Lists,
    #[serde(default)]
    steps: HashMap<String, Lists>,
    #[serde(default)]
    phases: HashMap<String, Lists>,
}

/// Before or after.
#[derive(Clone, Copy, PartialEq)]
pub enum When {
    Before,
    After,
}

/// What a hook runs around: an atom (its key and its id) or a phase (its id).
pub enum Scope<'a> {
    Node { key: &'a str, id: &'a str },
    Phase(&'a str),
}

/// The names of the declared evaluators a hooks file's entries use (`{ evaluator: <name> }`), for `--check`.
pub fn evaluator_names(path: &Path) -> Vec<String> {
    let file = read(path);
    let lists = std::iter::once(&file.step).chain(file.steps.values()).chain(file.phases.values());
    lists
        .flat_map(|l| l.before.iter().chain(&l.after))
        .filter_map(|e| match e {
            Entry::Evaluator(d) => Some(d.evaluator.clone()),
            Entry::Command(_) => None,
        })
        .collect()
}

/// A hooks file, or none when it doesn't exist or doesn't parse (a broken project file is reported by the
/// parse hook, never a reason to skip the workflow's).
pub fn read(path: &Path) -> File {
    std::fs::read_to_string(path).ok().and_then(|t| serde_yaml::from_str(&t).ok()).unwrap_or_default()
}

/// The hook commands of `scope` (`when`): the workflow's, then the project's, each with its script made absolute.
pub fn commands(workflow: (&File, &Path), project: (&File, &Path), scope: &Scope, when: When) -> Vec<String> {
    let pick = |l: &Lists| -> Vec<String> {
        let entries = if when == When::Before { &l.before } else { &l.after };
        entries.iter().map(Entry::text).collect()
    };
    let of = |f: &File| -> Vec<String> {
        match scope {
            Scope::Node { key, id } => {
                let own = f.steps.get(*key).or_else(|| f.steps.get(*id)).map(pick).unwrap_or_default();
                [pick(&f.step), own].concat()
            }
            Scope::Phase(p) => f.phases.get(*p).map(pick).unwrap_or_default(),
        }
    };
    let absolute = |base: &Path, entry: &str| match entry.starts_with(super::declared::HOOK) {
        true => entry.to_string(),
        false => format!("{}/{}", base.display(), entry.trim()),
    };
    of(workflow.0).iter().map(|e| absolute(workflow.1, e)).chain(of(project.0).iter().map(|e| absolute(project.1, e))).collect()
}

/// A hook's short name: its script's file stem and arguments.
fn label(command: &str) -> String {
    let mut words = command.split_whitespace();
    let stem = words.next().map(|s| Path::new(s).file_stem().and_then(|f| f.to_str()).unwrap_or(s)).unwrap_or("hook");
    std::iter::once(stem).chain(words).collect::<Vec<_>>().join(" ")
}

/// The hooks of `scope` (`when`) as script evaluators, each told the step's key (`RLT_STEP`): what the run evaluators and
/// what a worker runs to check itself. A wrapper that can't be written is left out.
pub fn evaluators(flow: &Flow, commands: &[String], scope: &Scope, when: When, declared: &dyn Fn(&str) -> Option<Evaluator>) -> Vec<Evaluator> {
    let id = match scope {
        Scope::Node { key, .. } => (*key).to_string(),
        Scope::Phase(p) => format!("phase-{p}"),
    };
    let which = if when == When::Before { "before" } else { "after" };
    commands.iter().enumerate().filter_map(|(i, c)| {
        if let Some(name) = c.strip_prefix(super::declared::HOOK) {
            return declared(name);
        }
        let path = flow.wrapper(&format!("hook-{id}-{which}-{i}.sh"), &format!("env RLT_STEP='{id}' {c}")).ok()?;
        Some(Evaluator::script(format!("hook-{}", label(c)).replace(' ', "-"), path.as_str()))
    }).collect()
}

/// Runs the hooks of a phase (`when`) and records each evaluation under atom `name`; the unmet ones' reasons.
pub fn check(flow: &Flow, name: &str, commands: &[String], scope: &Scope, when: When, declared: &dyn Fn(&str) -> Option<Evaluator>) -> Result<(), String> {
    let which = if when == When::Before { "before" } else { "after" };
    let which = match scope {
        Scope::Phase(p) => format!("phase {p} {which}"),
        Scope::Node { .. } => which.to_string(),
    };
    let failed: Vec<String> = evaluators(flow, commands, scope, when, declared).iter().filter_map(|j| {
        let evaluation = flow.evaluate(j);
        flow.record(name, "hook", evaluation.met(), &format!("{which} {}: {}", j.name, evaluation.rationale()));
        (!evaluation.met()).then(|| format!("{}: {}", j.name, evaluation.rationale()))
    }).collect();
    if failed.is_empty() { Ok(()) } else { Err(failed.join("; ")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: &str) -> File {
        serde_yaml::from_str(text).unwrap()
    }

    /// The workflow's hooks come first, then the project's; an atom's own list adds to every atom's; an instance
    /// of an `each`'s child takes its child's.
    #[test]
    fn an_atoms_hooks_are_the_workflows_then_the_projects() {
        let workflow = file("step: { after: [evaluators/parses.py] }\nsteps:\n  build: { after: [evaluators/own.py x] }\nphases:\n  verify: { before: [evaluators/secrets.py] }\n");
        let project = file("steps:\n  build: { after: [hooks/own.sh x] }\n");
        let (home, dir) = (Path::new("/home"), Path::new("/proj"));
        let after = commands((&workflow, home), (&project, dir), &Scope::Node { key: "build-U1", id: "build" }, When::After);
        assert_eq!(after, ["/home/evaluators/parses.py", "/home/evaluators/own.py x", "/proj/hooks/own.sh x"]);
        assert_eq!(label(&after[2]), "own x");
        let phase = commands((&workflow, home), (&project, dir), &Scope::Phase("verify"), When::Before);
        assert_eq!(phase, ["/home/evaluators/secrets.py"]);
        assert!(commands((&workflow, home), (&project, dir), &Scope::Phase("other"), When::After).is_empty());
    }

    /// A hooks entry `{ evaluator: <name> }` stays as it is (a marker and the name) next to the scripts, which get their
    /// paths; the names of the evaluators a file uses are listed for `--check`.
    #[test]
    fn an_entry_can_name_a_declared_evaluator() {
        let workflow = file("step: { before: [evaluators/a.py], after: [{ evaluator: parse }, evaluators/b.py] }\nphases:\n  verify: { after: [{ evaluator: tests }] }\n");
        let (home, dir) = (Path::new("/home"), Path::new("/proj"));
        let none = file("");
        let step = Scope::Node { key: "x", id: "x" };
        assert_eq!(commands((&workflow, home), (&none, dir), &step, When::After), ["@evaluator:parse", "/home/evaluators/b.py"]);
        assert_eq!(commands((&workflow, home), (&none, dir), &Scope::Phase("verify"), When::After), ["@evaluator:tests"]);
        assert!(serde_yaml::from_str::<File>("step: { after: [{ evaluator: a, run: b }] }\n").is_err(), "an unknown key");
        let path = std::env::temp_dir().join(format!("rlt-hooks-{}.yaml", std::process::id()));
        std::fs::write(&path, "step: { after: [{ evaluator: parse }] }\nsteps:\n  build: { before: [{ evaluator: tests }, x.sh] }\n").unwrap();
        let mut names = evaluator_names(&path);
        names.sort();
        assert_eq!(names, ["parse", "tests"]);
        let _ = std::fs::remove_file(&path);
    }
}

//! One test per kind of finding: a read nothing writes, a read the check can't decide, a read only one branch of a
//! `when` or a `choice` writes, a `par`'s overlapping branches, a branch without `writes`, a read of a sibling's write,
//! an `each`'s lanes, and an evaluator that doesn't resolve in each place a condition sits.

use super::*;
use crate::algebra::{choice, par, script, seq, when};

/// A script atom `name` reading `reads` and writing `writes` (none: not declared).
fn f(name: &str, reads: Option<&[&str]>, writes: Option<&[&str]>) -> Workflow {
    let mut w = script(name);
    if let Some(r) = reads {
        w = w.reads(r.to_vec());
    }
    if let Some(o) = writes {
        w = w.writes(o.to_vec());
    }
    w
}

/// A scope of the interpreter with `inputs` and the evaluator `x` given.
fn scope(inputs: &[&str]) -> Scope {
    Scope { inputs: inputs.iter().map(|s| s.to_string()).collect(), evaluators: ["x".to_string()].into(), ..Scope::default() }
}

/// The findings of `w` in `s` as `(severity, path)`.
fn found(w: &Workflow, s: &Scope) -> Vec<(Severity, String)> {
    workflow(w, s).into_iter().map(|f| (f.severity, f.problem.path)).collect()
}

/// The term of a file whose `workflow:` is `text`.
fn term(text: &str) -> Workflow {
    crate::workflow::term::parse(&format!("workflow: {text}\n")).unwrap_or_else(|p| panic!("{p:?}")).workflow.unwrap()
}

/// A read nothing before writes and no input covers is an error; one an input or an earlier write covers is not.
#[test]
fn a_read_nothing_writes_is_an_error() {
    let w = seq([f("a", None, Some(&["src/**"])), f("b", Some(&["src/lib.rs", "task.md"]), Some(&["out.md"]))]);
    assert_eq!(found(&w, &scope(&[])), [(Severity::Error, "workflow.seq[1].script.reads[1]".to_string())]);
    assert!(found(&w, &scope(&["task.md"])).is_empty());
    assert!(found(&seq([f("a", None, None), f("b", Some(&["task.md"]), Some(&[]))]), &scope(&[])).is_empty(),
            "an atom without `writes` may write anything");
}

/// A read that overlaps what is available without lying inside it can't be decided: a warning.
#[test]
fn an_undecidable_read_is_a_warning() {
    let w = f("b", Some(&["docs/**"]), Some(&[]));
    assert_eq!(found(&w, &scope(&["docs/*.md"])), [(Severity::Warning, "workflow.script.reads[0]".to_string())]);
    assert!(workflow(&w, &scope(&["docs/*.md"]))[0].problem.message.contains("docs/*.md"));
}

/// After a `when` only what both branches write is sure; after a `choice`, what every try writes.
#[test]
fn a_read_only_one_branch_writes_is_an_error() {
    let read = || f("r", Some(&["a.md"]), Some(&[]));
    let one = seq([when(crate::workflow::term::Condition("x".into()), f("w", None, Some(&["a.md"]))), read()]);
    assert_eq!(found(&one, &scope(&[])), [(Severity::Error, "workflow.seq[1].script.reads[0]".to_string())]);
    let both = seq([when(crate::workflow::term::Condition("x".into()), f("w", None, Some(&["a.md"]))).otherwise(f("v", None, Some(&["*.md"]))), read()]);
    assert!(found(&both, &scope(&[])).is_empty());
    let tries = seq([choice([f("t1", None, Some(&["a.md"])), f("t2", None, Some(&["b.md"]))]), read()]);
    assert_eq!(found(&tries, &scope(&[])), [(Severity::Error, "workflow.seq[1].script.reads[0]".to_string())]);
    let every = seq([choice([f("t1", None, Some(&["a.md"])), f("t2", None, Some(&["**"]))]), read()]);
    assert!(found(&every, &scope(&[])).is_empty());
}

/// Two branches of a `par` whose writes may share a path are an error; disjoint ones are not.
#[test]
fn overlapping_par_branches_are_an_error() {
    let w = par([f("a", None, Some(&["src/**"])), f("b", None, Some(&["docs/**"])), f("c", None, Some(&["src/a.rs"]))]);
    assert_eq!(found(&w, &scope(&[])), [(Severity::Error, "workflow.par[2]".to_string())]);
    let msg = &workflow(&w, &scope(&[]))[0].problem.message;
    assert!(msg.contains("src/a.rs") && msg.contains("workflow.par[0]"), "{msg}");
    assert!(found(&par([f("a", None, Some(&["a/**"])), f("b", None, Some(&["b/**"]))]), &scope(&[])).is_empty());
}

/// A branch of a `par` with an atom that declares no `writes` may write anything: a warning, never an error.
#[test]
fn a_par_branch_without_writes_is_a_warning() {
    let w = par([f("a", None, Some(&["a.md"])), seq([f("b", None, Some(&["b.md"])), f("c", None, None)])]);
    assert_eq!(found(&w, &scope(&[])), [(Severity::Warning, "workflow.par[1]".to_string())]);
}

/// A branch of a `par` can't rely on what a sibling writes; after the `par`, what every branch wrote is there.
#[test]
fn a_branch_cannot_read_a_siblings_write() {
    let w = seq([par([f("a", None, Some(&["a.md"])), f("b", Some(&["a.md"]), Some(&["b.md"]))]),
                 f("c", Some(&["a.md", "b.md"]), Some(&[]))]);
    assert_eq!(found(&w, &scope(&[])), [(Severity::Error, "workflow.seq[0].par[1].script.reads[0]".to_string())]);
}

/// The lanes of an `each` run its body at once: a write that doesn't name the item is an error, none a warning.
#[test]
fn the_lanes_of_an_each_write_per_item() {
    let each = |writes: &str| term(&format!("{{ each: {{ file: plan.yaml }}, lanes: {{ max: 2 }}, do: {{ script: {{ id: s{writes} }} }} }}"));
    assert_eq!(found(&each(", writes: [out.txt]"), &scope(&[])), [(Severity::Error, "workflow.do".to_string())]);
    assert!(found(&each(", writes: [\"out/{{ item }}.txt\"]"), &scope(&[])).is_empty());
    assert_eq!(found(&each(""), &scope(&[])), [(Severity::Warning, "workflow.do".to_string())]);
    let one_by_one = term("{ each: { file: plan.yaml }, do: { script: { id: s, writes: [out.txt] } } }");
    assert!(found(&one_by_one, &scope(&[])).is_empty(), "without lanes the items run one after the other");
}

/// Every place a condition or an evaluator's name sits: one that names nothing is an error there.
#[test]
fn an_unresolved_evaluator_is_an_error_in_each_condition_position() {
    let w = term("{ seq: [{ seq: [k], until: u }, { when: w, do: k }, { choice: [k], until: c }, { attempt: k, keep_if: kk }, \
                  { script: { id: s, precondition: [p], postcondition: [{ evaluator: e }, a-command.sh], \
                              invariant: { conditions: [i], ratchet: { r: { direction: up } } } } }] }");
    let s = Scope { atoms: [("k".to_string(), crate::algebra::skip("k"))].into(), ..scope(&[]) };
    let paths: Vec<String> = found(&w, &s).into_iter().map(|(sev, p)| { assert_eq!(sev, Severity::Error); p }).collect();
    let at = |p: &str| format!("workflow.seq[{p}");
    assert_eq!(paths, [at("0].until"), at("1].when"), at("2].until"), at("3].keep_if"), at("4].script.precondition[0]"),
                       at("4].script.postcondition[0]"), at("4].script.invariant.conditions[0]"), at("4].script.invariant.ratchet.r")]);
}

/// A condition resolves to an evaluator given by name or to the project's file; one that doesn't parse is an error.
#[test]
fn a_condition_parses_and_resolves_to_a_name_or_a_file() {
    let project = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(project.path().join("rlt/evaluators")).unwrap();
    std::fs::write(project.path().join("rlt/evaluators/filed.sh"), "#!/bin/sh\n").unwrap();
    let s = Scope { project: project.path().to_path_buf(), ..scope(&[]) };
    assert!(found(&term("{ seq: [{ skip: {} }], until: \"x AND filed >= 3\" }"), &s).is_empty());
    let bad = workflow(&term("{ seq: [{ skip: {} }], until: \"x AND\" }"), &s);
    assert_eq!(bad.len(), 1, "{bad:?}");
    let typed = workflow(&term("{ seq: [{ skip: {} }], until: \"NOT x >= 80\" }"), &s);
    assert!(typed[0].problem.message.contains("is a bool"), "{typed:?}");
}

/// Where conditions are read: a process's `when` is a command and its `until` the lowering's; the loop engine's
/// conditions are the assembly's. A name nothing gives is the lowering's problem in a file, the interpreter's error.
#[test]
fn each_engine_checks_the_conditions_it_reads() {
    let w = term("{ seq: [{ when: \"scripts/has.sh x\", do: { script: { id: s, precondition: [nope] } } }, ghost] }");
    let process = Scope { engine: Engine::Program, ..scope(&[]) };
    assert_eq!(found(&w, &process), [(Severity::Error, "workflow.seq[0].do.script.precondition[0]".to_string())]);
    assert!(found(&w, &Scope { engine: Engine::Loop, ..scope(&[]) }).is_empty());
    let interpreted: Vec<String> = found(&w, &scope(&[])).into_iter().map(|(_, p)| p).collect();
    assert_eq!(interpreted, ["workflow.seq[0].when", "workflow.seq[0].do.script.precondition[0]", "workflow.seq[1]"]);
}

/// A file: what its workflow `reads` from outside, its named atoms (at `atoms.<name>`), its `defaults:` and its run-level invariant.
#[test]
fn a_file_is_checked_with_its_inputs_atoms_and_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("w.yaml");
    let text = "invariant: { conditions: [gone] }\ndefaults: { reads: [task.md, notes.md] }\n\
                workflow:\n  reads: [task.md]\n  seq:\n  - { id: p, name: P, seq: [{ script: { id: s, reads: [task.md], writes: [a.md] } }, { script: { id: t } }] }\n";
    std::fs::write(&file, text).unwrap();
    let got: Vec<(Severity, String)> = file_findings(&file, dir.path());
    assert_eq!(got, [(Severity::Error, "invariant.conditions[0]".to_string()),
                     (Severity::Error, "workflow.seq[0].seq[1].script".to_string())]);
    std::fs::write(&file, "atoms: { w: { reads: [x.md] } }\nworkflow: { seq: [w], until: done }\n").unwrap();
    assert_eq!(file_findings(&file, dir.path()), [(Severity::Error, "atoms.w.reads[0]".to_string())]);
    std::fs::write(&file, "workflow: [not, a, term]\n").unwrap();
    assert!(file_findings(&file, dir.path()).is_empty(), "a file that doesn't parse is the parse's problem");
}

/// [`file`] as `(severity, path)`.
fn file_findings(path: &std::path::Path, project: &std::path::Path) -> Vec<(Severity, String)> {
    file(path, project).into_iter().map(|f| (f.severity, f.problem.path)).collect()
}

/// A cycle of named atoms ends; [`split`] sorts errors from warnings.
#[test]
fn a_cycle_of_names_ends_and_split_sorts() {
    let s = Scope { atoms: [("a".to_string(), seq([Workflow::Ref("a".into())]))].into(), ..scope(&[]) };
    assert!(workflow(&Workflow::Ref("a".into()), &s).is_empty());
    let (errors, warnings) = split(workflow(&par([f("a", None, None), f("b", Some(&["z"]), Some(&[]))]), &scope(&[])));
    assert_eq!((errors.len(), warnings.len()), (1, 1));
}

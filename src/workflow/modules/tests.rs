//! Modules on files: loading one, resolving an import (its atom inlined, its paths rebased, its own imports resolved), a
//! slot that strengthens the postcondition, `with:`, rule 1, rule 2, an unknown module, export or
//! slot, and the check seeing what an imported atom reads and writes.

use std::path::Path;

use super::*;
use crate::exec::format::{Check, Kind, WorkflowSpec};
use crate::workflow::term::{self, Workflow};

/// The files `(path, text)` written under `root`.
fn write(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        // the workflow file `top.yaml`; everything else in `top/`, the folder of its name
        let p = if *path == "top.yaml" { root.join(path) } else { root.join("top").join(path) };
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
}

/// A module `greet` (an agent atom `hello`, a script `stamp`, an evaluator `greeted`) and a module `app` depending on it,
/// whose export `sign` imports `greet.stamp`; the top-level file is `top.yaml` with `body` under its phase's `seq:`.
fn tree(body: &str) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), &[
        ("greet/module.yaml", "name: greet\nversion: 0.1.0\nexports: { hello: atoms.yaml#hello, stamp: stamp.yaml }\n"),
        ("greet/atoms.yaml", "atoms:\n  hello: { prompt: prompts/hello.md, postcondition: [greeted], writes: [hello.txt] }\n"),
        ("greet/stamp.yaml", "workflow: { script: { id: stamp, run: scripts/stamp.sh, reads: [hello.txt], writes: [stamp.txt] } }\n"),
        ("greet/evaluators/greeted.sh", "#!/bin/sh\n"),
        ("app/module.yaml", "name: app\nversion: 1.0.0\ndependencies: [{ name: greet, path: ../greet }]\nexports: { sign: sign.yaml }\n"),
        ("app/sign.yaml", "workflow: { seq: [{ import: greet.stamp }, { script: { id: sign, run: scripts/sign.sh, reads: [stamp.txt] } }] }\n"),
        ("top.yaml", &format!("modules: [greet, app]\nworkflow:\n  seq:\n  - id: p\n    seq: {body}\n")),
    ]);
    d
}

/// The process of `top.yaml` in `d`, or its problems as one text.
fn spec_of(d: &Path) -> Result<WorkflowSpec, String> {
    WorkflowSpec::load(&d.join("top.yaml")).map_err(|e| e.to_string())
}

/// A module loads from its folder: name, version, dependencies relative to it, and exports (a file or a file's atom).
#[test]
fn a_module_loads_from_its_folder() {
    let d = tree("[]");
    let m = Module::load(&d.path().join("top/app")).unwrap();
    assert_eq!((m.name.as_str(), m.version.as_str(), m.declared()), ("app", "1.0.0", vec!["greet".to_string()]));
    assert!(matches!(&m.exports["sign"], Export::File { file, atom: None } if file == "sign.yaml"));
    let g = Module::load(&d.path().join("top/greet")).unwrap();
    assert!(matches!(&g.exports["hello"], Export::File { atom: Some(a), .. } if a == "hello"));
    assert!(Module::load(&d.path().join("top/nowhere")).unwrap_err().contains("module.yaml"));
    write(d.path(), &[("bad/module.yaml", "name: a.b\nversion: 1\n")]);
    assert!(Module::load(&d.path().join("top/bad")).unwrap_err().contains("without dots"));
}

/// An import becomes its export's term in the listing: the atom inlined with its id, its prompt, script and bare
/// evaluator rebased to the module's folder; a `seq` export spliced into the phase, its own import resolved in it.
#[test]
fn an_import_is_resolved_and_rebased() {
    let d = tree("[{ import: greet.hello }, { import: app.sign }]");
    let p = spec_of(d.path()).unwrap();
    let steps = &p.phases[0].nodes;
    let ids: Vec<&str> = steps.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["hello", "stamp", "sign"]);
    let greet = std::fs::canonicalize(d.path().join("top/greet")).unwrap();
    assert_eq!(steps[0].prompt.as_deref(), Some(greet.join("prompts/hello.md").to_str().unwrap()));
    assert_eq!(steps[0].checks[0].command(), Some(greet.join("evaluators/greeted.sh").to_str().unwrap()));
    assert_eq!(steps[1].run.as_deref(), Some(greet.join("scripts/stamp.sh").to_str().unwrap()));
    let app = std::fs::canonicalize(d.path().join("top/app")).unwrap();
    assert_eq!(steps[2].run.as_deref(), Some(app.join("scripts/sign.sh").to_str().unwrap()));
    assert_eq!(steps[0].kind, Kind::Agent);
}

/// The `postcondition` slot adds the caller's conditions to an atom export's own, unrebased (they are the caller's); on
/// an export that is no atom it is checked after the export.
#[test]
fn a_slot_adds_to_the_postcondition() {
    let d = tree("[{ import: greet.hello, slots: { postcondition: [evaluators/polite.sh] } }]");
    let checks = spec_of(d.path()).unwrap().phases[0].nodes[0].checks.clone();
    assert_eq!(checks.len(), 2);
    assert!(matches!(&checks[1], Check::Command(c) if c == "evaluators/polite.sh"), "the caller's, as written");
    let d = tree("[{ import: app.sign, slots: { postcondition: [x.sh] } }]");
    assert!(spec_of(d.path()).is_ok(), "on an export that is no atom, the slot is checked after it");
}

/// `with:` binds the import's variables: each import its own while it runs; the same name bound to
/// two values can't be placed.
#[test]
fn with_binds_variables() {
    let d = tree("[{ import: greet.hello, with: { who: team } }]");
    assert_eq!(spec_of(d.path()).unwrap().vars["who"], "team");
    let d = tree("[{ import: greet.hello, with: { who: team } }, { import: greet.stamp, with: { who: all } }]");
    assert!(spec_of(d.path()).is_ok(), "each import binds its own while it runs");
}

/// Rule 1: the top-level workflow imports only from its `modules:`, a module only from its dependencies.
#[test]
fn rule_1_only_declared_modules() {
    let d = tree("[{ import: greet.stamp }]");
    write(d.path(), &[("top.yaml", "modules: [app]\nworkflow: { seq: [{ id: p, seq: [{ import: greet.stamp }] }] }\n")]);
    let err = spec_of(d.path()).unwrap_err();
    assert!(err.contains("workflow.seq[0].seq[0].import") && err.contains("rule 1"), "{err}");
    write(d.path(), &[("greet/stamp.yaml", "workflow: { import: app.sign }\n"),
                      ("top.yaml", "modules: [greet]\nworkflow: { seq: [{ id: p, seq: [{ import: greet.stamp }] }] }\n")]);
    let err = spec_of(d.path()).unwrap_err();
    assert!(err.contains("greet.stamp.import") && err.contains("no module named `app`"), "{err}");
}

/// Rule 2: a cycle of dependencies is reported with its path.
#[test]
fn rule_2_no_cycles() {
    let d = tree("[{ import: greet.stamp }]");
    write(d.path(), &[("greet/module.yaml", "name: greet\nversion: 1\ndependencies: [{ name: app, path: ../app }]\nexports: { stamp: stamp.yaml }\n")]);
    let err = spec_of(d.path()).unwrap_err();
    assert!(err.contains("rule 2") && (err.contains("app → greet → app") || err.contains("greet → app → greet")), "{err}");
}

/// An unknown module, export or slot is an error at the import; a dependency whose folder holds another module too.
#[test]
fn unknown_names_are_errors() {
    let cases = [("[{ import: nope.x }]", "no module named `nope`"), ("[{ import: greet.nope }]", "exports no `nope`"),
                 ("[{ import: greet }]", "an import is `<module>.<export>`"),
                 ("[{ import: greet.hello, slots: { invariant: [x] } }]", "invariant")];
    for (body, said) in cases {
        let err = spec_of(tree(body).path()).unwrap_err();
        assert!(err.contains(said), "{body}: {err}");
    }
    let d = tree("[]");
    write(d.path(), &[("app/module.yaml", "name: app\nversion: 1\ndependencies: [{ name: other, path: ../greet }]\n")]);
    assert!(spec_of(d.path()).unwrap_err().contains("names `other`, but the module in ../greet is `greet`"));
}

/// `rlt check` sees through an import: what an imported atom writes covers a later read, what it reads must be there.
#[test]
fn the_check_sees_imported_reads_and_writes() {
    let after = "{ script: { id: use, run: u.sh, reads: [stamp.txt] } }";
    let d = tree(&format!("[{{ import: greet.stamp }}, {after}]"));
    let errors = |d: &Path| crate::check::term::file(&d.join("top.yaml"), d).into_iter().filter(|f| f.is_error()).map(|f| f.problem.to_string()).collect::<Vec<_>>();
    let found = errors(d.path());
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("workflow.seq[0].seq[0].import.script.reads[0]") && found[0].contains("hello.txt"), "{found:?}");
    write(d.path(), &[("top.yaml", &format!("modules: [greet]\ninputs: [hello.txt]\nworkflow: {{ seq: [{{ id: p, seq: [{{ import: greet.stamp }}, {after}] }}] }}\n"))]);
    assert!(errors(d.path()).is_empty(), "stamp.txt is written by the imported script");
}

/// A term built in Rust resolves its imports against modules built in Rust; the unresolved one stays a problem of the
/// lowering.
#[test]
fn modules_built_in_rust_resolve() {
    let (set, p) = Modules::of([Module::new("m", "1", "/tmp").export("e", crate::algebra::skip("s"))]);
    assert!(p.is_empty());
    let mut w = crate::algebra::import("m.e");
    assert!(set.resolve(&mut w, "workflow").is_empty());
    assert!(matches!(&w, Workflow::Import(i) if matches!(i.resolved.as_deref(), Some(Workflow::Skip(_)))));
    let unresolved = term::parse("workflow: { seq: [{ id: p, seq: [{ import: m.e }] }] }\n").unwrap().workflow.unwrap();
    let found = crate::check::term::workflow(&unresolved, &crate::check::term::Scope::default());
    assert!(found.iter().any(|f| f.is_error() && f.problem.to_string().contains("m")), "{found:?}");
}

//! Modules on both interpreters. The Rust interpreter (`Workflow::run`) runs an `import` of a module built in
//! Rust (its `with:` variables bound for it, its `postcondition` slot strengthening the export's postcondition) and of a
//! module loaded from its folder (its script rebased there); a run and `check` report an unknown export. The
//! YAML path: `examples/modules` checks clean and plays through its scenario on the runner.

mod common;

use common::Bounded;
use relentless::prelude::*;
use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A git repository on `main` with `hello.txt` committed.
fn project() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    git(d.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(d.path().join("hello.txt"), "Hello.\n").unwrap();
    git(d.path(), &["add", "-A"]);
    git(d.path(), &["commit", "-qm", "base"]);
    d
}

/// The module `greet`, built in Rust: `hello` is met when the variable `who` is `team` and its postcondition `yes`
/// holds; `both` is a `seq` of two such atoms.
fn greet() -> Module {
    let hello = || condition("who_is_team").postcondition("yes");
    Module::new("greet", "0.1.0", ".").export("hello", hello()).export("both", seq([hello(), hello()]))
}

/// The run on `dir`, current here, with the module `greet` and three evaluators of the caller: `yes` (met), `no` (not) and
/// `who_is_team` (the variable `who` is `team`).
fn open(dir: &Path) -> Current {
    let who = |_: &EvaluatorCtx| Evaluation::binary(relentless::core::vars::current().get("who").map(String::as_str) == Some("team"));
    Relentless::open(dir).unwrap().modules([greet()]).evaluators([
        Evaluator::native("yes", |_| Evaluation::binary(true)),
        Evaluator::native("no", |_| Evaluation::binary(false)),
        Evaluator::native("who_is_team", who),
    ]).enter()
}

/// Whether `w` was met on the run current here.
fn met(w: Workflow) -> bool {
    match w.run() {
        Ok(()) => true,
        Err(Fatal::Unmet(_)) => false,
        Err(e) => panic!("{e}"),
    }
}

/// `with` binds the export's variables while it runs, and only then.
#[test]
fn an_import_runs_with_its_variables() {
    let d = project();
    let rlt = open(d.path());
    assert!(met(import("greet.hello").with("who", "team")));
    assert!(!met(import("greet.hello")), "unbound: not met");
    assert_eq!(rlt.var("who"), None, "the binding ends with the import");
}

/// A slot fill only adds: an unmet added condition makes the export unmet, on an atom and on a `seq` alike.
#[test]
fn a_slot_fill_strengthens_the_postcondition() {
    let d = project();
    let _rlt = open(d.path());
    let with = |name: &str, post: &str| import(name).with("who", "team").slots(Slots::default().postcondition(post));
    assert!(met(with("greet.hello", "yes")));
    assert!(!met(with("greet.hello", "no")), "the caller's `no` is added to the atom's postcondition");
    assert!(met(with("greet.both", "yes")));
    assert!(!met(with("greet.both", "no")), "checked after the seq as a whole");
}

/// An unknown export or module is an `Err` of the run, and an error of `check`.
#[test]
fn an_unknown_export_is_an_error() {
    let d = project();
    let _rlt = open(d.path());
    assert!(import("greet.nope").run().unwrap_err().to_string().contains("exports no `nope`"));
    assert!(import("other.x").run().unwrap_err().to_string().contains("no module named `other`"));
    let found = seq([skip("a"), import("greet.nope")]).check().unwrap();
    assert!(found.iter().any(|f| f.is_error() && f.problem.path == "workflow.seq[1].import"), "{found:?}");
    assert!(import("greet.hello").check().unwrap().is_empty());
}

/// A module loaded from its folder runs on the Rust interpreter: `greet.stamp` is a script of `examples/modules/greet`,
/// run from that folder's `scripts/` in the project.
#[test]
fn a_module_from_its_folder_runs_on_the_rust_interpreter() {
    let d = project();
    let greet = Module::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/modules/greet")).unwrap();
    let _rlt = Relentless::open(d.path()).unwrap().modules([greet]).enter();
    assert!(met(import("greet.stamp")));
    assert_eq!(std::fs::read_to_string(d.path().join("stamp.txt")).unwrap().trim(), "1");
}

/// `examples/modules` checks clean and plays through its scenario: the slot's added condition sends the imported agent
/// atom round again, then the imported `seq` (with its own import) runs.
#[test]
fn the_modules_example_checks_and_plays() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/modules");
    let check = Command::new(env!("CARGO_BIN_EXE_rlt")).arg("check").arg(root.join("process.yaml")).output_for(120).unwrap();
    assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stderr));
    let out = Command::new(env!("CARGO_BIN_EXE_rlt"))
        .arg("run").arg(root.join("process.yaml"))
        .arg("--scenario").arg(root.join("scenario.yaml"))
        .arg("--projects").arg(root.join("projects"))
        .output_for(600).unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("PASS scenario"), "{said}");
}

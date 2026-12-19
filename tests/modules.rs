//! Modules on both interpreters. The Rust interpreter (`Relentless::run_workflow`) runs an `import` of a module built in
//! Rust (its `with:` variables bound for it, its `postcondition` slot strengthening the export's postcondition) and of a
//! module loaded from its folder (its script rebased there); `rlt.import` and `rlt.check` report an unknown export. The
//! YAML path: `examples/modules` checks clean and plays through its scenario on the process runner.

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
    let hello = || func("hello", Contract::default().post("yes"), |rlt| Ok(rlt.var("who") == Some("team")));
    Module::new("greet", "0.1.0", ".").export("hello", hello()).export("both", seq([hello(), hello()]))
}

/// The instance on `dir` with the module `greet` and two evaluators of the caller: `yes` (met) and `no` (not).
fn open(dir: &Path) -> Relentless {
    Relentless::open(dir).unwrap().modules([greet()]).evaluators([
        Evaluator::native("yes", |_| Evaluation::binary(true)),
        Evaluator::native("no", |_| Evaluation::binary(false)),
    ])
}

/// `with:` binds the export's variables while it runs, and only then.
#[test]
fn an_import_runs_with_its_variables() {
    let d = project();
    let mut rlt = open(d.path());
    assert!(rlt.run_workflow(&import(Import::new("greet.hello").with("who", "team"))).unwrap());
    assert!(!rlt.run_workflow(&import("greet.hello")).unwrap(), "unbound: not met");
    assert_eq!(rlt.var("who"), None, "the binding ends with the import");
    let w = rlt.import(Import::new("greet.hello").with("who", "team")).unwrap();
    assert!(rlt.run_workflow(&w).unwrap(), "rlt.import gives the resolved term");
}

/// A slot fill only adds: an unmet added condition makes the export unmet, on an atom and on a `seq` alike.
#[test]
fn a_slot_fill_strengthens_the_postcondition() {
    let d = project();
    let mut rlt = open(d.path());
    let with = |name: &str, post: &str| import(Import::new(name).with("who", "team").post(post));
    assert!(rlt.run_workflow(&with("greet.hello", "yes")).unwrap());
    assert!(!rlt.run_workflow(&with("greet.hello", "no")).unwrap(), "the caller's `no` is added to the atom's postcondition");
    assert!(rlt.run_workflow(&with("greet.both", "yes")).unwrap());
    assert!(!rlt.run_workflow(&with("greet.both", "no")).unwrap(), "checked after the seq as a whole");
}

/// An unknown export or module is an `Err` of `rlt.import` and of the run, and an error of `rlt.check`.
#[test]
fn an_unknown_export_is_an_error() {
    let d = project();
    let mut rlt = open(d.path());
    assert!(rlt.import("greet.nope").unwrap_err().to_string().contains("exports no `nope`"));
    assert!(rlt.run_workflow(&import("other.x")).unwrap_err().to_string().contains("no module named `other`"));
    let found = rlt.check(&seq([skip("a"), import("greet.nope")]), Vec::<String>::new());
    assert!(found.iter().any(|f| f.is_error() && f.problem.path == "workflow.seq[1].import"), "{found:?}");
    assert!(rlt.check(&import(Import::new("greet.hello")), Vec::<String>::new()).is_empty());
}

/// A module loaded from its folder runs on the Rust interpreter: `greet.stamp` is a script of `examples/modules/greet`,
/// run from that folder's `scripts/` in the project.
#[test]
fn a_module_from_its_folder_runs_on_the_rust_interpreter() {
    let d = project();
    let greet = Module::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/modules/greet")).unwrap();
    let mut rlt = Relentless::open(d.path()).unwrap().modules([greet]);
    assert!(rlt.run_workflow(&import("greet.stamp")).unwrap());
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

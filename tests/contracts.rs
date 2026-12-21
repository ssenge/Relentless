//! Contracts at run time on three kinds of workflow, all on the one executor: `rlt run` of a goal over a named agent atom
//! (a fake `claude` that writes `src/lib.txt` and an ignored `build.log`), `rlt run` of a file of phases of script atoms,
//! and `Workflow::run` of script atoms. Each path: a
//! precondition that does not hold keeps the atom from running; a write outside `writes` fails the atom (inside, and
//! ignored files, pass; no `writes`, no check); an atom's invariant holds beside the run's.

mod common;

use common::Bounded;
use relentless::prelude::*;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn write(dir: &Path, name: &str, content: &str) {
    let p = dir.join(name);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, content).unwrap();
}

fn chmod_x(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir).output_bounded().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The fake agent: the work (`src/lib.txt`) and a log git ignores.
const FAKE_CLAUDE: &str = r#"#!/bin/sh
for a in "$@"; do
  if [ "$a" = "--version" ]; then echo "fake-claude 0.0.0"; exit 0; fi
done
echo work > src/lib.txt
echo log > build.log
printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"result":"done","usage":{"output_tokens":1},"total_cost_usd":0.01}'
"#;

/// A script evaluator met when `test` holds.
fn evaluator(test: &str) -> String {
    format!("#!/bin/sh\nif {test}; then echo '{{\"met\":true}}'; else echo '{{\"met\":false,\"rationale\":\"no\"}}'; fi\n")
}

/// A git project on `main` with the fake agent, the evaluators `worked` (the work is there), `clean` (it is not), `yes`
/// and `no`, and `rlt/loop.yaml` whose one atom `worker` is `atom`.
fn loop_project(atom: &str, top: &str) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    for args in [&["init", "-q", "-b", "main"][..], &["config", "user.email", "t@t"], &["config", "user.name", "t"]] {
        git(d, args);
    }
    write(d, "src/lib.txt", "base\n");
    write(d, ".gitignore", "rlt/state/\nrlt/private/\nbin/\n.home/\n*.log\n");
    write(d, "rlt/loop.yaml", &format!(
        "roles: {{ worker: {{ agent: claude, model: \"fake\" }} }}\natoms:\n  worker: {atom}\n\
         workflow: {{ seq: [worker], until: worked }}\nsummary: {{ enabled: false }}\n{top}"));
    for (name, test) in [("worked", "grep -q work src/lib.txt"), ("clean", "! grep -q work src/lib.txt"), ("yes", "true"), ("no", "false")] {
        write(d, &format!("rlt/evaluators/{name}.sh"), &evaluator(test));
        chmod_x(&d.join(format!("rlt/evaluators/{name}.sh")));
    }
    write(d, "rlt/state/STATE.md", "do work\n");
    write(d, "bin/claude", FAKE_CLAUDE);
    chmod_x(&d.join("bin/claude"));
    git(d, &["add", "-A"]);
    git(d, &["commit", "-qm", "base"]);
    tmp
}

/// `rlt run rlt/loop.yaml --max-sessions 1` on the project.
fn run_loop(d: &Path) -> (Option<i32>, String) {
    let path = format!("{}:{}", d.join("bin").display(), std::env::var("PATH").unwrap_or_default());
    let out = Command::new(env!("CARGO_BIN_EXE_rlt")).args(["run", "rlt/loop.yaml", "--max-sessions", "1"]).current_dir(d)
        .env("PATH", path).env("HOME", d.join(".home")).output_bounded().unwrap();
    (out.status.code(), said(&out))
}

/// Whether the work landed on `main`.
fn landed(d: &Path) -> bool {
    git(d, &["show", "main:src/lib.txt"]) == "work"
}

#[test]
fn a_goals_atom_keeps_work_inside_writes_and_ignores_ignored_files() {
    let d = loop_project("{ writes: [\"src/**\"] }", "");
    let (code, text) = run_loop(d.path());
    assert_eq!(code, Some(0), "{text}");
    assert!(landed(d.path()), "{text}");
}

#[test]
fn a_goals_atom_rolls_back_a_write_outside_writes() {
    let d = loop_project("{ writes: [\"docs/**\"] }", "");
    let (code, text) = run_loop(d.path());
    assert_eq!(code, Some(4), "{text}");
    assert!(!landed(d.path()) && text.contains("outside its `writes`") && text.contains("src/lib.txt"), "{text}");
    assert!(!text.contains("build.log"), "an ignored file is no write: {text}");
}

#[test]
fn a_goals_atom_rolls_back_an_unmet_postcondition() {
    let d = loop_project("{ postcondition: [no] }", "");
    let (code, text) = run_loop(d.path());
    assert_eq!(code, Some(4), "{text}");
    assert!(!landed(d.path()) && text.contains("worker: not met yet, round 2: no"), "{text}");
}

#[test]
fn a_goals_atom_does_not_run_an_atom_whose_precondition_does_not_hold() {
    let d = loop_project("{ precondition: [no] }", "");
    let (code, text) = run_loop(d.path());
    assert_eq!(code, Some(3), "{text}");
    assert!(text.contains("`worker` does not run: its precondition `no` does not hold"), "{text}");
    assert!(!text.contains("session #1"), "no session ran: {text}");
}

/// The atom's invariant is added to the run's: `clean` (met before the work, unmet after) is the atom's, `yes` the run's.
#[test]
fn a_goals_atom_holds_an_atoms_invariant_beside_the_runs() {
    let d = loop_project("{ invariant: { conditions: [clean] } }", "invariant: { conditions: [yes] }\n");
    let (code, text) = run_loop(d.path());
    assert_eq!(code, Some(4), "{text}");
    assert!(!landed(d.path()) && text.contains("invariant `clean` was met before the atom"), "{text}");
}

/// A process of script atoms in a git project: `steps` are the phase's items; `step.sh <files>` writes the files.
fn process_project(steps: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("project");
    fs::create_dir_all(&d).unwrap();
    for args in [&["init", "-q", "-b", "main"][..], &["config", "user.email", "t@t"], &["config", "user.name", "t"]] {
        git(&d, args);
    }
    write(&d, ".gitignore", "rlt/private/\n*.log\n");
    write(&d, "README", "x\n");
    git(&d, &["add", "-A"]);
    git(&d, &["commit", "-qm", "base"]);
    let file = tmp.path().join("process.yaml");
    // the script in the folder of the workflow file's name, beside it
    write(&tmp.path().join("process"), "step.sh", "#!/bin/sh\nfor f in \"$@\"; do mkdir -p \"$(dirname \"$f\")\"; echo x > \"$f\"; done\necho '{\"met\":true}'\n");
    chmod_x(&tmp.path().join("process/step.sh"));
    write(tmp.path(), "process.yaml", &format!(
        "evaluators: {{ yes: {{ command: \"true\" }}, no: {{ command: \"false\" }}, clean: {{ command: \"test ! -f dirt\" }} }}\n\
         workflow:\n  seq:\n  - id: p\n    name: P\n    seq:\n{steps}"));
    (tmp, file)
}

fn run_process(file: &Path, d: &Path) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_rlt")).arg("run").arg(file).arg(d).current_dir(d)
        .env("HOME", d.parent().unwrap()).output_bounded().unwrap();
    (out.status.code(), said(&out))
}

#[test]
fn the_runner_halts_before_an_atom_whose_precondition_does_not_hold() {
    let (tmp, file) = process_project("    - script: { id: first, run: \"./step.sh a.txt\" }\n    - script: { id: second, run: \"./step.sh b.txt\", precondition: [no] }\n");
    let d = tmp.path().join("project");
    let (code, text) = run_process(&file, &d);
    assert_eq!(code, Some(3), "{text}");
    assert!(text.contains("does not run: its precondition `no` does not hold"), "{text}");
    assert!(d.join("a.txt").exists() && !d.join("b.txt").exists(), "{text}");
}

/// A script that writes inside its `writes` (and an ignored log) is done; one that writes outside fails, naming the path.
#[test]
fn the_runner_fails_an_atom_that_writes_outside_writes() {
    let (tmp, file) = process_project("    - script: { id: inside, run: \"./step.sh out/a.txt x.log\", writes: [out/] }\n    \
                                       - script: { id: outside, run: \"./step.sh stray.txt\", writes: [out/], precondition: [yes] }\n");
    let d = tmp.path().join("project");
    let (code, text) = run_process(&file, &d);
    assert_ne!(code, Some(0), "{text}");
    assert!(text.contains("outside its `writes`") && text.contains("stray.txt"), "{text}");
    assert!(!text.contains("x.log") && !text.contains("out/a.txt"), "the first step's files are no violation: {text}");
}

#[test]
fn the_runner_checks_no_writes_where_none_are_declared() {
    let (tmp, file) = process_project("    - script: { id: any, run: \"./step.sh stray.txt\" }\n");
    let d = tmp.path().join("project");
    let (code, text) = run_process(&file, &d);
    assert_eq!(code, Some(0), "{text}");
}

/// An atom's invariant `clean` holds over an atom that keeps it met and fails the one whose work breaks it.
#[test]
fn the_runner_holds_a_steps_invariant() {
    let (tmp, file) = process_project("    - script: { id: tidy, run: \"./step.sh a.txt\", invariant: { conditions: [clean] } }\n    \
                                       - script: { id: messy, run: \"./step.sh dirt\", invariant: { conditions: [clean] } }\n");
    let d = tmp.path().join("project");
    let (code, text) = run_process(&file, &d);
    assert_ne!(code, Some(0), "{text}");
    assert!(text.contains("invariant `clean` was met before the atom") && text.contains("messy"), "{text}");
}

/// A git project on `main` for a term built in Rust.
fn repo() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    for args in [&["init", "-q", "-b", "main"][..], &["config", "user.email", "t@t"], &["config", "user.name", "t"]] {
        git(d.path(), args);
    }
    write(d.path(), "README", "x\n");
    write(d.path(), ".gitignore", "*.log\n");
    git(d.path(), &["add", "-A"]);
    git(d.path(), &["commit", "-qm", "base"]);
    d
}

/// A script atom that writes `file` and is met.
fn writer(file: &str) -> Workflow {
    script(&format!("mkdir -p \"$(dirname {file})\" && echo x > {file}")).id(file)
}

/// Whether `w` was met on the run current here.
fn met(w: Workflow) -> bool {
    match w.run() {
        Ok(()) => true,
        Err(Fatal::Unmet(_)) => false,
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn the_interpreter_holds_an_atom_to_its_writes() {
    let d = repo();
    let _rlt = Relentless::open(d.path()).unwrap().enter();
    assert!(met(writer("src/a.rs").writes("src/**")), "inside its writes");
    assert!(!met(writer("docs/b.md").writes("src/**")), "outside: unmet");
    assert!(met(writer("c.log").writes("src/**")), "an ignored file is no write");
    assert!(met(writer("d.txt")), "no writes: no check");
}

/// An invariant condition met at an atom's start that its work breaks makes the atom unmet; once broken, it holds nothing.
#[test]
fn the_interpreter_holds_an_atoms_invariant() {
    let d = repo();
    let clean = Evaluator::native("clean", |ctx| Evaluation::binary(!ctx.dir().join("dirt").exists()));
    let _rlt = Relentless::open(d.path()).unwrap().evaluators([clean]).enter();
    let keep = || Invariant { conditions: vec!["clean".into()], ..Invariant::default() };
    assert!(met(writer("tidy").invariant(keep())), "`clean` stays met");
    assert!(!met(writer("dirt").invariant(keep())), "the atom broke `clean`");
    assert!(met(writer("more").invariant(keep())), "not met at its start: nothing to keep");
}

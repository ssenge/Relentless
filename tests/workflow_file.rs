//! One workflow format, one command: `rlt run <file>` runs a loop or a process, told apart by the file's keys, and every
//! command that takes a file says which type it wants when it gets the other.

mod common;

use common::Bounded;
use std::path::Path;
use std::process::{Command, Output};

const LOOP: &str = "steps: { w: {} }\nsequence: { steps: [w], done_if: g }\nsummary: { enabled: false }\n";
const PROCESS: &str = "phases:\n- id: p\n  name: P\n  steps:\n  - { id: s, name: S, kind: script, run: s.sh }\n";

/// A folder holding a loop file (with its evaluator beside it) and a process file (with its script).
fn files() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    std::fs::create_dir_all(d.join("evaluators")).unwrap();
    std::fs::write(d.join("loop.yaml"), LOOP).unwrap();
    std::fs::write(d.join("evaluators/g.sh"), "#!/bin/sh\necho '{\"met\":true}'\n").unwrap();
    std::fs::write(d.join("process.yaml"), PROCESS).unwrap();
    std::fs::write(d.join("s.sh"), "#!/bin/sh\necho '{\"met\": true, \"rationale\": \"ran\"}'\n").unwrap();
    tmp
}

/// `rlt <args>` in `dir`, bounded.
fn rlt(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rlt")).args(args).current_dir(dir).env("HOME", dir).output_bounded().unwrap()
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// `rlt check` checks either type: a loop's report, a process's evaluation.
#[test]
fn check_takes_either_type() {
    let tmp = files();
    let d = tmp.path();
    let out = rlt(d, &["check", "loop.yaml", "--json"]);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", said(&out)));
    assert_eq!(report["config"], "loop.yaml", "{report}");
    assert!(report["problems"].as_array().unwrap().iter().all(|p| p["path"] != "sequence.done_if"), "g resolves beside the file: {report}");
    let out = rlt(d, &["check", "process.yaml"]);
    let evaluation: serde_json::Value = serde_json::from_str(String::from_utf8_lossy(&out.stdout).lines().last().unwrap()).unwrap();
    assert_eq!(evaluation["met"], true, "{}", said(&out));
}

/// `show` takes a process file, `plan` and `evaluate` a loop file; each refuses the other type, naming it.
#[test]
fn a_command_of_one_type_refuses_a_file_of_the_other() {
    let tmp = files();
    let d = tmp.path();
    for (args, want) in [
        (&["show", "loop.yaml", "--list"][..], "rlt show takes a process file; loop.yaml is a loop"),
        (&["plan", "process.yaml"][..], "rlt plan takes a loop file; process.yaml is a process"),
        (&["evaluate", "process.yaml", "g"][..], "rlt evaluate takes a loop file; process.yaml is a process"),
    ] {
        let out = rlt(d, args);
        assert!(!out.status.success() && said(&out).contains(want), "{args:?}: {}", said(&out));
    }
    let out = rlt(d, &["show", "process.yaml", "--list"]);
    let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", said(&out)));
    assert_eq!(list[0]["label"], "1.1 S", "{list}");
}

/// `rlt run` takes a flag of the file's type only; one of the other type is an error naming the file's type.
#[test]
fn a_flag_of_the_other_type_is_refused_naming_the_files_type() {
    let tmp = files();
    let d = tmp.path();
    for (args, want) in [
        (&["run", "loop.yaml", "--from", "s"][..], "`--from` is a flag of a process; loop.yaml is a loop"),
        (&["run", "loop.yaml", "--scenario", "x.yaml"][..], "`--scenario` is a flag of a process; loop.yaml is a loop"),
        (&["run", "process.yaml", "--max-sessions", "1"][..], "`--max-sessions` is a flag of a loop; process.yaml is a process"),
        (&["run", "process.yaml", "--detach"][..], "`--detach` is a flag of a loop; process.yaml is a process"),
    ] {
        let out = rlt(d, args);
        assert!(!out.status.success() && said(&out).contains(want), "{args:?}: {}", said(&out));
    }
}

/// What is gone stays gone: `rlt process`, the global `--config`, `rlt run`'s show flags, and a `rlt schema` that
/// doesn't say which; the two schemas name their type.
#[test]
fn the_removed_forms_are_refused_and_each_schema_names_its_type() {
    let tmp = files();
    let d = tmp.path();
    for args in [
        &["process", "process.yaml", "--check"][..],
        &["--config", "loop.yaml", "check"][..],
        &["run", "process.yaml", "--list"][..],
        &["schema"][..],
    ] {
        assert!(!rlt(d, args).status.success(), "{args:?} must fail");
    }
    for (which, title) in [("loop", "loop file"), ("process", "process file")] {
        let out = rlt(d, &["schema", which]);
        let schema: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(schema["title"], title);
    }
}

/// A `--resume` continues the run of the file it was started with: another file is refused, naming both, for a loop
/// and for a process alike.
#[test]
fn a_resume_with_another_file_is_refused_naming_both() {
    let tmp = files();
    let d = tmp.path();
    let project = d.join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(d.join("other.yaml"), LOOP).unwrap();
    std::fs::write(d.join("other-process.yaml"), PROCESS).unwrap();
    let p = project.to_str().unwrap();
    for (started, ty, resumed) in [
        ("loop.yaml", relentless::workflow_file::Type::Loop, "other.yaml"),
        ("process.yaml", relentless::workflow_file::Type::Process, "other-process.yaml"),
    ] {
        relentless::workflow_file::record(&project, &d.join(started), ty).unwrap();
        let out = rlt(d, &["run", resumed, p, "--resume"]);
        let text = said(&out);
        assert!(!out.status.success() && text.contains("--resume: the run in"), "{resumed}: {text}");
        assert!(text.contains(started) && text.contains(resumed), "names both files: {text}");
    }
}

/// `rlt doctor` without a file checks the host only.
#[test]
fn doctor_without_a_file_checks_only_the_host() {
    let tmp = files();
    let out = rlt(tmp.path(), &["doctor", "--json"]);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", said(&out)));
    assert!(report["config"].is_null(), "no file, no config facts: {report}");
}

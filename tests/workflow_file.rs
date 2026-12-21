//! One workflow format, one executor: `rlt run <file>` runs any term, and every command that takes a file takes any
//! workflow file.

mod common;

use common::Bounded;
use std::path::Path;
use std::process::{Command, Output};

const LOOP: &str = "atoms: { w: {} }\nworkflow: { seq: [w], until: g }\nsummary: { enabled: false }\n";
const PROCESS: &str = "workflow: { seq: [{ id: p, name: P, seq: [{ script: { id: s, name: S, run: s.sh } }] }] }\n";

/// A folder holding a loop-shaped workflow file and a process-shaped one, each with the folder of its name beside it (the
/// evaluator, the script).
fn files() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    for folder in ["loop", "process"] {
        std::fs::create_dir_all(d.join(folder).join("evaluators")).unwrap();
        std::fs::write(d.join(folder).join("evaluators/g.sh"), "#!/bin/sh\necho '{\"met\":true}'\n").unwrap();
    }
    std::fs::write(d.join("loop.yaml"), LOOP).unwrap();
    std::fs::write(d.join("process.yaml"), PROCESS).unwrap();
    std::fs::write(d.join("process/s.sh"), "#!/bin/sh\necho '{\"met\": true, \"rationale\": \"ran\"}'\n").unwrap();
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
    assert!(report["problems"].as_array().unwrap().iter().all(|p| p["path"] != "workflow.until"), "g resolves beside the file: {report}");
    let out = rlt(d, &["check", "process.yaml"]);
    let evaluation: serde_json::Value = serde_json::from_str(String::from_utf8_lossy(&out.stdout).lines().last().unwrap()).unwrap();
    assert_eq!(evaluation["met"], true, "{}", said(&out));
}

/// `show`, `plan` and `evaluate` take any workflow file: a loop-shaped one is listed, a process-shaped one planned and
/// its evaluator asked.
#[test]
fn every_command_takes_any_workflow_file() {
    let tmp = files();
    let d = tmp.path();
    let out = rlt(d, &["show", "loop.yaml", "--list"]);
    let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", said(&out)));
    assert_eq!(list[0]["id"], "w", "{list}");
    let out = rlt(d, &["show", "process.yaml", "--list"]);
    let list: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", said(&out)));
    assert_eq!(list[0]["label"], "1.1 S", "{list}");
    let out = rlt(d, &["plan", "process.yaml"]);
    assert!(out.status.success(), "{}", said(&out));
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(d.join("process/evaluators/g.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let out = rlt(d, &["evaluate", "process.yaml", "g"]);
    assert!(said(&out).contains("\"met\":true"), "{}", said(&out));
}

/// `rlt run` takes every flag for every file: a re-entry's `--from` on a loop-shaped file names no step of it.
#[test]
fn every_flag_goes_with_every_file() {
    let tmp = files();
    let d = tmp.path();
    let out = rlt(d, &["run", "loop.yaml", "--from", "nosuch"]);
    assert!(!out.status.success() && said(&out).contains("--from `nosuch` names no step"), "{}", said(&out));
}

/// What is gone stays gone: `rlt process`, the global `--config`, `rlt run`'s show flags, and a `rlt schema` that
/// doesn't say which; the two schemas name their type.
#[test]
fn the_removed_forms_are_refused_and_the_schema_is_the_workflow_files() {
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
    for gone in ["loop", "process"] {
        assert!(!rlt(d, &["schema", gone]).status.success(), "`rlt schema {gone}` is gone");
    }
    let out = rlt(d, &["schema", "workflow"]);
    let schema: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(schema["title"], "workflow file");
    for old in ["steps: { w: {} }\nsequence: { steps: [w], until: g }\n", "phases: [{ id: p, name: P, steps: [] }]\n"] {
        std::fs::write(d.join("old.yaml"), old).unwrap();
        assert!(!rlt(d, &["check", "old.yaml"]).status.success(), "the old form is refused: {old}");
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
    for (started, resumed) in [("loop.yaml", "other.yaml"), ("process.yaml", "other-process.yaml")] {
        relentless::workflow_file::record(&project, &d.join(started)).unwrap();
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

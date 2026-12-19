//! Refresh by read set (`refresh(s) = u_s + ¬u_s·s`) on a chain of script steps, a → b → c: a reads `input.txt` and writes
//! `a.txt`, b reads `a.txt` and writes `b.txt` (its first character), c reads `b.txt` and writes `c.txt`. Every step logs
//! that it ran to `.git/ran`, so each assertion reads what really ran. No agent is involved. And `examples/refresh` played
//! through its scenario: the same rule on the process runner, an agent atom and an `each` refreshed per item.

mod common;

use common::Bounded;
use std::path::Path;
use std::process::Command;

use relentless::prelude::*;
use relentless::workflow::{Flow, ReadSet, Run};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn write_exe(p: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(p, text).unwrap();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A repo on `main` with the input and the three steps' scripts.
fn project() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    for args in [&["init", "-q", "-b", "main"][..], &["config", "user.email", "t@t"], &["config", "user.name", "t"]] {
        git(d, args);
    }
    std::fs::create_dir_all(d.join("rlt/evaluators")).unwrap();
    for (step, work) in [("a", "cat input.txt > a.txt"), ("b", "head -c 1 a.txt > b.txt"), ("c", "cat b.txt > c.txt"),
                         ("d", "true")] {
        write_exe(&d.join(format!("rlt/evaluators/{step}.sh")), &format!(
            "#!/bin/sh\n{work}\necho {step} >> .git/ran\necho '{{\"met\": true, \"rationale\": \"{step} ran\"}}'\n"));
    }
    std::fs::write(d.join("input.txt"), "1x\n").unwrap();
    git(d, &["add", "-A"]);
    git(d, &["commit", "-qm", "start"]);
    tmp
}

/// One pass over the chain, then the free step `d` that declares no reads; what ran, in order.
fn pass(d: &Path, run: Run) -> Vec<String> {
    let _ = std::fs::remove_file(d.join(".git/ran"));
    let f = Flow::new(Relentless::open(d).unwrap().memory(false), run);
    let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let (input, a, b, c) = (v(&["input.txt"]), v(&["a.txt"]), v(&["b.txt"]), v(&["c.txt"]));
    for (name, reads, writes) in [("a", &input, &a), ("b", &a, &b), ("c", &b, &c)] {
        let set = ReadSet { reads: Some(reads), writes: Some(writes) };
        f.script_step(name, &Evaluator::script(name, format!("rlt/evaluators/{name}.sh")), set).unwrap();
    }
    f.script_step("d", &Evaluator::script("d", "rlt/evaluators/d.sh"), ReadSet::default()).unwrap();
    f.flush().unwrap();
    std::fs::read_to_string(d.join(".git/ran")).unwrap_or_default().lines().map(String::from).collect()
}

/// The kind of each of step `name`'s entries in the history, in order.
fn kinds(d: &Path, name: &str) -> Vec<String> {
    let text = std::fs::read_to_string(d.join(relentless::workflow::HISTORY)).unwrap();
    text.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|e| e["step"] == name).map(|e| e["kind"].as_str().unwrap_or_default().to_string()).collect()
}

fn from_a() -> Run {
    Run { from: Some("a".into()), ..Run::default() }
}

/// Re-entered at a with its output unchanged, b and c are refreshed; d, which reads everything, runs.
#[test]
fn an_unchanged_read_set_refreshes_the_steps_after_the_reentry() {
    let tmp = project();
    let d = tmp.path();
    assert_eq!(pass(d, Run::default()), ["a", "b", "c", "d"]);
    assert_eq!(pass(d, from_a()), ["a", "d"], "the re-entry step always runs; b and c refreshed");
    assert_eq!(kinds(d, "b"), ["tool", "refreshed"]);
    assert_eq!(kinds(d, "c"), ["tool", "refreshed"]);
    assert_eq!(kinds(d, "d"), ["tool", "tool"], "no reads: no refresh check, it runs");
}

/// A's output changed: b runs again; c runs again only when b's output changed.
#[test]
fn a_changed_read_runs_the_step_again_and_only_a_changed_output_goes_on() {
    let tmp = project();
    let d = tmp.path();
    pass(d, Run::default());
    std::fs::write(d.join("input.txt"), "1y\n").unwrap();
    git(d, &["commit", "-qam", "the input, same first character"]);
    assert_eq!(pass(d, from_a()), ["a", "b", "d"], "b's output stayed `1`: c refreshed");
    assert_eq!(kinds(d, "b"), ["tool", "stale", "tool"]);
    assert_eq!(kinds(d, "c"), ["tool", "refreshed"]);
    std::fs::write(d.join("input.txt"), "2y\n").unwrap();
    git(d, &["commit", "-qam", "the input, a new first character"]);
    assert_eq!(pass(d, from_a()), ["a", "b", "c", "d"]);
    assert_eq!(kinds(d, "c"), ["tool", "refreshed", "stale", "tool"]);
    assert_eq!(std::fs::read_to_string(d.join("c.txt")).unwrap(), "2");
}

/// A step's output changed by someone else since its result is no longer its result: it runs again. After a reset, and
/// with a new file under a glob a step reads, it runs too.
#[test]
fn a_changed_write_a_reset_and_a_new_read_run_the_step_again() {
    let tmp = project();
    let d = tmp.path();
    pass(d, Run::default());
    std::fs::write(d.join("c.txt"), "edited by hand").unwrap();
    git(d, &["commit", "-qam", "a human edits c's result"]);
    assert_eq!(pass(d, from_a()), ["a", "c", "d"]);
    assert_eq!(std::fs::read_to_string(d.join("c.txt")).unwrap(), "1", "c wrote its result again");
    let stale = std::fs::read_to_string(d.join(relentless::workflow::HISTORY)).unwrap();
    assert!(stale.lines().any(|l| l.contains("\"stale\"") && l.contains("c.txt")), "{stale}");
    assert_eq!(pass(d, Run { reset: true, ..from_a() }), ["a", "b", "c", "d"], "a reset takes the results back");
    // a new file under a glob b reads
    std::fs::write(d.join("a.txt.new"), "").unwrap();
    let (input, globbed) = (vec!["input.txt".to_string()], vec!["a.txt*".to_string()]);
    let f = Flow::new(Relentless::open(d).unwrap().memory(false), from_a());
    f.script_step("a", &Evaluator::script("a", "rlt/evaluators/a.sh"), ReadSet { reads: Some(&input), writes: None }).unwrap();
    let _ = std::fs::remove_file(d.join(".git/ran"));
    f.script_step("b", &Evaluator::script("b", "rlt/evaluators/b.sh"), ReadSet { reads: Some(&globbed), writes: None }).unwrap();
    assert_eq!(std::fs::read_to_string(d.join(".git/ran")).unwrap(), "b\n", "a new file under its reads: b runs");
}

/// `examples/refresh` plays through its scenario without tokens: re-entered where nothing changes, the agent atom and both
/// items of the `each` are refreshed; re-entered with a note that changes one part, only that part's item runs.
#[test]
fn the_refresh_example_plays_through_its_scenario() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/refresh");
    let out = Command::new(env!("CARGO_BIN_EXE_rlt"))
        .arg("run").arg(root.join("process.yaml"))
        .arg("--scenario").arg(root.join("scenario.yaml"))
        .arg("--projects").arg(root.join("projects"))
        .output_for(600).unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("PASS scenario"), "{said}");
}

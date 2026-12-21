//! The demo played with scripted agents, no tokens: the four Rust versions of `examples/demo.rs` and the YAML file
//! `examples/demo.yaml`, on a copy of `examples/demo/projects/demo`, each in three plays: the fix reaches the bar and the
//! human approves (met); the fix never reaches it in three rounds (`give_up` blocks with its reason, the gate is never
//! asked); the human says no at the gate (blocked).

mod common;

#[allow(dead_code)]
#[path = "../examples/demo.rs"]
mod demo;

use common::Bounded;
use relentless::prelude::*;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// The plays share the process's environment (the scripted agents' scenario): one at a time.
static ENV: Mutex<()> = Mutex::new(());

/// The reason `give_up` blocks with.
const GAVE_UP: &str = "the fix did not reach the bar in three rounds";

/// How a play goes.
#[derive(Clone, Copy, PartialEq)]
enum Play {
    /// the fix reaches the bar, the human says yes
    Approved,
    /// the ruler grades the readability 50: the bar is never reached
    NeverReached,
    /// the fix reaches the bar, the human says no
    Refused,
}

/// A Rust version of the demo, by name.
type Version = (&'static str, fn() -> Outcome);

/// The four Rust versions.
const VERSIONS: [Version; 4] = [("as_term", || demo::as_term().run()), ("as_term_v2", || demo::as_term_v2().run()),
                                                ("step_by_step", demo::step_by_step), ("with_control_flow", demo::with_control_flow)];

/// The demo's folder.
fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/demo")
}

/// `text` with `from` replaced by `to`, which must be there.
fn replaced(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "the demo's scenario has `{from}`");
    text.replace(from, to)
}

/// The demo's scenario for `play`, written under `root`.
fn scenario(root: &Path, play: Play) -> PathBuf {
    let mut text = std::fs::read_to_string(folder().join("scenario.yaml")).unwrap();
    if play != Play::Approved {
        text = replaced(&text, "exit: 0", "exit: 3");
    }
    match play {
        Play::Approved => {}
        Play::NeverReached => {
            text = replaced(&text, r#""met": true, "value": 90"#, r#""met": false, "value": 50"#);
            text = replaced(&text, r"add.py: 'return a \+ b'", "add.py: 'wrong on purpose'");
        }
        Play::Refused => text = replaced(&text, "say: 'yes'", "say: 'no'"),
    }
    let path = root.join("scenario.yaml");
    std::fs::write(&path, text).unwrap();
    path
}

/// The scripted `claude` and `codex` (`rlt scripted-agent`) on `PATH`, playing `scenario`, and a throwaway `HOME`.
fn scripted(root: &Path, scenario: &Path) {
    let (bin, home) = (root.join("bin"), root.join("home"));
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    for agent in ["claude", "codex"] {
        let wrapper = bin.join(agent);
        std::fs::write(&wrapper, format!("#!/bin/sh\nexec \"{}\" scripted-agent {agent} \"$@\"\n", env!("CARGO_BIN_EXE_rlt"))).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = std::env::var("PATH").unwrap_or_default();
    if !path.starts_with(&bin.display().to_string()) {
        std::env::set_var("PATH", format!("{}:{path}", bin.display()));
    }
    std::env::set_var("HOME", &home);
    for (k, v) in [("GIT_AUTHOR_NAME", "t"), ("GIT_AUTHOR_EMAIL", "t@t"), ("GIT_COMMITTER_NAME", "t"), ("GIT_COMMITTER_EMAIL", "t@t")] {
        std::env::set_var(k, v);
    }
    std::env::set_var("RLT_SCENARIO", scenario);
    std::env::set_var("RLT_SCENARIO_LOG", root.join("calls.jsonl"));
}

/// A git repository holding the demo's `add.py`.
fn project(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(folder().join("projects/demo/add.py"), dir.join("add.py")).unwrap();
    let git = |args: &[&str]| assert!(Command::new("git").arg("-C").arg(&dir).args(args).status().unwrap().success());
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "start"]);
    dir
}

/// The human at the gate: answers the first ask with `answer`.
fn human(dir: &Path, answer: &'static str) -> std::thread::JoinHandle<()> {
    let dir = dir.to_path_buf();
    std::thread::spawn(move || {
        let ask = common::wait_open_ask(&dir);
        relentless::core::asks::answer(&dir, &ask.id, answer, "test", relentless::util::now_epoch()).unwrap();
    })
}

/// `add.py` as `main` holds it.
fn kept(dir: &Path) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(["show", "main:add.py"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Each Rust version played as `play` on a fresh project: how it ended, and the project.
fn rust(root: &Path, play: Play) -> Vec<(&'static str, Outcome, PathBuf)> {
    VERSIONS.iter().map(|(name, version)| {
        let dir = project(root, name);
        let answer = match play {
            Play::Approved => Some(human(&dir, "yes")),
            Play::Refused => Some(human(&dir, "no")),
            Play::NeverReached => None,
        };
        let run = Relentless::open(&dir).unwrap().folder(folder()).enter();
        let outcome = version();
        drop(run);
        if let Some(h) = answer {
            h.join().unwrap();
        }
        (*name, outcome, dir)
    }).collect()
}

/// `examples/demo.yaml` played with the scenario of `play` (`rlt run --scenario`): what it printed, asserted to have
/// gone as the scenario expects.
fn yaml(root: &Path, play: Play) {
    let root_str = env!("CARGO_MANIFEST_DIR");
    let out = Command::new(env!("CARGO_BIN_EXE_rlt"))
        .current_dir(root_str)
        .args(["run", "examples/demo.yaml", "--scenario"])
        .arg(scenario(root, play))
        .args(["--projects", "examples/demo/projects"])
        .env_remove("RLT_SCENARIO")
        .env_remove("RLT_SCENARIO_LOG")
        .output_for(300)
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("1 as expected"), "the YAML demo:\n{said}");
}

/// A play: its scenario for the scripted agents, then the Rust versions and the YAML file.
fn play(play: Play) -> (tempfile::TempDir, Vec<(&'static str, Outcome, PathBuf)>) {
    let _one = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let root = tempfile::tempdir().unwrap();
    scripted(root.path(), &scenario(root.path(), play));
    let ran = rust(root.path(), play);
    yaml(root.path(), play);
    (root, ran)
}

/// (a) The fix reaches the bar, the gate is asked, the human approves: met, the fix kept on `main`.
#[test]
fn the_fix_reaching_the_bar_is_approved() {
    let (_root, ran) = play(Play::Approved);
    for (name, outcome, dir) in ran {
        outcome.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(kept(&dir).contains("return a + b"), "{name}: the fix is kept on main");
    }
}

/// (b) The fix never reaches the bar in three rounds: `give_up` blocks with its reason; the gate is never asked.
#[test]
fn a_fix_that_never_reaches_the_bar_blocks_before_the_gate() {
    let (_root, ran) = play(Play::NeverReached);
    for (name, outcome, dir) in ran {
        assert!(matches!(&outcome, Err(Fatal::Blocked(why)) if why == GAVE_UP), "{name}: {outcome:?}");
        assert!(relentless::core::asks::all(&dir).is_empty(), "{name}: the gate was asked");
    }
}

/// (c) The human says no at the gate: the run ends blocked, the fix kept for a look.
#[test]
fn a_no_at_the_gate_blocks_the_run() {
    let (_root, ran) = play(Play::Refused);
    for (name, outcome, dir) in ran {
        assert!(matches!(&outcome, Err(Fatal::Blocked(_))), "{name}: {outcome:?}");
        assert!(kept(&dir).contains("return a + b"), "{name}: the fix is kept on main");
    }
}

//! The Rust demo (`examples/demo.rs`) played with scripted agents, no tokens: its workflow, in direct style and as one
//! term, on a copy of `examples/demo/projects/demo` with the answers and the agents of `examples/demo/scenario.yaml`.

mod common;

#[allow(dead_code)]
#[path = "../examples/demo.rs"]
mod demo;

use relentless::prelude::*;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The demo's folder.
fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/demo")
}

/// The scripted `claude` and `codex` (`rlt scripted-agent`) on `PATH`, playing the demo's scenario, and a throwaway `HOME`.
fn scripted(root: &Path) {
    let (bin, home) = (root.join("bin"), root.join("home"));
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    for agent in ["claude", "codex"] {
        let wrapper = bin.join(agent);
        std::fs::write(&wrapper, format!("#!/bin/sh\nexec \"{}\" scripted-agent {agent} \"$@\"\n", env!("CARGO_BIN_EXE_rlt"))).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
    std::env::set_var("HOME", &home);
    for (k, v) in [("GIT_AUTHOR_NAME", "t"), ("GIT_AUTHOR_EMAIL", "t@t"), ("GIT_COMMITTER_NAME", "t"), ("GIT_COMMITTER_EMAIL", "t@t")] {
        std::env::set_var(k, v);
    }
    std::env::set_var("RLT_SCENARIO", folder().join("scenario.yaml"));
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

/// The human at the gate: says yes to the first ask.
fn approve(dir: &Path) -> std::thread::JoinHandle<()> {
    let dir = dir.to_path_buf();
    std::thread::spawn(move || {
        let ask = common::wait_open_ask(&dir);
        relentless::core::asks::answer(&dir, &ask.id, "yes", "test", relentless::util::now_epoch()).unwrap();
    })
}

/// The fix in direct style, then the gate; and the same workflow as one term, on a fresh project.
#[test]
fn the_demo_plays_in_direct_style_and_as_a_term() {
    let root = tempfile::tempdir().unwrap();
    scripted(root.path());
    for (name, as_term) in [("direct", false), ("term", true)] {
        let dir = project(root.path(), name);
        let human = approve(&dir);
        let run = Relentless::open(&dir).unwrap().folder(folder()).enter();
        let outcome = if as_term { (demo::fix() >> demo::approve()).run() } else { demo::fix().run().and_then(|()| demo::approve().run()) };
        outcome.unwrap_or_else(|e| panic!("{name}: {e}"));
        human.join().unwrap();
        drop(run);
        let kept = Command::new("git").arg("-C").arg(&dir).args(["show", "main:add.py"]).output().unwrap();
        let kept = String::from_utf8_lossy(&kept.stdout);
        assert!(kept.contains("return a + b"), "{name}: the fix is kept on main: {kept}");
    }
}

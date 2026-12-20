//! The generic command harness: an agent CLI described under `agents:` runs as a worker, in the YAML loop and, as
//! `Agent::Custom`, from a Rust driver (a driver's own backend is launchable, not refused).

mod common;

use common::Bounded;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

fn sh(dir: &Path, args: &[&str]) {
    let out = Command::new("git").args(args).current_dir(dir).output_bounded().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

/// A git project whose agent CLI is `agent.sh`: it commits `did_work` and prints two lines.
fn project() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(
        d.join("agent.sh"),
        "#!/bin/sh\necho \"brief: $(cat \"$1\")\" | head -c 60\n: > did_work\ngit add did_work\ngit commit -qm work\necho done\n",
    )
    .unwrap();
    fs::create_dir_all(d.join("rlt/evaluators")).unwrap();
    fs::write(
        d.join("rlt/evaluators/worked.sh"),
        "#!/bin/sh\nif [ -f did_work ]; then m=true; else m=false; fi\nprintf '{\"met\":%s,\"rationale\":\"w\"}\\n' $m\n",
    )
    .unwrap();
    for f in ["agent.sh", "rlt/evaluators/worked.sh"] {
        let mut p = fs::metadata(d.join(f)).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut p, 0o755);
        fs::set_permissions(d.join(f), p).unwrap();
    }
    fs::write(
        d.join("rlt/loop.yaml"),
        "roles: { worker: { agent: my-cli } }\n\
         agents: { my-cli: { command: [sh, \"{workdir}/agent.sh\", \"{brief_file}\"], output: text } }\n\
         atoms: { worker: {} }\n\
         workflow: { until: worked, do: { seq: [worker] } }\n\
         summary: { enabled: false }\n",
    )
    .unwrap();
    fs::write(d.join("rlt/state/STATE.md"), "").ok();
    sh(d, &["init", "-q", "-b", "main"]);
    sh(d, &["config", "user.email", "t@t"]);
    sh(d, &["config", "user.name", "t"]);
    sh(d, &["commit", "-q", "--allow-empty", "-m", "base"]);
    tmp
}

/// A configured command agent drives the loop to done, and its output lines are shown.
#[test]
fn a_configured_command_agent_runs_as_the_worker_in_the_yaml_loop() {
    let tmp = project();
    let out = Command::new(env!("CARGO_BIN_EXE_rlt"))
        .args(["run", "rlt/loop.yaml", "--max-sessions", "2"])
        .current_dir(tmp.path())
        .env("HOME", tmp.path().join(".home"))
        .output_bounded()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(0), "{said}");
    assert!(tmp.path().join("did_work").exists() && said.contains("done"), "{said}");
}

/// A name no shipped agent has and no `agents:` entry describes is refused by `rlt check`, naming the configured ones.
#[test]
fn an_unknown_agent_is_refused_and_a_shipped_name_cannot_be_a_command_agent() {
    let tmp = project();
    let cfg = tmp.path().join("rlt/loop.yaml");
    let text = fs::read_to_string(&cfg).unwrap();
    fs::write(&cfg, text.replace("roles: { worker: { agent: my-cli } }\n", "roles: { worker: { agent: nope } }\n")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rlt")).args(["check", "rlt/loop.yaml"]).current_dir(tmp.path()).output_bounded().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && said.contains("unknown agent `nope`") && said.contains("my-cli (configured)"), "{said}");
    fs::write(&cfg, text.replace("agents: { my-cli:", "agents: { claude:")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rlt")).args(["check", "rlt/loop.yaml"]).current_dir(tmp.path()).output_bounded().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("is a shipped agent"), "{said}");
}

/// A driver's own backend runs a session: it is launchable (it used to be refused), and it reports no usage.
#[test]
fn a_drivers_own_backend_is_launched_and_reports_no_usage() {
    use relentless::backend::command::{CommandBackend, CommandSpec};
    use relentless::driver::{Atom, Landing};
    use relentless::prelude::*;
    let tmp = project();
    let spec: CommandSpec = serde_yaml::from_str("command: [\"sh\", \"{workdir}/agent.sh\", \"{brief_file}\"]\n").unwrap();
    let backend = CommandBackend::new("mine", spec).unwrap();
    let rlt = Relentless::open(tmp.path()).unwrap();
    let outcome = rlt.run(&Atom::new("work").agent(Agent::Custom(Arc::new(backend))).prompt("do the work")).unwrap();
    assert_eq!(outcome.exit, 0, "the session ran");
    assert!(tmp.path().join("did_work").exists() || outcome.landed != Landing::Nothing, "{outcome:?}");
    assert_eq!(outcome.tokens, 0, "a command agent reports no tokens unless its lines do");
}

/// A preset (`qwen`) needs no `agents:` entry: it resolves by name, the run says it is experimental, and its stream is
/// read (here from a stand-in `qwen` on the PATH that writes a Claude-like stream).
#[test]
fn a_preset_agent_runs_by_name_and_says_it_is_experimental() {
    let tmp = project();
    let d = tmp.path();
    let bin = d.join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(
        bin.join("qwen"),
        "#!/bin/sh\n[ \"$1\" = --version ] && exit 0\n: > did_work\ngit add did_work\ngit commit -qm work\n\
         echo '{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"stand-in said OK\"}]}}'\n\
         echo '{\"type\":\"result\",\"usage\":{\"output_tokens\":3},\"session_id\":\"s\"}'\n",
    )
    .unwrap();
    let mut p = fs::metadata(bin.join("qwen")).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut p, 0o755);
    fs::set_permissions(bin.join("qwen"), p).unwrap();
    let cfg = d.join("rlt/loop.yaml");
    let text = fs::read_to_string(&cfg).unwrap();
    let text = text.replace("agent: my-cli", "agent: qwen");
    fs::write(&cfg, text.replace("agents: { my-cli: { command: [sh, \"{workdir}/agent.sh\", \"{brief_file}\"], output: text } }\n", "")).unwrap();
    sh(d, &["add", "-A"]);
    sh(d, &["commit", "-q", "-m", "config"]);
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
    let out = Command::new(env!("CARGO_BIN_EXE_rlt"))
        .args(["run", "rlt/loop.yaml", "--max-sessions", "2"])
        .current_dir(d)
        .env("HOME", d.join(".home"))
        .env("PATH", path)
        .output_bounded()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(0), "{said}");
    assert!(said.contains("agent `qwen` is experimental"), "{said}");
    assert!(said.contains("stand-in said OK") && d.join("did_work").exists(), "{said}");
}

/// A stand-in `opencode` on PATH: `--version` answers, `run --help` lists `flags`, and `run … <brief>` refuses `--dir` (OpenCode 2
/// does) and otherwise commits `did_work` and prints two `step_finish` lines with their own tokens and cost.
fn stand_in_opencode(d: &Path, flags: &str) {
    let bin = d.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let step = |n: u32, input: u32, output: u32, cost: &str| {
        format!(
            "echo '{{\"type\":\"step_finish\",\"sessionID\":\"s\",\"part\":{{\"type\":\"step-finish\",\"tokens\":{{\"total\":{},\"input\":{input},\"output\":{output},\"reasoning\":0,\"cache\":{{\"write\":0,\"read\":{n}}}}},\"cost\":{cost}}}}}'\n",
            input + output
        )
    };
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = --version ] && echo 'opencode 2.1.4' && exit 0\n[ \"$2\" = --help ] && echo 'usage: opencode run {flags}' && exit 0\n\
         for a in \"$@\"; do [ \"$a\" = --dir ] && echo 'error: unknown option --dir' >&2 && exit 2; done\n\
         : > did_work\ngit add did_work\ngit commit -qm work\n\
         echo '{{\"type\":\"text\",\"part\":{{\"type\":\"text\",\"text\":\"stand-in said OK\"}}}}'\n{}{}",
        step(1, 100, 10, "0.25"),
        step(2, 40, 5, "0.5")
    );
    fs::write(bin.join("opencode"), script).unwrap();
    let mut p = fs::metadata(bin.join("opencode")).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut p, 0o755);
    fs::set_permissions(bin.join("opencode"), p).unwrap();
    let cfg = d.join("rlt/loop.yaml");
    let text = fs::read_to_string(&cfg).unwrap().replace("agent: my-cli", "agent: opencode");
    fs::write(&cfg, text.replace("agents: { my-cli: { command: [sh, \"{workdir}/agent.sh\", \"{brief_file}\"], output: text } }\n", "")).unwrap();
    sh(d, &["add", "-A"]);
    sh(d, &["commit", "-q", "-m", "config"]);
}

fn run_with_stand_in(d: &Path, args: &[&str]) -> (Option<i32>, String) {
    let path = format!("{}:{}", d.join("bin").display(), std::env::var("PATH").unwrap_or_default());
    let out = Command::new(env!("CARGO_BIN_EXE_rlt")).args(args).current_dir(d).env("HOME", d.join(".home")).env("PATH", path).output_bounded().unwrap();
    (out.status.code(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

/// OpenCode 2 as the worker: the preset passes no `--dir` (the stand-in refuses it, as OpenCode 2.1.4 does), the flags it
/// does pass are in the CLI's `--help`, and the loop reaches done.
#[test]
fn the_opencode_preset_runs_against_a_cli_that_refuses_dir() {
    let tmp = project();
    stand_in_opencode(tmp.path(), "[--format] [--auto]");
    let (code, said) = run_with_stand_in(tmp.path(), &["run", "rlt/loop.yaml", "--max-sessions", "2"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("stand-in said OK") && tmp.path().join("did_work").exists(), "{said}");
}

/// A CLI whose `--help` does not list a flag the preset passes is found before the loop starts, with the flag and the
/// CLI's version, and no session runs.
#[test]
fn a_cli_that_lacks_a_flag_the_preset_passes_is_refused_before_the_loop() {
    let tmp = project();
    stand_in_opencode(tmp.path(), "[--format]");
    let (code, said) = run_with_stand_in(tmp.path(), &["check", "rlt/loop.yaml"]);
    assert_ne!(code, Some(0), "{said}");
    assert!(said.contains("does not list --auto") && said.contains("opencode 2.1.4"), "{said}");
    assert!(!tmp.path().join("did_work").exists(), "no session ran");
}

/// `examples/mixed-agents`: a command agent works, Claude (scripted) reviews, and the scenario passes without tokens.
#[test]
fn the_mixed_agents_example_plays_through() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/mixed-agents");
    let out = Command::new(env!("CARGO_BIN_EXE_rlt"))
        .arg("run")
        .arg(root.join("process.yaml"))
        .arg("--scenario")
        .arg(root.join("scenario.yaml"))
        .arg("--projects")
        .arg(root.join("projects"))
        .output_bounded()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("PASS scenario"), "{said}");
}

/// `rlt --version` names the experimental agents.
#[test]
fn the_version_names_the_experimental_agents() {
    let out = Command::new(env!("CARGO_BIN_EXE_rlt")).arg("--version").output_bounded().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success() && said.contains(env!("CARGO_PKG_VERSION")) && said.contains("experimental agents: gemini, opencode, qwen, pi"), "{said}");
}

//! `rlt doctor` — preflight diagnosis. Answers "am I set up right?" in one command.

use crate::core::config::RelentlessConfig;
use anyhow::Result;
use std::path::Path;

mod json;
pub use json::{report, BackendFacts, ConfigFacts, DoctorReport, Tier, Tiers};

/// `rlt doctor [<file>] --json`: print the [`DoctorReport`] and return its `ok`.
pub fn run_json(dir: &Path, file: Option<&Path>) -> Result<bool> {
    let r = report(dir, file);
    println!("{}", serde_json::to_string_pretty(&r)?);
    Ok(r.ok)
}

/// `rlt doctor [<file>]`: the host (the agents' CLIs, the isolation tiers, the skills), and with a workflow file
/// what that file asks of it.
pub fn run(dir: &Path, file: Option<&Path>) -> Result<()> {
    eprintln!("rlt doctor — checking your setup in {}\n", dir.display());
    let mut fail = 0;
    let worker = match file {
        None => host(&mut fail),
        Some(f) if crate::workflow_file::type_of(f).ok() == Some(crate::workflow_file::Type::Runner) => {
            let problems = crate::workflow::runner::check::check(f);
            for p in &problems {
                check(false, p, "", &mut fail);
            }
            check(problems.is_empty(), &format!("the workflow file {} is sound", f.display()), "", &mut fail);
            host(&mut fail)
        }
        Some(f) => loop_file(dir, f, &mut fail),
    };

    // are the /rlt:* skills where the worker agent looks? Reported, never failed. Report on the
    // WORKER agent specifically — NOT `agent_names().first()`, which sorts, so a codex-worker/
    // claude-evaluator config would misreport "claude" (the human invokes /rlt:* in the agent they
    // drive the project with, i.e. the worker).
    let (proj, user) = (crate::skills::installed(&worker, dir, false), crate::skills::installed(&worker, dir, true));
    if proj || user {
        eprintln!("  ✔ the /rlt:* skills are installed for `{worker}`");
    } else {
        eprintln!("  · the /rlt:* skills are not installed for `{worker}` — optional; `rlt skills install` adds them");
    }

    eprintln!();
    if fail == 0 {
        eprintln!("✔ all checks passed — you're ready: `rlt plan <file>`, then `rlt run <file>`.");
        Ok(())
    } else {
        anyhow::bail!("{fail} check(s) failed — fix the items marked ✗ above, then re-run `rlt doctor`.");
    }
}

/// The host alone: which agent CLIs are on PATH (none at all fails), and which isolation tiers this host offers.
/// The agent to report the skills for: the shell's own, else the first one installed, else claude.
fn host(fail: &mut u32) -> String {
    let installed: Vec<&str> = crate::backend::KNOWN.iter().copied().filter(|n| crate::backend::for_name(n).is_ok_and(|b| b.is_installed())).collect();
    for name in crate::backend::KNOWN {
        let state = if installed.contains(name) { "✔" } else { "·" };
        eprintln!("  {state} agent `{name}`{}", if installed.contains(name) { "" } else { ": not on PATH" });
    }
    check(!installed.is_empty(), "an agent CLI is on PATH", "install claude, codex or copilot", fail);
    let tier = |ok: bool, what: &str| eprintln!("  {} {what}", if ok { "✔" } else { "·" });
    tier(crate::isolation::available(), "`isolation: sandbox` available (bubblewrap / sandbox-exec)");
    tier(crate::isolation::container_available(), "`isolation: container` available (docker / podman answering)");
    crate::skills::host_agent().or(installed.first().copied()).unwrap_or("claude").to_string()
}

/// What a workflow file asks of the host: it parses, its agents are on PATH, its evaluators resolve, the agents can do what
/// it asks, its isolation tiers are available, its state file exists. The worker's agent, for the skills.
fn loop_file(dir: &Path, config: &Path, fail: &mut u32) -> String {
    let base = crate::paths::inputs_base(config);
    // 1) the workflow file present + parses.
    let cfg = match (config.exists(), RelentlessConfig::load(config, dir)) {
        (true, Ok(c)) => {
            check(true, &format!("{} parses", config.display()), "", fail);
            Some(c)
        }
        (true, Err(e)) => {
            check(false, &format!("{} parses", config.display()), &format!("{e}"), fail);
            None
        }
        (false, _) => {
            check(false, &format!("{} exists", config.display()), "`rlt init` scaffolds `rlt/loop.yaml`", fail);
            None
        }
    };

    // 2) EVERY agent the roles name is on PATH (§7.3) — the worker, the ruler, each atom's role.
    let agent_names: Vec<String> = match &cfg {
        Some(c) => c.agent_names(),
        None => vec![RelentlessConfig::agent_name(config)],
    };
    for name in &agent_names {
        match crate::backend::for_name(name) {
            Ok(b) => check(
                b.is_installed(),
                &format!("agent `{}`: the `{}` CLI is on PATH", b.name(), b.bin()),
                "install it and make sure `--version` works",
                fail,
            ),
            Err(e) => check(false, &format!("agent `{name}` is known"), &format!("{e}"), fail),
        }
    }

    // 2b) a Codex evaluator reads no config file: a provider only the user's Codex config names is missed (a warning)
    if agent_names.iter().any(|n| n == "codex") {
        if let Some(missed) = crate::backend::overrides::codex_provider_missed() {
            eprintln!("  ⚠ {missed}");
        }
    }
    let Some(c) = &cfg else { return RelentlessConfig::agent_name(config) };

    // 3) build the run-set engine + parse the sequence exactly as `rlt run` does — this resolves
    //    every evaluator name to a file, validates the sequence, and checks the done/abort expressions.
    match crate::loop_engine::assemble(c, &base, dir) {
        Ok(asm) => {
            check(true, &format!("workflow + evaluators resolve ({} evaluator(s))", asm.engine.evaluators.len()), "", fail);
            // 3b) the chosen agent(s) can do what the config asks.
            match crate::capability::check(c, &asm.engine.evaluators, dir) {
                Ok(()) => check(true, "the agent(s) can do everything this config asks", "", fail),
                Err(e) => check(false, "the agent(s) support what this config asks", &format!("{e}"), fail),
            }
        }
        Err(e) => check(false, "workflow + evaluators resolve", &format!("{e}"), fail),
    }
    tiers(c, fail);

    // 4) the forward state file exists (named by `defaults.state`, resolved against the project's rlt/).
    let sp = crate::paths::config_base(dir).join(&c.defaults.state);
    check(
        sp.exists(),
        &format!("state file `{}` exists", c.defaults.state),
        "create it (or run `rlt init`); the agent maintains it as forward state",
        fail,
    );
    c.defaults.agent.clone()
}

/// Blast-radius isolation: a tier an atom asks for must be available here — `sandbox` an OS wrapper
/// (bwrap / sandbox-exec) for EVERY agent, since §2.4 rlt wraps them all rather than trusting an
/// agent's own sandbox; `container` an engine whose daemon ANSWERS. Checked only when the config asks.
fn tiers(c: &RelentlessConfig, fail: &mut u32) {
    let wants = |tier: crate::isolation::Isolation| c.atoms.keys().filter_map(|n| c.resolve_atom(n).ok()).any(|s| s.isolation == tier);
    if wants(crate::isolation::Isolation::Sandbox) {
        check(
            crate::isolation::available(),
            "OS sandbox wrapper present for `isolation: sandbox` (bubblewrap / sandbox-exec)",
            "install bubblewrap (`apt install bubblewrap`) on Linux, or ensure `sandbox-exec` is on PATH (macOS)",
            fail,
        );
    }
    if wants(crate::isolation::Isolation::Container) {
        check(
            crate::isolation::container_available(),
            "container engine running for `isolation: container` (docker / podman)",
            "start the engine (`colima start`, Docker Desktop, `podman machine start`) or install one",
            fail,
        );
    }
}

fn check(ok: bool, label: &str, hint: &str, fail: &mut u32) {
    if ok {
        eprintln!("  ✔ {label}");
    } else {
        *fail += 1;
        if hint.is_empty() {
            eprintln!("  ✗ {label}");
        } else {
            eprintln!("  ✗ {label}\n      → {hint}");
        }
    }
}

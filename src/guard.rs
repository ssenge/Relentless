//! The stop guard: a verifier that also runs inside the worker's own session, when the agent tries to stop.
//!
//! The gate is the contract: after a session, Relentless runs the step's verifiers itself and keeps the work only when they are
//! met. A stop guard adds a nudge before that: when the agent says it is done, Claude Code's Stop hook runs the guard verifiers,
//! and one that is not met blocks the stop once, with its reason, so the agent goes on in the SAME session (its context intact)
//! instead of ending a session the gate would roll back. A guard never replaces the gate: the verifier is still run there, and
//! after `max_blocks` blocks the agent may stop.
//!
//! Two halves. The launch side ([`launch`]) writes the spec of the guard verifiers and a Claude Code settings file whose Stop
//! hook is `rlt guard --spec <file>`, and hands the settings to the session. The hook side ([`hook`]) is that command: it reads
//! the spec, runs each verifier that may still block, and prints the block decision, if there is one.
//!
//! A guard runs a script or a command verifier: a metric, a score, a rubric or a native verifier needs the run's own machinery,
//! which the hook, a process of its own inside the session, does not have.

use crate::core::model::{CommandVerifier, Guard, Verdict, Verifier, VerifierKind};
use crate::problem::Problem;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// How a guard verifier runs inside the hook.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Run {
    /// a script whose last output line is the verdict
    Script { path: PathBuf },
    /// a command met by its exit code
    Command { command: String, path: Vec<String> },
}

/// One guard verifier as the hook needs it: how to run it, how long it may take and how often it may block a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Guarded {
    pub name: String,
    pub run: Run,
    pub timeout: u64,
    pub max_blocks: u32,
}

/// What the hook reads: the guard verifiers, and the file that counts a session's blocks.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Spec {
    pub guards: Vec<Guarded>,
    pub state: PathBuf,
}

/// The guard verifiers among `verifiers`, as the hook runs them (`timeout` is the run's, for those without their own); the
/// problem with the first one that is no script or command.
pub fn plan(verifiers: &[Verifier], dir: &Path, timeout: u64) -> Result<Vec<Guarded>, String> {
    let mut out = vec![];
    for v in verifiers.iter().filter(|v| v.guard.is_some()) {
        let run = match &v.kind {
            VerifierKind::Script { path } => Run::Script { path: if path.is_relative() { dir.join(path) } else { path.clone() } },
            VerifierKind::Command(c) => Run::Command { command: c.command.clone(), path: c.path.clone() },
            other => return Err(format!("`{}` is a {} verifier: a stop guard runs a script or a command", v.name, other.tag())),
        };
        let max_blocks = v.guard.map_or(Guard::DEFAULT_BLOCKS, |g| g.max_blocks);
        out.push(Guarded { name: v.name.clone(), run, timeout: v.timeout.unwrap_or(timeout), max_blocks });
    }
    Ok(out)
}

/// Why `verifier` could not be a stop guard, if it could not: what [`plan`] refuses, for `rlt check`.
pub fn refusal(verifier: &Verifier) -> Option<String> {
    plan(std::slice::from_ref(verifier), Path::new("."), 0).err()
}

/// The `claude` flags that make a session run the guards: its settings, with the Stop hook. Writes the spec and the settings under
/// the session's own folder in `rlt/private/guard/`, which a confined worker can read and not change.
pub fn launch(guards: &[Guarded], dir: &Path, session: u32) -> Result<Vec<String>, String> {
    let folder = crate::paths::private_dir(dir).join("guard").join(format!("s{session}"));
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let state = state_file(dir, session);
    let _ = std::fs::create_dir_all(state.parent().unwrap_or(dir));
    let _ = std::fs::remove_file(&state);
    let spec = Spec { guards: guards.to_vec(), state };
    let spec_file = folder.join("spec.json");
    write_json(&spec_file, &spec)?;
    let seconds = guards.iter().map(|g| g.timeout).max().unwrap_or(0) + 30;
    let command = format!("{} guard --spec {}", quote(&rlt_binary()?), quote(&spec_file.display().to_string()));
    let hook = serde_json::json!({ "type": "command", "command": command, "timeout": seconds });
    let settings = with_operators_hooks(serde_json::json!({ "hooks": { "Stop": [{ "hooks": [hook] }] } }));
    let settings_file = folder.join("settings.json");
    write_json(&settings_file, &settings)?;
    Ok(vec!["--settings".to_string(), settings_file.display().to_string()])
}

/// `settings` with the operator's own `RLT_CLAUDE_SETTINGS` folded in: a second `--settings` would otherwise replace them.
fn with_operators_hooks(settings: serde_json::Value) -> serde_json::Value {
    let Some(theirs) = crate::backend::overrides::claude_settings() else { return settings };
    let text = if theirs.trim_start().starts_with('{') { theirs } else { std::fs::read_to_string(&theirs).unwrap_or_default() };
    let Ok(mut merged) = serde_json::from_str::<serde_json::Value>(&text) else { return settings };
    let stop = settings["hooks"]["Stop"].clone();
    let existing = merged["hooks"]["Stop"].as_array().cloned().unwrap_or_default();
    merged["hooks"]["Stop"] = serde_json::Value::Array(existing.into_iter().chain(stop.as_array().cloned().unwrap_or_default()).collect());
    merged
}

/// The `rlt` the hook command runs: this very binary when it is `rlt`, else one next to it or on `PATH` (a Rust driver is
/// its own binary and has no `guard` command).
fn rlt_binary() -> Result<String, String> {
    let name = if cfg!(windows) { "rlt.exe" } else { "rlt" };
    let this = std::env::current_exe().ok();
    if let Some(exe) = this.as_ref().filter(|e| e.file_name().is_some_and(|n| n == name)) {
        return Ok(exe.display().to_string());
    }
    let beside = this.and_then(|e| e.parent().map(|p| p.join(name))).filter(|p| p.is_file());
    let on_path = || std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).map(|d| d.join(name)).find(|p| p.is_file());
    beside.or_else(on_path).map(|p| p.display().to_string()).ok_or_else(|| "a stop guard runs `rlt guard`, and no `rlt` is on PATH".to_string())
}

/// `text` as one shell word.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The blocks each guard has made this session, by name.
type Blocks = BTreeMap<String, u32>;

/// The block decision for one stop: the reason, when a guard that may still block is not met. Counts that block, so a verifier
/// that never passes lets the agent stop after `max_blocks` and leaves the rest to the gate. A verifier that could not run
/// blocks nothing: a broken check must not trap the agent.
pub fn decide(guards: &[Guarded], blocks: &mut Blocks, mut verdict: impl FnMut(&Guarded) -> Verdict) -> Option<String> {
    let mut reasons = vec![];
    for g in guards {
        if blocks.get(&g.name).copied().unwrap_or(0) >= g.max_blocks {
            continue;
        }
        let v = verdict(g);
        if let Some(error) = &v.error {
            eprintln!("rlt guard: `{}` could not run: {error}", g.name);
        } else if !v.met {
            *blocks.entry(g.name.clone()).or_insert(0) += 1;
            reasons.push(format!("- {}: {}", g.name, crate::util::truncate(v.rationale.trim(), 600)));
        }
    }
    (!reasons.is_empty()).then(|| format!("You are not done: the verifiers of this task say so.\n{}\nFix what they name, then finish again.", reasons.join("\n")))
}

/// Runs one guard verifier in the current folder, as the gate would.
fn run_guarded(g: &Guarded) -> Verdict {
    let kind = match &g.run {
        Run::Script { path } => VerifierKind::Script { path: path.clone() },
        Run::Command { command, path } => VerifierKind::Command(Box::new(CommandVerifier::new(command.as_str()).path(path.iter().cloned()))),
    };
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let Ok(ruler) = crate::backend::for_name("claude") else { return Verdict::failed("no ruler") };
    let none = crate::isolation::Isolation::None;
    crate::core::verifier::run(&kind, &g.name, &cwd, ruler, "", "", g.timeout, None, "guard", none, &crate::core::verifier::NoVerifiers, None).0
}

/// The hook: what `rlt guard --spec <file>` prints for one stop. Empty lets the agent stop; the block decision, as Claude Code
/// reads it, sends it back to work with the reason.
pub fn hook(spec_file: &Path) -> String {
    let Some(spec) = std::fs::read_to_string(spec_file).ok().and_then(|t| serde_json::from_str::<Spec>(&t).ok()) else {
        eprintln!("rlt guard: no readable spec at {}", spec_file.display());
        return String::new();
    };
    let places = [spec.state.clone(), std::env::temp_dir().join(format!("rlt-guard-{:x}.json", fnv(&spec_file.display().to_string())))];
    let mut blocks: Blocks = places.iter().find_map(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let reason = decide(&spec.guards, &mut blocks, run_guarded);
    // a confined session cannot write the spec's folder: its blocks are counted in its own temp folder instead
    let saved = serde_json::to_string(&blocks).ok().is_some_and(|t| places.iter().any(|p| std::fs::write(p, &t).is_ok()));
    if !saved {
        eprintln!("rlt guard: could not count the blocks of this session");
    }
    reason.map(|r| serde_json::json!({ "decision": "block", "reason": r }).to_string()).unwrap_or_default()
}

/// A short, stable hash of `text` (FNV-1a), to name a file by.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
}

/// The file that counts session `session`'s blocks: in the worker-writable `rlt/state/`, because the hook, a part of the session,
/// must write it even under `sandbox` (the spec and the settings are in `rlt/private/`, which it can only read).
fn state_file(dir: &Path, session: u32) -> PathBuf {
    crate::paths::rlt_dir(dir).join("guard").join(format!("s{session}.json"))
}

/// What the guard did in session `session`, for the run log: how often each verifier blocked its stop. `None` when it never did.
pub fn summary(dir: &Path, session: u32) -> Option<String> {
    let blocks: Blocks = serde_json::from_str(&std::fs::read_to_string(state_file(dir, session)).ok()?).ok()?;
    let said: Vec<String> = blocks.iter().filter(|(_, n)| **n > 0).map(|(name, n)| format!("`{name}` ×{n}")).collect();
    (!said.is_empty()).then(|| format!("the stop guard sent the worker back to work: {}", said.join(", ")))
}

/// What `rlt check` says about the verifiers marked `observe` or `guard` in `rlt.yaml`: the problems (nothing would work as written)
/// and the warnings (it works, but not as the mark suggests).
pub fn findings(cfg: &crate::core::config::RelentlessConfig, run_set: &[Verifier]) -> (Vec<Problem>, Vec<Problem>) {
    let (mut problems, mut warnings) = (vec![], vec![]);
    for (name, block) in &cfg.verifiers {
        let at = format!("verifiers.{name}");
        let guard = block.guard.as_ref().is_some_and(|g| g.guard().is_some());
        if block.observe && guard {
            problems.push(Problem::new(&at, "`observe` and `guard` together: an observe-only verifier never blocks, a guard does. Pick one"));
        }
        if block.observe && (cfg.sequence.invariants.contains(name) || cfg.sequence.ratchet.contains_key(name)) {
            problems.push(Problem::new(&at, "an observe-only verifier never decides, so it cannot be an invariant or hold a ratchet"));
        }
        if guard && !run_set.iter().any(|v| &v.name == name) {
            warnings.push(Problem::new(format!("{at}.guard"), format!(
                "`{name}` is only a stop guard: no condition names it, so the gate never runs it and nothing holds the work to it. \
                 Name it in `done_if` (or `invariants`) to make it part of the contract")));
        }
    }
    for v in run_set.iter().filter(|v| v.guard.is_some()) {
        problems.extend(refusal(v).map(|why| Problem::new(format!("verifiers.{}.guard", v.name), why)));
    }
    if run_set.iter().any(|v| v.guard.is_some()) {
        warnings.extend(steps_without_a_hook(cfg));
    }
    (problems, warnings)
}

/// The steps whose agent cannot run a stop guard, or that run in a container: the guards do nothing there.
fn steps_without_a_hook(cfg: &crate::core::config::RelentlessConfig) -> Vec<Problem> {
    let mut out = vec![];
    for name in cfg.steps.keys() {
        let Ok(step) = cfg.resolve_step(name) else { continue };
        let hook = crate::backend::for_name(&step.agent).map(|b| b.capabilities().supports_stop_guard).unwrap_or(true);
        let why = if step.skip_verifiers {
            continue;
        } else if !hook {
            format!("agent `{}` has no stop hook", step.agent)
        } else if step.isolation == crate::isolation::Isolation::Container {
            "a step in a container cannot run `rlt guard`".to_string()
        } else {
            continue;
        };
        out.push(Problem::new(format!("steps.{name}"), format!("the stop guards do nothing here: {why}; the gate still runs every verifier")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guarded(name: &str, max_blocks: u32) -> Guarded {
        Guarded { name: name.into(), run: Run::Command { command: "true".into(), path: vec![] }, timeout: 5, max_blocks }
    }

    fn says(met: bool, why: &str) -> Verdict {
        Verdict::binary(met).with_rationale(why)
    }

    /// A verifier that is not met blocks the stop with its reason; a met one lets the agent stop.
    #[test]
    fn an_unmet_guard_blocks_and_a_met_one_does_not() {
        let mut blocks = Blocks::new();
        let reason = decide(&[guarded("tests", 3)], &mut blocks, |_| says(false, "add.py printed 2")).unwrap();
        assert!(reason.contains("- tests: add.py printed 2"), "{reason}");
        assert_eq!(blocks["tests"], 1);
        assert_eq!(decide(&[guarded("tests", 3)], &mut Blocks::new(), |_| says(true, "ok")), None);
    }

    /// A guard that never passes blocks `max_blocks` times and then lets the agent stop: the gate decides from there. It is not
    /// even asked once its blocks are spent.
    #[test]
    fn a_guard_stops_blocking_after_its_blocks_are_spent() {
        let (mut blocks, mut asked) = (Blocks::new(), 0);
        let mut stop = || decide(&[guarded("tests", 2)], &mut blocks, |_| { asked += 1; says(false, "no") });
        assert!(stop().is_some() && stop().is_some());
        assert!(stop().is_none());
        assert_eq!(asked, 2);
        assert_eq!(decide(&[guarded("off", 0)], &mut Blocks::new(), |_| says(false, "no")), None, "zero blocks is no guard");
    }

    /// Each guard counts on its own, and one reason lists every guard that is not met.
    #[test]
    fn the_reason_names_every_unmet_guard() {
        let mut blocks = Blocks::from([("a".to_string(), 2)]);
        let reason = decide(&[guarded("a", 2), guarded("b", 2), guarded("c", 2)], &mut blocks, |g| says(g.name == "c", &format!("{} says no", g.name))).unwrap();
        assert!(reason.contains("- b: b says no") && !reason.contains("- a:") && !reason.contains("- c:"), "{reason}");
    }

    /// A verifier that could not run blocks nothing, and is not counted.
    #[test]
    fn a_broken_guard_does_not_trap_the_agent() {
        let mut blocks = Blocks::new();
        assert_eq!(decide(&[guarded("tests", 3)], &mut blocks, |_| Verdict::failed("no such file")), None);
        assert!(blocks.is_empty());
    }

    /// Only a script or a command can be a guard, and the others say why.
    #[test]
    fn a_guard_is_a_script_or_a_command() {
        let script = Verifier::script("tests", "rlt/verifiers/tests.sh").max_blocks(2).timeout(9);
        let command = Verifier::command("lint", CommandVerifier::new("ruff check").path(["bin"])).guard();
        let plain = Verifier::script("other", "o.sh");
        let planned = plan(&[script, command, plain], Path::new("/p"), 300).unwrap();
        assert_eq!(planned.len(), 2, "a verifier that is no guard is left out");
        assert_eq!(planned[0], Guarded { name: "tests".into(), run: Run::Script { path: "/p/rlt/verifiers/tests.sh".into() }, timeout: 9, max_blocks: 2 });
        assert_eq!(planned[1], Guarded { name: "lint".into(), run: Run::Command { command: "ruff check".into(), path: vec!["bin".into()] }, timeout: 300, max_blocks: 3 });
        let native = Verifier::native("n", |_| Verdict::binary(true)).guard();
        assert!(refusal(&native).unwrap().contains("native verifier: a stop guard runs a script or a command"));
        assert_eq!(refusal(&Verifier::script("s", "s.sh").guard()), None);
    }

    /// The hook runs the real verifier, counts the block in the spec's state file and prints Claude Code's decision.
    #[test]
    fn the_hook_blocks_with_the_verifiers_reason_and_counts() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("tests.sh");
        std::fs::write(&script, "#!/bin/sh\necho '{\"met\": false, \"rationale\": \"still wrong\"}'\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let spec = Spec { guards: vec![Guarded { name: "tests".into(), run: Run::Script { path: script }, timeout: 30, max_blocks: 1 }], state: dir.path().join("state.json") };
        let spec_file = dir.path().join("spec.json");
        write_json(&spec_file, &spec).unwrap();
        let first: serde_json::Value = serde_json::from_str(&hook(&spec_file)).unwrap();
        assert_eq!(first["decision"], "block");
        assert!(first["reason"].as_str().unwrap().contains("still wrong"));
        assert_eq!(hook(&spec_file), "", "its one block is spent");
        assert!(std::fs::read_to_string(dir.path().join("state.json")).unwrap().contains("\"tests\":1"));
        assert_eq!(hook(&dir.path().join("missing.json")), "", "no spec, no block");
    }
}

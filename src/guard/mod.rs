//! The stop guard: a verifier that also runs inside the worker's own session, when the agent tries to stop.
//!
//! The gate is the contract: after a session, Relentless runs the step's verifiers itself and keeps the work only when they are
//! met. A stop guard adds a nudge before that: when the agent says it is done, Claude Code's Stop hook runs the guard verifiers,
//! and one that is not met blocks the stop once, with its reason, so the agent goes on in the SAME session (its context intact)
//! instead of ending a session the gate would roll back. A guard never replaces the gate: the verifier is still run there, and
//! after `max_blocks` blocks the agent may stop.
//!
//! Two halves. The launch side (this file) writes the spec of the guard verifiers and a Claude Code settings file whose Stop hook
//! is `rlt guard --spec <file>`, and hands the settings to the session. The hook side ([`hook`]) is that command: it reads the
//! spec, runs each verifier that may still block, and prints the block decision, if there is one. What `rlt check` says about
//! guards is in [`check`].
//!
//! The hook is a process of its own inside the session, so what it runs must travel in the spec: a script, a command, a rubric
//! (with the ruler to ask), a metric or a score. A native verifier is a closure of the driver's binary and cannot.

pub mod check;
pub mod hook;

use crate::core::model::{Guard, Verifier, VerifierKind};
use crate::metrics::spec::{Definition, MetricVerifier, ScoreVerifier};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub use check::findings;
pub use hook::{hook, spent, summary};

/// How a guard verifier runs inside the hook.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Run {
    /// a script whose last output line is the verdict
    Script { path: PathBuf },
    /// a command met by its exit code
    Command { command: String, path: Vec<String> },
    /// a rubric an agent grades (the guard's `ruler`)
    Rubric { path: PathBuf, inputs: Vec<String> },
    /// one number of the swe-metrics report, held to a threshold
    Metric(MetricVerifier),
    /// swe-metrics' quality score
    Score(ScoreVerifier),
}

/// The agent that grades a rubric guard.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Ruler {
    pub agent: String,
    pub model: String,
    pub effort: String,
}

/// One guard verifier as the hook needs it: how to run it, how long it may take and how often it may block a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Guarded {
    pub name: String,
    pub run: Run,
    pub timeout: u64,
    pub max_blocks: u32,
    /// who grades a rubric guard; none for any other kind
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ruler: Option<Ruler>,
}

/// What the hook reads: the guard verifiers, the file that counts a session's blocks, and the branch a `changed` scope measures from.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Spec {
    pub guards: Vec<Guarded>,
    pub state: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

/// What a plan takes from the run: the time every verifier gets unless it says otherwise, and the ruler of a rubric that names none.
#[derive(Debug, Clone, Default)]
pub struct Defaults {
    pub timeout: u64,
    pub ruler: Ruler,
}

/// Where the session runs: the branch it began at, and whether it is in a container (where the hook is the image's own `rlt`).
#[derive(Debug, Clone, Default)]
pub struct Site {
    pub base: Option<String>,
    pub container: bool,
}

/// The guard verifiers among `verifiers`, as the hook runs them; the problem with the first one that cannot travel.
pub fn plan(verifiers: &[Verifier], dir: &Path, defaults: &Defaults) -> Result<Vec<Guarded>, String> {
    let absolute = |p: &Path| if p.is_relative() { dir.join(p) } else { p.to_path_buf() };
    let mut out = vec![];
    for v in verifiers.iter().filter(|v| v.guard.is_some()) {
        let mut ruler = None;
        let run = match &v.kind {
            VerifierKind::Script { path } => Run::Script { path: absolute(path) },
            VerifierKind::Command(c) => Run::Command { command: c.command.clone(), path: c.path.clone() },
            VerifierKind::Llm { path, .. } => {
                ruler = Some(ruler_of(v, &defaults.ruler)?);
                match crate::core::verifiers::kind_for(&absolute(path)) {
                    VerifierKind::Llm { path, inputs } => Run::Rubric { path, inputs },
                    _ => return Err(format!("`{}`: a rubric is a `.md` file", v.name)),
                }
            }
            VerifierKind::Metric(m) => Run::Metric((**m).clone()),
            VerifierKind::Score(s) => Run::Score(ScoreVerifier { definition: placed(&s.definition, dir), ..(**s).clone() }),
            VerifierKind::Native { .. } => return Err(format!("`{}` is a native verifier: a closure of the driver's own binary cannot run in the hook", v.name)),
        };
        let max_blocks = v.guard.map_or(Guard::DEFAULT_BLOCKS, |g| g.max_blocks);
        out.push(Guarded { name: v.name.clone(), run, timeout: v.timeout.unwrap_or(defaults.timeout), max_blocks, ruler });
    }
    Ok(out)
}

/// A scoring definition file relative to the project, made absolute.
fn placed(definition: &Definition, dir: &Path) -> Definition {
    match definition {
        Definition::File(p) if p.is_relative() => Definition::File(dir.join(p)),
        other => other.clone(),
    }
}

/// The ruler of rubric guard `v`: its own agent, model and effort, else the run's.
fn ruler_of(v: &Verifier, run: &Ruler) -> Result<Ruler, String> {
    let Some(own) = &v.ruler else { return Ok(run.clone()) };
    let effort = own.effort.clone().unwrap_or_default();
    let Some(name) = &own.agent else {
        return Ok(Ruler { model: own.model.clone().unwrap_or_else(|| run.model.clone()), effort, ..run.clone() });
    };
    let backend = crate::backend::for_name(name).map_err(|e| format!("`{}`: {e}", v.name))?;
    let model = own.model.clone().unwrap_or_else(|| backend.default_summary_model().to_string());
    Ok(Ruler { agent: name.clone(), model, effort })
}

/// Why `verifier` could not be a stop guard, if it could not: what [`plan`] refuses, for `rlt check`.
pub fn refusal(verifier: &Verifier) -> Option<String> {
    plan(std::slice::from_ref(verifier), Path::new("."), &Defaults::default()).err()
}

/// The `claude` flags that make a session run the guards: its settings, with the Stop hook. Writes the spec and the settings under
/// the session's own folder in `rlt/private/guard/`, which a confined worker can read and not change.
pub fn launch(guards: &[Guarded], dir: &Path, session: u32, site: &Site) -> Result<Vec<String>, String> {
    let folder = crate::paths::private_dir(dir).join("guard").join(format!("s{session}"));
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let state = hook::state_file(dir, session);
    let _ = std::fs::create_dir_all(state.parent().unwrap_or(dir));
    for gone in [state.clone(), hook::spend_file(&state)] {
        let _ = std::fs::remove_file(gone);
    }
    let spec_file = folder.join("spec.json");
    write_json(&spec_file, &Spec { guards: guards.to_vec(), state, base: site.base.clone() })?;
    let seconds = guards.iter().map(|g| g.timeout).max().unwrap_or(0) + 30;
    let rlt = if site.container { "rlt".to_string() } else { quote(&rlt_binary()?) };
    let command = format!("{rlt} guard --spec {}", quote(&spec_file.display().to_string()));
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

pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::CommandVerifier;

    /// Every kind but a native one can guard, and the plan carries what the hook needs to run it.
    #[test]
    fn a_guard_travels_in_the_spec_unless_it_is_native() {
        let script = Verifier::script("tests", "rlt/verifiers/tests.sh").max_blocks(2).timeout(9);
        let command = Verifier::command("lint", CommandVerifier::new("ruff check").path(["bin"])).guard();
        let plain = Verifier::script("other", "o.sh");
        let defaults = Defaults { timeout: 300, ruler: Ruler { agent: "claude".into(), model: "m".into(), effort: String::new() } };
        let planned = plan(&[script, command, plain], Path::new("/p"), &defaults).unwrap();
        assert_eq!(planned.len(), 2, "a verifier that is no guard is left out");
        assert_eq!(planned[0], Guarded { name: "tests".into(), run: Run::Script { path: "/p/rlt/verifiers/tests.sh".into() }, timeout: 9, max_blocks: 2, ruler: None });
        assert_eq!(planned[1].run, Run::Command { command: "ruff check".into(), path: vec!["bin".into()] });
        assert_eq!((planned[1].timeout, planned[1].max_blocks), (300, 3));
        let native = Verifier::native("n", |_| crate::core::model::Verdict::binary(true)).guard();
        assert!(refusal(&native).unwrap().contains("native verifier"));
        assert_eq!(refusal(&Verifier::script("s", "s.sh").guard()), None);
    }

    /// A rubric guard carries the ruler that grades it (its own agent and model, else the run's); a metric and a score carry their
    /// whole declaration, and a score's definition file is made absolute.
    #[test]
    fn rubric_metric_and_score_guards_carry_their_declarations() {
        let defaults = Defaults { timeout: 60, ruler: Ruler { agent: "claude".into(), model: "run-model".into(), effort: String::new() } };
        let rubric = Verifier::rubric("spec", "rlt/verifiers/spec.md").guard();
        let own = Verifier::rubric("own", "rlt/verifiers/own.md").model("mine").guard();
        let metric = Verifier::metric("cc", MetricVerifier::new("complexity.cyclomatic").max(10.0)).guard();
        let score = Verifier::score("q", ScoreVerifier::new("defs/q.py", "1").min(80.0)).guard();
        let planned = plan(&[rubric, own, metric, score], Path::new("/p"), &defaults).unwrap();
        assert!(matches!(&planned[0].run, Run::Rubric { path, .. } if path == Path::new("/p/rlt/verifiers/spec.md")));
        assert_eq!(planned[0].ruler.as_ref().unwrap().model, "run-model");
        assert_eq!(planned[1].ruler.as_ref().unwrap().model, "mine");
        assert!(matches!(&planned[2].run, Run::Metric(m) if m.max == Some(10.0)));
        assert!(matches!(&planned[3].run, Run::Score(s) if s.definition == Definition::File("/p/defs/q.py".into())));
        let spec = Spec { guards: planned, state: "s.json".into(), base: Some("main".into()) };
        let again: Spec = serde_json::from_str(&serde_json::to_string(&spec).unwrap()).unwrap();
        assert_eq!(again, spec, "the spec survives the trip to the hook");
    }

    /// A container step's hook is the image's own `rlt`; any other step's is the binary that is running.
    #[test]
    fn a_container_hook_is_the_images_rlt() {
        let dir = tempfile::tempdir().unwrap();
        let guards = [Guarded { name: "t".into(), run: Run::Command { command: "true".into(), path: vec![] }, timeout: 5, max_blocks: 1, ruler: None }];
        let command = |container: bool| {
            let args = launch(&guards, dir.path(), 1, &Site { base: None, container }).unwrap();
            let settings: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
            settings["hooks"]["Stop"][0]["hooks"][0]["command"].as_str().unwrap().to_string()
        };
        assert!(command(true).starts_with("rlt guard --spec '"), "{}", command(true));
        // outside a container it is this binary (the test binary is no `rlt`: the one on PATH, if there is one)
        let args = launch(&guards, dir.path(), 2, &Site::default());
        assert!(args.is_err_and(|e| e.contains("no `rlt` is on PATH")) || command(false).contains(" guard --spec '"));
    }
}

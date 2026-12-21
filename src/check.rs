//! `rlt check <workflow file>` — validate a workflow file and the evaluators it names exactly as `rlt run` does at
//! startup (its run settings, the run's evaluators, the agents; its atoms, [`crate::exec::check`]; its term,
//! [`term`]), and report EVERY problem at once, each at its dotted path in the file. Runs no evaluator and no agent
//! (the only subprocess is each agent CLI's `--version`, the same probe startup makes).
//!
//! Startup refuses at the first error of each stage; that is right for a run and wrong for a
//! config somebody (or something) GENERATED, which wants the whole list in one pass. So every
//! stage here collects: the parse (all unknown keys via the schema, then the rest), the assembly
//! (atoms, evaluators, expressions), the capability check, and the agent preflight. A stage still
//! runs when an earlier one found problems, as long as there is a config to run it on.

pub mod term;

use crate::assembly::{self, Assembly};
use crate::core::config::RelentlessConfig;
use crate::core::model::Evaluator;
use crate::problem::{self, Problem};
use crate::workflow::term::{dotted, WorkflowFile};
use serde::Serialize;
use serde_yaml::Value as Yaml;
use std::path::Path;

/// Bumped on any breaking change to the JSON of `rlt check --json` / `rlt doctor --json`.
pub const SCHEMA_VERSION: u32 = 1;

/// The machine-readable result of `rlt check --json`.
#[derive(Debug, Serialize)]
pub struct CheckReport {
    pub schema_version: u32,
    /// no problems (warnings do not count).
    pub ok: bool,
    /// the config file that was checked.
    pub config: String,
    pub problems: Vec<Problem>,
    /// non-fatal: a guard that is inert on an agent that still caps itself.
    pub warnings: Vec<Problem>,
}

/// Everything startup validation learned — the config and assembly when they could be built,
/// and the findings either way. `rlt doctor` builds on this rather than repeating it.
#[derive(Default)]
pub struct Validation {
    pub cfg: Option<RelentlessConfig>,
    pub assembly: Option<Assembly>,
    pub problems: Vec<Problem>,
    pub warnings: Vec<Problem>,
    /// the container images the run uses, as the startup probe found them.
    pub images: Vec<crate::isolation::probe::ImageFacts>,
}

impl Validation {
    /// The JSON-ready report for `config`.
    pub fn report(&self, config: &Path) -> CheckReport {
        CheckReport {
            schema_version: SCHEMA_VERSION,
            ok: self.problems.is_empty(),
            config: config.display().to_string(),
            problems: self.problems.clone(),
            warnings: self.warnings.clone(),
        }
    }
}

/// Run every startup check of the run settings of the workflow file `config` for the project at `project` (its inputs resolved
/// against `config_base`, the file's folder), collecting all problems.
pub fn validate(config_base: &Path, config: &Path, project: &Path) -> Validation {
    let mut v = Validation::default();
    let Some(mut cfg) = parse(config, &mut v.problems) else { return v };
    // a roles file is the project's: one the folder checked here has not is the run's to find
    let (missing, found): (Vec<Problem>, Vec<Problem>) = cfg.finish_load(project).into_iter()
        .partition(|p| p.path == "roles" && p.message.contains("No such file"));
    v.problems.extend(found);
    v.warnings.extend(missing);

    let evaluators: Vec<Evaluator> = match assembly::build(&cfg, config_base, project) {
        Ok(asm) => {
            let j = asm.engine.evaluators.clone();
            v.assembly = Some(asm);
            j
        }
        Err(r) => {
            v.problems.extend(r.problems);
            r.evaluators
        }
    };

    let a = crate::capability::assess(&cfg, &evaluators, project);
    v.problems.extend(a.unknown_agents);
    // the swe-metrics probe (assembly) and the image probe (here) both report an image without it.
    for p in a.problems {
        problem::push_unique(&mut v.problems, p);
    }
    v.warnings = a.warnings;
    v.images = a.images;

    // `rlt run`'s last startup check: every agent that runs on the HOST is on PATH (a container
    // atom's agent is checked in its image, by the probe above).
    for (path, name) in crate::capability::host_agents(&cfg, &evaluators) {
        if let Ok(b) = crate::backend::for_name(&name) {
            if let Err(e) = b.preflight() {
                problem::push_unique(&mut v.problems, Problem::new(path, format!("{e:#}")));
            }
        }
    }
    v.cfg = Some(cfg);
    v
}

/// Each distinct agent name with the FIRST key that names it (`roles.worker.agent`, `roles.ruler.agent`,
/// `roles.<an atom's role>.agent`), so a missing CLI is reported once, where it is chosen.
pub fn agent_sites(cfg: &RelentlessConfig) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![
        ("roles.worker.agent".into(), cfg.defaults.agent.clone()),
        ("roles.ruler.agent".into(), cfg.evaluator.agent.clone()),
    ];
    for body in cfg.atoms.values() {
        if let (Some(a), Some(role)) = (&body.agent, &body.role) {
            out.push((format!("roles.{role}.agent"), a.clone()));
        }
    }
    let mut seen: Vec<String> = Vec::new();
    out.retain(|(_, n)| {
        let new = !seen.contains(n);
        seen.push(n.clone());
        new
    });
    out
}

/// Read + parse the config, listing EVERY parse problem. Returns the config when one can be had —
/// including when the only problems were unknown keys, which are then set aside so the later
/// stages still run.
fn parse(config: &Path, problems: &mut Vec<Problem>) -> Option<RelentlessConfig> {
    let text = match std::fs::read_to_string(config) {
        Ok(t) => t,
        Err(e) => {
            let why = if config.exists() { format!("reading {}: {e}", config.display()) } else {
                format!("no {} here — `rlt init` scaffolds `rlt/loop.yaml`", config.display())
            };
            problems.push(Problem::new("", why));
            return None;
        }
    };
    let doc: Option<Yaml> = serde_yaml::from_str(&text).ok();
    if let Err(e) = RelentlessConfig::reject_removed_keys(config) {
        // a migration error, and the one startup gives FIRST: what follows it would be noise.
        problems.push(Problem::new(doc.as_ref().map(removed_key_path).unwrap_or_default(), format!("{e:#}")));
        return None;
    }
    let mut file = parse_file(&text, doc, problems)?;
    problems.extend(crate::workflow::term::resolve_imports(&mut file, &crate::paths::inputs_base(config)));
    Some(crate::exec::config::of(&file, ""))
}

/// The workflow file, listing EVERY parse problem; when the only problems were unknown keys or refused values, they
/// are set aside (their keys fall back to their defaults) so the later stages still run.
fn parse_file(text: &str, doc: Option<Yaml>, problems: &mut Vec<Problem>) -> Option<WorkflowFile> {
    let first = match serde_path_to_error::deserialize::<_, WorkflowFile>(serde_yaml::Deserializer::from_str(text)) {
        Ok(f) => return Some(f),
        Err(e) => e,
    };
    let Some(mut doc) = doc else {
        problems.push(Problem::new(dotted(first.path()), first.inner().to_string()));
        return None;
    };
    // EVERY unknown key at once (serde stops at the first), each set aside so the parse can go on.
    let unknown = crate::schema::unknown_keys(&doc);
    if unknown.is_empty() {
        // not a key problem: keep serde's own startup message (it carries the line and column).
        let at = dotted(first.path());
        problems.push(Problem::new(at.clone(), first.inner().to_string()));
        if !remove_at(&mut doc, &at) {
            return None;
        }
    }
    for p in &unknown {
        remove_at(&mut doc, &p.path);
    }
    problems.extend(unknown);
    // Each further value serde refuses is reported and set aside too (its key falls back to its
    // default), so one bad value does not hide the problems behind it. Bounded: every round
    // removes a key, and a refusal that names no removable key ends it.
    for _ in 0..MAX_PARSE_ROUNDS {
        match serde_path_to_error::deserialize::<_, WorkflowFile>(doc.clone()) {
            Ok(f) => return Some(f),
            Err(e) => {
                let at = dotted(e.path());
                problems.push(Problem::new(at.clone(), e.inner().to_string()));
                if !remove_at(&mut doc, &at) {
                    return None;
                }
            }
        }
    }
    None
}

/// How many refused values one `rlt check` sets aside before giving up on the parse.
const MAX_PARSE_ROUNDS: usize = 64;

/// Where a removed `wall_hours` sits: the `limits` key, else the condition that uses it.
fn removed_key_path(doc: &Yaml) -> String {
    if !doc["limits"]["wall_hours"].is_null() {
        return "limits.wall_hours".into();
    }
    let uses = |v: &Yaml| v.as_str().is_some_and(|e| e.contains("wall_hours"));
    if uses(&doc["workflow"]["until"]) {
        return "workflow.until".into();
    }
    ["abort_if", "notify_if"].iter().find(|k| uses(&doc[**k])).map(|k| k.to_string()).unwrap_or_default()
}

/// Delete the key at a dotted path (`a.b[1].c`) from a YAML document. Returns whether a key was
/// removed; a path that does not lead to a mapping key (the root, a list item) is left alone.
fn remove_at(doc: &mut Yaml, path: &str) -> bool {
    let (parent, key) = path.rsplit_once('.').unwrap_or(("", path));
    let mut cur = doc;
    for seg in parent.split('.').filter(|s| !s.is_empty()) {
        let (name, idxs) = seg.split_once('[').unwrap_or((seg, ""));
        let Some(next) = cur.get_mut(name) else { return false };
        cur = next;
        for i in idxs.split('[').filter_map(|s| s.trim_end_matches(']').parse::<usize>().ok()) {
            let Some(next) = cur.get_mut(i) else { return false };
            cur = next;
        }
    }
    match cur {
        Yaml::Mapping(m) => m.remove(key).is_some(),
        _ => false,
    }
}

/// `rlt check <workflow file> [--json]`: print the result and return whether the file is valid.
pub fn run(config_base: &Path, config: &Path, project: &Path, json: bool) -> anyhow::Result<bool> {
    let v = validate(config_base, config, project);
    let mut r = v.report(config);
    // the atoms' own problems, of a file that parses (one that doesn't has its problems above)
    if crate::workflow::term::load(config).is_ok() {
        for p in crate::exec::check::check(config) {
            problem::push_unique(&mut r.problems, Problem::new("", p));
        }
    }
    let (errors, warnings) = term::split(term::file(config, project));
    for p in errors {
        problem::push_unique(&mut r.problems, p);
    }
    r.warnings.extend(warnings);
    r.ok = r.problems.is_empty();
    if json {
        println!("{}", serde_json::to_string_pretty(&r)?);
        return Ok(r.ok);
    }
    eprintln!("rlt check — {}", config.display());
    for w in &r.warnings {
        eprintln!("  ⚠ {w}");
    }
    for p in &r.problems {
        eprintln!("  ✗ {p}");
    }
    match (&v.assembly, r.ok) {
        (Some(a), true) => eprintln!("✔ valid — {} evaluator(s) resolve; nothing was run.", a.engine.evaluators.len()),
        _ => eprintln!("✗ {} problem(s) — `rlt run` would refuse to start.", r.problems.len()),
    }
    let said: Vec<String> = r.problems.iter().map(ToString::to_string).collect();
    let warned: Vec<String> = r.warnings.iter().map(ToString::to_string).collect();
    let rationale = if r.ok { "the workflow file is sound".to_string() } else { said.join("; ") };
    println!("{}", serde_json::json!({"met": r.ok, "rationale": rationale, "problems": said, "warnings": warned}));
    Ok(r.ok)
}

#[cfg(test)]
mod tests;

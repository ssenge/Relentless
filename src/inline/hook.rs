//! The hook side of the inline evaluator: what `rlt inline-hook --spec <file>` does when an inline-evaluated Claude Code session tries to stop.

use super::{InlineEvaluator, Run, Spec};
use crate::core::model::{CommandEvaluator, Evaluation, EvaluatorKind};
use crate::usage::{Tokens, Usage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The blocks each inline evaluator has made this session, by name.
type Blocks = BTreeMap<String, u32>;

/// The block decision for one stop: the reason, when an inline evaluator that may still block is not met. Counts that block, so an evaluator
/// that never passes lets the agent stop after `max_blocks` and leaves the rest to the attempt. An evaluator that could not run
/// blocks nothing: a broken check must not trap the agent.
pub fn decide(evaluators: &[InlineEvaluator], blocks: &mut Blocks, mut evaluation: impl FnMut(&InlineEvaluator) -> Evaluation) -> Option<String> {
    let mut reasons = vec![];
    for g in evaluators {
        if blocks.get(&g.name).copied().unwrap_or(0) >= g.max_blocks {
            continue;
        }
        let v = evaluation(g);
        if let Some(error) = &v.error {
            eprintln!("rlt inline-hook: `{}` could not run: {error}", g.name);
        } else if !v.met {
            *blocks.entry(g.name.clone()).or_insert(0) += 1;
            reasons.push(format!("- {}: {}", g.name, crate::util::truncate(v.rationale.trim(), 600)));
        }
    }
    (!reasons.is_empty()).then(|| format!("You are not done: the evaluators of this task say so.\n{}\nFix what they name, then finish again.", reasons.join("\n")))
}

/// The kind an inline evaluator runs as: what it was before it travelled.
fn kind_of(run: &Run) -> EvaluatorKind {
    match run {
        Run::Script { path } => EvaluatorKind::Script { path: path.clone() },
        Run::Command { command, path } => EvaluatorKind::Command(Box::new(CommandEvaluator::new(command.as_str()).path(path.iter().cloned()))),
        Run::Rubric { path, inputs } => EvaluatorKind::Llm { path: path.clone(), inputs: inputs.clone() },
        Run::Metric(m) => EvaluatorKind::Metric(Box::new(m.clone())),
        Run::Score(s) => EvaluatorKind::Score(Box::new(s.clone())),
    }
}

/// Makes the agent's new files show up in `git diff <base>`: at a stop the work is not committed yet (rlt commits it after the session),
/// and a rubric's `diff` input or a `changed` scope reads the diff. `--intent-to-add` records the paths and nothing else, and rlt's own
/// `git add -A` after the session takes them as they are. Best effort.
fn show_new_files(evaluators: &[InlineEvaluator]) {
    let reads_the_diff = evaluators.iter().any(|g| matches!(g.run, Run::Rubric { .. } | Run::Metric(_) | Run::Score(_)));
    if reads_the_diff {
        let _ = std::process::Command::new("git").args(["add", "--intent-to-add", "--all"]).stdin(std::process::Stdio::null()).output();
    }
}

/// Runs one inline evaluator in the current folder, as the attempt would: its evaluation, and what a rubric's ruler spent.
fn run_inline(g: &InlineEvaluator, base: Option<&str>) -> (Evaluation, Option<Usage>) {
    let ruler = g.ruler.clone().unwrap_or_default();
    let name = if ruler.agent.is_empty() { "claude" } else { ruler.agent.as_str() };
    let Ok(backend) = crate::backend::for_name(name) else { return (Evaluation::failed(format!("no agent `{name}`")), None) };
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let none = crate::isolation::Isolation::None;
    let src = crate::core::evaluator::NoEvaluators;
    crate::core::evaluator::run(&kind_of(&g.run), &g.name, &cwd, backend, &ruler.model, &ruler.effort, g.timeout, None, "inline", none, &src, base)
}

/// The file that counts session `session`'s blocks: in the worker-writable `rlt/state/`, because the hook, a part of the session,
/// must write it even under `sandbox` (the spec and the settings are in `rlt/private/`, which it can only read).
pub(super) fn state_file(dir: &Path, session: u32) -> PathBuf {
    crate::paths::rlt_dir(dir).join("inline").join(format!("s{session}.json"))
}

/// What a session's ruler calls cost, one JSON row per call, beside the block counts.
pub(super) fn spend_file(state: &Path) -> PathBuf {
    state.with_extension("spend.jsonl")
}

/// One ruler call a rubric inline evaluator made, as the hook records it for the run to charge.
#[derive(Debug, Serialize, Deserialize)]
struct Spent {
    agent: String,
    model: Option<String>,
    tokens: Tokens,
    cost_usd: Option<f64>,
}

/// The hook: what `rlt inline-hook --spec <file>` prints for one stop. Empty lets the agent stop; the block decision, as Claude Code
/// reads it, sends it back to work with the reason.
pub fn hook(spec_file: &Path) -> String {
    let Some(spec) = std::fs::read_to_string(spec_file).ok().and_then(|t| serde_json::from_str::<Spec>(&t).ok()) else {
        eprintln!("rlt inline-hook: no readable spec at {}", spec_file.display());
        return String::new();
    };
    let places = [spec.state.clone(), std::env::temp_dir().join(format!("rlt-inline-{:x}.json", fnv(&spec_file.display().to_string())))];
    let mut blocks: Blocks = places.iter().find_map(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut spent = vec![];
    show_new_files(&spec.evaluators);
    let reason = decide(&spec.evaluators, &mut blocks, |g| {
        let (evaluation, usage) = run_inline(g, spec.base.as_deref());
        let agent = g.ruler.as_ref().map(|r| r.agent.clone()).unwrap_or_default();
        spent.extend(usage.map(|u| Spent { agent, model: u.model, tokens: u.tokens, cost_usd: u.cost_usd }));
        evaluation
    });
    record_spend(&spec.state, &spent);
    // a confined session cannot write the spec's folder: its blocks are counted in its own temp folder instead
    let saved = serde_json::to_string(&blocks).ok().is_some_and(|t| places.iter().any(|p| std::fs::write(p, &t).is_ok()));
    if !saved {
        eprintln!("rlt inline-hook: could not count the blocks of this session");
    }
    reason.map(|r| serde_json::json!({ "decision": "block", "reason": r }).to_string()).unwrap_or_default()
}

/// Appends the ruler calls of this stop to the session's spend file (best effort: a session that cannot write it leaves them uncounted).
fn record_spend(state: &Path, rows: &[Spent]) {
    use std::io::Write;
    let lines: String = rows.iter().filter_map(|r| serde_json::to_string(r).ok()).map(|l| l + "\n").collect();
    if lines.is_empty() {
        return;
    }
    let file = spend_file(state);
    let written = std::fs::OpenOptions::new().create(true).append(true).open(&file).and_then(|mut f| f.write_all(lines.as_bytes()));
    if written.is_err() {
        eprintln!("rlt inline-hook: could not record what the ruler spent");
    }
}

/// A short, stable hash of `text` (FNV-1a), to name a file by.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
}

/// The ruler calls the hook of session `session` made: charged to the run by whoever launched the session, so a rubric inline evaluator counts
/// against the ceilings as a rubric evaluator at the attempt does. The agent that made each, and what it reported.
pub fn spent(dir: &Path, session: u32) -> Vec<(String, Usage)> {
    let text = std::fs::read_to_string(spend_file(&state_file(dir, session))).unwrap_or_default();
    text.lines()
        .filter_map(|l| serde_json::from_str::<Spent>(l).ok())
        .map(|s| (s.agent, Usage { model: s.model, tokens: s.tokens, cost_usd: s.cost_usd }))
        .collect()
}

/// What the inline evaluator did in session `session`, for the run log: how often each evaluator blocked its stop. `None` when it never did.
pub fn summary(dir: &Path, session: u32) -> Option<String> {
    let blocks: Blocks = serde_json::from_str(&std::fs::read_to_string(state_file(dir, session)).ok()?).ok()?;
    let said: Vec<String> = blocks.iter().filter(|(_, n)| **n > 0).map(|(name, n)| format!("`{name}` ×{n}")).collect();
    (!said.is_empty()).then(|| format!("the inline evaluator sent the worker back to work: {}", said.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inline_eval(name: &str, max_blocks: u32) -> InlineEvaluator {
        InlineEvaluator { name: name.into(), run: Run::Command { command: "true".into(), path: vec![] }, timeout: 5, max_blocks, ruler: None }
    }

    fn says(met: bool, why: &str) -> Evaluation {
        Evaluation::binary(met).with_rationale(why)
    }

    /// An evaluator that is not met blocks the stop with its reason; a met one lets the agent stop.
    #[test]
    fn an_unmet_inline_evaluator_blocks_and_a_met_one_does_not() {
        let mut blocks = Blocks::new();
        let reason = decide(&[inline_eval("tests", 3)], &mut blocks, |_| says(false, "add.py printed 2")).unwrap();
        assert!(reason.contains("- tests: add.py printed 2"), "{reason}");
        assert_eq!(blocks["tests"], 1);
        assert_eq!(decide(&[inline_eval("tests", 3)], &mut Blocks::new(), |_| says(true, "ok")), None);
    }

    /// An inline evaluator that never passes blocks `max_blocks` times and then lets the agent stop: the attempt decides from there. It is not
    /// even asked once its blocks are spent.
    #[test]
    fn an_inline_evaluator_stops_blocking_after_its_blocks_are_spent() {
        let (mut blocks, mut asked) = (Blocks::new(), 0);
        let mut stop = || decide(&[inline_eval("tests", 2)], &mut blocks, |_| { asked += 1; says(false, "no") });
        assert!(stop().is_some() && stop().is_some());
        assert!(stop().is_none());
        assert_eq!(asked, 2);
        assert_eq!(decide(&[inline_eval("off", 0)], &mut Blocks::new(), |_| says(false, "no")), None, "zero blocks is no inline evaluator");
    }

    /// Each inline evaluator counts on its own, and one reason lists every inline evaluator that is not met.
    #[test]
    fn the_reason_names_every_unmet_inline_evaluator() {
        let mut blocks = Blocks::from([("a".to_string(), 2)]);
        let reason = decide(&[inline_eval("a", 2), inline_eval("b", 2), inline_eval("c", 2)], &mut blocks, |g| says(g.name == "c", &format!("{} says no", g.name))).unwrap();
        assert!(reason.contains("- b: b says no") && !reason.contains("- a:") && !reason.contains("- c:"), "{reason}");
    }

    /// An evaluator that could not run blocks nothing, and is not counted.
    #[test]
    fn a_broken_inline_evaluator_does_not_trap_the_agent() {
        let mut blocks = Blocks::new();
        assert_eq!(decide(&[inline_eval("tests", 3)], &mut blocks, |_| Evaluation::failed("no such file")), None);
        assert!(blocks.is_empty());
    }

    /// The hook runs the real evaluator, counts the block in the spec's state file and prints Claude Code's decision.
    #[test]
    fn the_hook_blocks_with_the_evaluators_reason_and_counts() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("tests.sh");
        std::fs::write(&script, "#!/bin/sh\necho '{\"met\": false, \"rationale\": \"still wrong\"}'\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let evaluators = vec![InlineEvaluator { name: "tests".into(), run: Run::Script { path: script }, timeout: 30, max_blocks: 1, ruler: None }];
        let spec = Spec { evaluators, state: dir.path().join("state.json"), base: None };
        let spec_file = dir.path().join("spec.json");
        super::super::write_json(&spec_file, &spec).unwrap();
        let first: serde_json::Value = serde_json::from_str(&hook(&spec_file)).unwrap();
        assert_eq!(first["decision"], "block");
        assert!(first["reason"].as_str().unwrap().contains("still wrong"));
        assert_eq!(hook(&spec_file), "", "its one block is spent");
        assert!(std::fs::read_to_string(dir.path().join("state.json")).unwrap().contains("\"tests\":1"));
        assert_eq!(hook(&dir.path().join("missing.json")), "", "no spec, no block");
    }

    /// What a ruler spent is recorded beside the counts and read back by the run, once per call.
    #[test]
    fn a_rubric_inline_evaluators_spend_is_recorded_for_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let state = state_file(dir.path(), 4);
        std::fs::create_dir_all(state.parent().unwrap()).unwrap();
        let call = |out| Spent { agent: "claude".into(), model: Some("m".into()), tokens: Tokens { output: Some(out), ..Tokens::default() }, cost_usd: Some(0.5) };
        record_spend(&state, &[call(7), call(9)]);
        record_spend(&state, &[]);
        let got = spent(dir.path(), 4);
        assert_eq!(got.len(), 2);
        assert_eq!((got[1].0.as_str(), got[1].1.tokens.output, got[1].1.cost_usd), ("claude", Some(9), Some(0.5)));
        assert!(spent(dir.path(), 5).is_empty());
    }
}

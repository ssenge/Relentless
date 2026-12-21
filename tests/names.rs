//! The old names do not come back. Two generations of them:
//! - the product was AgenticGoGo (`agg`, `AGG_*`), its checks were "judges" and then "verifiers" with "verdicts", a
//!   failed atom went to a "task force", and a human answered through `hil_*` calls;
//! - before the algebra (the rework), a workflow was a loop file or a process file, a run ended on `done_if`, a human's
//!   decision was a checkpoint (`CP<k>`), an agent's escalation was a ladder of tiers, and the inline evaluators were a
//!   stop guard. The interpreters' modules were `loop_` and `workflow::process`, and the lowered types carried "step";
//! - before one executor (rework stage 11), a term was lowered onto the loop engine or the runner, or ran on the Rust
//!   interpreter, and a shape none of them ran was refused as not yet interpretable; a Rust program forked its run for
//!   parallel work (now lanes only).
//!
//! This scans what ships: sources (the web UI's included), tests, plugin, examples, scripts, the docs and the top-level
//! texts. The CHANGELOG is history and says what was said; the recorded streams under `tests/fixtures/` likewise.

use regex::Regex;
use std::path::{Path, PathBuf};

/// Every file under `dir` that is text we own (skips build output and dependencies).
fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if !matches!(name.as_str(), "node_modules" | "build" | ".svelte-kit" | "target" | ".git") {
                files(&p, out);
            }
        } else if matches!(p.extension().and_then(|x| x.to_str()), Some("rs" | "js" | "svelte" | "sh" | "md" | "yaml" | "yml" | "json" | "toml" | "py" | "html" | "css")) {
            out.push(p);
        }
    }
}

/// The files scanned: `dirs` walked, plus the top-level texts; never this file or the recorded streams.
fn shipped(dirs: &[&str]) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut all = Vec::new();
    for d in dirs {
        files(&root.join(d), &mut all);
    }
    for f in ["README.md", "AGENTS.md", "Cargo.toml"] {
        all.push(root.join(f));
    }
    all.retain(|f| !f.ends_with("tests/names.rs") && !f.to_string_lossy().contains("tests/fixtures/"));
    all
}

/// Every line of `files` that `old` matches once `clean` had its say, as `path:line: text`.
fn hits(files: &[PathBuf], old: &Regex, clean: impl Fn(&Path, &str) -> String) -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut out = Vec::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(f) else { continue };
        for (i, line) in text.lines().enumerate() {
            if old.is_match(&clean(f, line)) {
                out.push(format!("{}:{}: {}", f.strip_prefix(root).unwrap().display(), i + 1, line.trim()));
            }
        }
    }
    out
}

/// No file that ships names the product or its checks the old way.
#[test]
fn the_old_names_are_gone_from_what_ships() {
    // `\bagg\b` misses an old name glued behind an escape sequence ("\nagg/private/"), so that is its own alternative
    let old = Regex::new(r"(?i)\bagg\b|AGG_|agenticgogo|judg(e|ing|ed)|\\[ntr]agg|verifier|verdict|task.force|hil_(bool|choose|input)").unwrap();
    let files = shipped(&["src", "tests", "plugin", "examples", "scripts", ".github", "docker", "docs"]);
    let found = hits(&files, &old, |f, line| {
        // `judgement` is the English word, not the old name
        let line = line.replace("judgement", "").replace("judgment", "");
        // the installer (and its test) name the old binary on purpose: it tells the user to remove it
        if f.ends_with("scripts/install.sh") || f.ends_with("tests/install.rs") { line.replace("agg", "") } else { line }
    });
    assert!(found.is_empty(), "old names are back:\n{}", found.join("\n"));
}

/// No file that ships speaks of the workflow the way it was spoken of before the algebra.
///
/// Words that stay on purpose, and are not matched: a *step* as a position or one move of a run (`--from <step>`,
/// `{{ step.<id> }}`, the records' `step` fields, `steps.jsonl`; AGENTS.md lists them), the *isolation tiers*
/// (none, sandbox, container), and *guard* in its plain sense (a cost guard, an RAII guard).
#[test]
fn the_words_before_the_algebra_are_gone_from_what_ships() {
    let old = Regex::new(concat!(
        r"(?i)checkpoint|\bCP<|\b(loop|process) files?\b|done_if|\bladders?\b|\b(tool|agent) tiers?\b|process runner",
        r"|ROLLBACK GATE|stop guard\b|rlt guard\b|(^\s*|[{,]\s*)guard:|(^|[{,\s])use:\s*[a-z_]+\.[a-z_]+",
        r"|\bloop_\b|workflow::process\b|\bto_process\b|Kind::(Outside|Planned|Parallel)\b",
        r"|\b(SeqStep|StepBody|ResolvedStep|StepContract|StepSettings|StepEnd|StepStaging|PickStep|LadderSpec|TierSpec|AgentTier)\b",
    ))
    .unwrap();
    let files = shipped(&["src", "tests", "plugin", "examples", "scripts", ".github", "docker", "docs"]);
    // `CHECKPOINT_DISABLE` is a third-party tool's switch (docker/swe-metrics), not the old human decision
    let found = hits(&files, &old, |_, line| line.replace("CHECKPOINT_DISABLE", ""));
    assert!(found.is_empty(), "words from before the algebra are back:\n{}", found.join("\n"));
}

/// The API before `Workflow` was the one type (rework stage 3b) does not come back: a term built from an `Atom` and a
/// `Contract`, `run_workflow` beside `run`, the `gate_*` calls, the `*_else`/`*_until`/`*_keep_if` constructors, a Rust
/// function as an atom, `driver::run` around `main`, the `.value` accessor and the `else`/`inputs` keys.
#[test]
fn the_api_before_one_workflow_type_is_gone_from_what_ships() {
    let old = Regex::new(concat!(
        r"\brun_workflow\b|\brlt\.gate_(bool|choose|input)\b|\bwhen_else\b|\bchoice_until\b|\battempt_keep_if\b|Workflow::Func\b",
        r"|\bfunc\(\s*\x22|driver::run\b|Contract::default\(\)\.(pre|post)\b|\bagent\(Atom::",
        r"|\b[a-z_]+\.value\s*(>=|<=|==|!=|>|<)\s*[0-9]|(^\s*|[{,]\s*)else:\s|^inputs:",
    ))
    .unwrap();
    let files = shipped(&["src", "tests", "plugin", "examples", "scripts", ".github", "docker", "docs"]);
    // the condition parser's own message names the spelling it refuses, and its tests write it
    let found = hits(&files, &old, |f, line| {
        let refused = f.ends_with("src/core/stop/parse.rs") || f.ends_with("src/core/stop/tests.rs") || f.ends_with("tests/names.rs");
        // a rubric's frontmatter has `inputs:` of its own; a Python `else:` is no key
        let foreign = (line.starts_with("inputs:") && f.extension().is_some_and(|e| e != "yaml")) || f.extension().is_some_and(|e| e == "py");
        if refused || foreign { String::new() } else { line.to_string() }
    });
    assert!(found.is_empty(), "the API before one workflow type is back:\n{}", found.join("\n"));
}

/// What a reader copies — the examples, the docs, the top-level texts — runs a workflow with `.run()` on the run's
/// project: no `Relentless::open(".")`, no `Atom`, no engine call on an instance (`rlt.run(&…)`, `rlt.evaluate(&…)`,
/// `rlt.attempt()`, `rlt.rollback()`). The engine's own tests drive those; a program does not.
#[test]
fn what_a_reader_copies_uses_the_workflow_api() {
    let old = Regex::new(r#"Relentless::open\("\."\)|\bAtom::(new|template)\b|\brlt\.(run|evaluate)\(&|\brlt\.(attempt|rollback)\(\)"#).unwrap();
    let mut files = shipped(&["examples", "docs"]);
    files.retain(|f| !f.ends_with("Cargo.toml"));
    let found = hits(&files, &old, |_, line| line.to_string());
    assert!(found.is_empty(), "the engine's calls in what a reader copies:\n{}", found.join("\n"));
}

/// The keys before one word per concept do not come back in a workflow file or a doc: `prompt_file`/`role_prompt_file`
/// (one key `prompt` takes a file or the text) and `pre`/`post` (the commands around an atom are `before`/`after`).
#[test]
fn the_twin_keys_are_gone_from_files_and_docs() {
    let old = Regex::new(r"\b(role_)?prompt_file:|(^\s*|[{,]\s*)(pre|post):\s").unwrap();
    let mut files = shipped(&["plugin", "examples", "scripts", "docs"]);
    files.retain(|f| matches!(f.extension().and_then(|x| x.to_str()), Some("yaml" | "yml" | "md")));
    let found = hits(&files, &old, |_, line| line.to_string());
    assert!(found.is_empty(), "a twin key is back:\n{}", found.join("\n"));
}

/// The forms before the demo's API (rework stage 3c) do not come back: `agent(..)`/`agent:` as the agent atom (it is
/// `task`), a condition as a string in Rust (`.until("tests")`: a condition is built from evaluators), the `{ until, max,
/// do }` node (`until`/`max` are keys of any node), and the demo's old file `demo/workflow.yaml` (it is `demo.yaml`). An
/// agent CLI is still an `agent:` of a role (`agent: "claude"`) and `Role::agent(..)`.
#[test]
fn the_forms_before_task_and_typed_conditions_are_gone_from_what_ships() {
    let old = Regex::new(concat!(
        r"(^|[^\w.:])agent\((\x22|[a-z_]{2,}\))",
        r#"|(^\s*(- )?|[{,]\s*|\\n\s*(- )?|["`]\s*(- )?)agent:\s*(\{|$|\\n|#)"#,
        r#"|\.(until|keep_if|precondition)\(\x22|(^|[^\w.])when\(\x22"#,
        r"|\{\s*until:[^{}]*\bdo:|demo/workflow\.yaml",
    ))
    .unwrap();
    let files = shipped(&["src", "tests", "plugin", "examples", "scripts", ".github", "docker", "docs"]);
    let found = hits(&files, &old, |_, line| line.to_string());
    assert!(found.is_empty(), "a form before `task` and typed conditions is back:\n{}", found.join("\n"));
}

/// The engines before the one executor (rework stage 11) do not come back: the loop engine, the runner, the Rust
/// interpreter, the lowering onto them and a shape none of them ran. Another tool's runner (swe-metrics', GitHub
/// Actions', a test runner, the timeout runner of `os::proc`) is no engine of rlt's.
#[test]
fn the_engines_before_one_executor_are_gone_from_what_ships() {
    // (each word with a bracketed letter, so a plain search of the tree for the old names finds none here either)
    let old = Regex::new(r"(?i)loop_[e]ngine|loop engine\b|workflow::[r]unner|\brunner\b|rust interpreter|not [i]nterpretable yet|\bto_(loop|runner)\b|driver::file\b|core::walk\b|two engines").unwrap();
    let files = shipped(&["src", "tests", "plugin", "examples", "scripts", ".github", "docker", "docs"]);
    let found = hits(&files, &old, |f, line| {
        let foreign = ["runner.os", "@vitest/runner", "runner/measure.py", "swe-metrics' runner", "timeout runner", "timeout-runner",
                       "command runner", "aware runner", "than the runner", "test runner", "keeps the runner"];
        let lock = f.ends_with("package-lock.json");
        if lock || foreign.iter().any(|w| line.contains(w)) { String::new() } else { line.to_string() }
    });
    assert!(found.is_empty(), "an engine before the one executor is back:\n{}", found.join("\n"));
}

/// Parallel work is lanes only: the facade's forks (`Relentless::fork`/`merge`, `fork_seed`, their ledger records and the
/// conflict they ended in) do not come back. An agent session's fork (`Atom::fork`, `--fork-session`) is another thing.
#[test]
fn the_facade_forks_are_gone_from_what_ships() {
    let old = Regex::new(r"Relentless::[f]ork\b|Relentless::[m]erge\b|\brlt\.[f]ork\(\)|\brlt\.[m]erge\(|\.[f]ork\(\)\?|\b[f]ork_seed\b|\b[m]erge fork\b|CallRecord::([F]ork|[M]erge|[S]ettled)\b|Fatal::[C]onflict\b|examples/[f]orks\.rs|\b[F]orkOf\b").unwrap();
    let files = shipped(&["src", "tests", "plugin", "examples", "scripts", ".github", "docker", "docs"]);
    let found = hits(&files, &old, |f, line| if f.ends_with("package-lock.json") { String::new() } else { line.to_string() });
    assert!(found.is_empty(), "the facade's forks are back:\n{}", found.join("\n"));
}

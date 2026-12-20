//! Observe-only evaluators and inline evaluators, end to end against a fake `claude`: an observed evaluator is recorded as what it said
//! and never decides (in the Rust driver and in `rlt run`), and an inline-evaluated atom hands Claude Code a settings file whose Stop hook
//! blocks the stop with the evaluator's reason, a limited number of times.

mod common;

use common::Bounded;
use relentless::prelude::*;
use relentless::driver::{Atom, AttemptOutcome};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

/// The one environment mutation in this binary: a `bin/` with the fake `claude` and the built `rlt` (an inline evaluator's hook runs
/// `rlt inline-hook`, so a Rust driver needs `rlt` on PATH), and a throwaway `HOME`. The fake claude appends its arguments to
/// `.git/args.log` of the project it runs in (one log per test) and commits a file, so every session lands one commit.
static ENV: LazyLock<PathBuf> = LazyLock::new(|| {
    let root = std::env::temp_dir().join(format!("rlt-observe-env-{}", std::process::id()));
    let (bin, home) = (root.join("bin"), root.join("home"));
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let claude = bin.join("claude");
    std::fs::write(
        &claude,
        r#"#!/bin/sh
worker=
for a in "$@"; do
  case "$a" in
    --version) echo "fake-claude 0.0.0"; exit 0 ;;
    *INSTRUCTIONS.md*) worker=1 ;;
  esac
done
if [ -n "$worker" ]; then
  printf '%s\n' "$@" | grep -v INSTRUCTIONS >> "$(cd "$(git rev-parse --git-common-dir)" && pwd)/args.log"
  echo "session $$" > "worker-$$.txt"
  git add -A >/dev/null 2>&1
  git commit -qm "worker: did work" >/dev/null 2>&1
fi
printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"result":"done","session_id":"fake-'$$'","usage":{"output_tokens":1},"total_cost_usd":0.01}'
"#,
    )
    .unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let rlt = std::path::Path::new(env!("CARGO_BIN_EXE_rlt"));
    std::os::unix::fs::symlink(rlt, bin.join("rlt")).unwrap();
    std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
    std::env::set_var("HOME", &home);
    root
});

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A git repository on `main` with one commit.
fn project() -> tempfile::TempDir {
    LazyLock::force(&ENV);
    let d = tempfile::tempdir().unwrap();
    git(d.path(), &["init", "-q", "-b", "main"]);
    git(d.path(), &["config", "user.name", "t"]);
    git(d.path(), &["config", "user.email", "t@t"]);
    std::fs::write(d.path().join("README"), "x").unwrap();
    git(d.path(), &["add", "-A"]);
    git(d.path(), &["commit", "-qm", "base"]);
    d
}

fn script(dir: &Path, rel: &str, body: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, body).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn work() -> Atom {
    Atom::new("implement").model("fake").prompt("do a chunk")
}

/// An evaluator that is met while fewer than two session files exist: the second session breaks it.
const AT_MOST_ONE: &str = "#!/bin/sh\nif [ \"$(ls worker-*.txt 2>/dev/null | wc -l)\" -ge 2 ]; then echo '{\"met\": false, \"rationale\": \"two sessions wrote\"}'; else echo '{\"met\": true, \"rationale\": \"fine\"}'; fi\n";

/// Two atoms, an attempt after each, and the evaluator asked after each: what the second attempt does with an evaluator that fell from met.
fn second_attempt(evaluator: &Evaluator) -> (Evaluation, AttemptOutcome) {
    let d = project();
    script(d.path(), "lint.sh", AT_MOST_ONE);
    let rlt = Relentless::open(d.path()).unwrap();
    rlt.run(&work()).unwrap();
    assert!(rlt.evaluate(evaluator).met());
    assert!(matches!(rlt.attempt().unwrap(), AttemptOutcome::Kept));
    rlt.run(&work()).unwrap();
    let evaluation = rlt.evaluate(evaluator);
    (evaluation, rlt.attempt().unwrap())
}

/// An enforced evaluator that falls from met regresses, and the attempt rolls the work back.
#[test]
fn an_enforced_evaluator_that_falls_rolls_the_attempt_back() {
    let (evaluation, attempt) = second_attempt(&Evaluator::script("lint", "lint.sh"));
    assert!(!evaluation.met());
    assert!(matches!(attempt, AttemptOutcome::RolledBack), "{attempt:?}");
}

/// The same evaluator, observe-only: it reads met, says what it really said, and the attempt keeps the work: it cannot regress.
#[test]
fn an_observed_evaluator_is_recorded_and_never_holds_the_attempt() {
    let (evaluation, attempt) = second_attempt(&Evaluator::script("lint", "lint.sh").observe());
    assert!(evaluation.met(), "{evaluation:?}");
    assert_eq!(evaluation.observed, Some(false));
    assert!(evaluation.rationale().starts_with("observed only, NOT met: two sessions wrote"), "{}", evaluation.rationale());
    assert!(matches!(attempt, AttemptOutcome::Kept), "{attempt:?}");
}

/// An observe-only evaluator that really passes says so, and the record keeps both facts.
#[test]
fn an_observed_pass_is_recorded_as_met() {
    let d = project();
    script(d.path(), "ok.sh", "#!/bin/sh\necho '{\"met\": true, \"rationale\": \"fine\"}'\n");
    let rlt = Relentless::open(d.path()).unwrap();
    let evaluation = rlt.evaluate(&Evaluator::script("ok", "ok.sh").observe());
    assert_eq!((evaluation.met(), evaluation.observed), (true, Some(true)));
    let ledger = std::fs::read_to_string(relentless::paths::calls_jsonl(d.path())).unwrap();
    assert!(ledger.contains("\"observed\":true"), "the ledger records the observation:\n{ledger}");
}

/// The arguments the fake claude was given in `dir`'s project, every session after the other.
fn args_log(dir: &Path) -> PathBuf {
    dir.join(".git/args.log")
}

/// The hook command an inline-evaluated session was given: its settings file, from the arguments the fake claude logged.
fn hook_command(dir: &Path) -> String {
    let args = std::fs::read_to_string(args_log(dir)).unwrap_or_default();
    let lines: Vec<&str> = args.lines().collect();
    let at = lines.iter().position(|l| *l == "--settings").unwrap_or_else(|| panic!("the session got no --settings:\n{args}"));
    let settings: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(lines[at + 1]).unwrap()).unwrap();
    let private = std::fs::canonicalize(dir).unwrap().join("rlt/private/inline");
    assert!(std::fs::canonicalize(lines[at + 1]).unwrap().starts_with(private), "the settings are rlt's, under private/: {}", lines[at + 1]);
    settings["hooks"]["Stop"][0]["hooks"][0]["command"].as_str().unwrap().to_string()
}

/// What the Stop hook prints when it runs once in `dir`.
fn stop(command: &str, dir: &Path) -> String {
    let out = Command::new("sh").arg("-c").arg(command).current_dir(dir).output_bounded().unwrap();
    assert!(out.status.success(), "the hook always exits 0: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).to_string()
}

const NOT_YET: &str = "#!/bin/sh\necho '{\"met\": false, \"rationale\": \"add.py printed 2\"}'\n";

/// An inline-evaluated atom gets a settings file with a Stop hook that blocks with the evaluator's reason, `max_blocks` times, then lets the
/// agent stop: the attempt decides from there.
#[test]
fn an_inline_evaluated_atom_gets_a_stop_hook_that_blocks_a_limited_number_of_times() {
    let d = project();
    script(d.path(), "tests.sh", NOT_YET);
    let rlt = Relentless::open(d.path()).unwrap();
    let tests = Evaluator::script("tests", "tests.sh").max_blocks(2);
    rlt.run(&work().inline(&tests)).unwrap();
    let command = hook_command(d.path());
    assert!(command.contains(" inline-hook --spec "), "{command}");
    for _ in 0..2 {
        let said: serde_json::Value = serde_json::from_str(&stop(&command, d.path())).unwrap();
        assert_eq!(said["decision"], "block");
        assert!(said["reason"].as_str().unwrap().contains("- tests: add.py printed 2"), "{said}");
    }
    assert_eq!(stop(&command, d.path()), "", "its two blocks are spent");
}

/// An inline evaluator that is met lets the agent stop at once, and an atom without an inline evaluator gets no hook.
#[test]
fn a_met_inline_evaluator_blocks_nothing_and_an_atom_without_one_has_no_hook() {
    let d = project();
    script(d.path(), "tests.sh", "#!/bin/sh\necho '{\"met\": true, \"rationale\": \"ok\"}'\n");
    let rlt = Relentless::open(d.path()).unwrap();
    rlt.run(&work().inline(&Evaluator::script("tests", "tests.sh"))).unwrap();
    assert_eq!(stop(&hook_command(d.path()), d.path()), "");
    let _ = std::fs::remove_file(args_log(d.path()));
    rlt.run(&work()).unwrap();
    let args = std::fs::read_to_string(args_log(d.path())).unwrap();
    assert!(!args.contains("--settings"), "no inline evaluator, no hook:\n{args}");
}

/// A rubric inline evaluator travels in the spec with the ruler that grades it, a metric inline evaluator with its declaration: the hook can run them.
#[test]
fn a_rubric_and_a_metric_inline_evaluator_travel_in_the_spec() {
    let d = project();
    script(d.path(), "spec.md", "Is the work done? Answer in the evaluation JSON.\n");
    let rlt = Relentless::open(d.path()).unwrap();
    let rubric = Evaluator::rubric("spec", "spec.md").inline();
    let metric = Evaluator::metric("cc", relentless::metrics::MetricEvaluator::new("complexity.cyclomatic").max(10.0)).max_blocks(1);
    rlt.run(&work().inline(&rubric).inline(&metric)).unwrap();
    let args = std::fs::read_to_string(args_log(d.path())).unwrap();
    let settings = args.lines().skip_while(|l| *l != "--settings").nth(1).unwrap_or_else(|| panic!("no --settings:\n{args}"));
    let command = hook_command(d.path());
    let spec_file = command.rsplit('\'').nth(1).unwrap().to_string();
    let spec: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&spec_file).unwrap()).unwrap();
    let evaluators = spec["evaluators"].as_array().unwrap();
    assert_eq!((evaluators[0]["run"]["kind"].as_str(), evaluators[0]["ruler"]["agent"].as_str()), (Some("rubric"), Some("claude")), "{spec}");
    assert_eq!((evaluators[1]["run"]["kind"].as_str(), evaluators[1]["max_blocks"].as_u64()), (Some("metric"), Some(1)), "{spec}");
    assert!(settings.ends_with("settings.json"));
}

/// A native evaluator lives in the driver's own process: it cannot inline evaluator, and the atom runs without an inline evaluator, saying so.
#[test]
fn an_evaluator_that_cannot_run_inline_leaves_the_atom_without_it() {
    let d = project();
    let rlt = Relentless::open(d.path()).unwrap();
    rlt.run(&work().inline(&Evaluator::native("n", |_| Evaluation::binary(true)))).unwrap();
    let args = std::fs::read_to_string(args_log(d.path())).unwrap();
    assert!(!args.contains("--settings"), "{args}");
}

/// A single-atom workflow file whose `until` names `until`; `evaluators` is the `evaluators:` block (YAML, may be "").
fn loop_project(until: &str, evaluators: &str) -> tempfile::TempDir {
    let d = project();
    script(d.path(), "rlt/evaluators/did.sh", "#!/bin/sh\nls worker-*.txt >/dev/null 2>&1 && echo '{\"met\": true, \"rationale\": \"ok\"}' || echo '{\"met\": false, \"rationale\": \"nope\"}'\n");
    script(d.path(), "rlt/evaluators/lint.sh", NOT_YET);
    std::fs::write(
        d.path().join("rlt/loop.yaml"),
        format!("roles: {{ worker: {{ agent: claude, model: fake }} }}\natoms:\n  worker: {{}}\nworkflow: {{ until: \"{until}\", do: worker }}\nsummary: {{ enabled: false }}\n{evaluators}"),
    )
    .unwrap();
    std::fs::create_dir_all(d.path().join("rlt/state")).unwrap();
    std::fs::write(d.path().join("rlt/state/STATE.md"), "do work\n").unwrap();
    d
}

fn rlt_run(dir: &Path) -> (i32, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_rlt"));
    c.current_dir(dir).args(["run", "rlt/loop.yaml", "--max-sessions", "1"]);
    let out = c.output_bounded().unwrap();
    (out.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

/// In `rlt run`, `until: "did AND lint"` waits for a lint that never passes, unless `lint` is observe-only: then the run is done
/// and the log says what lint would have done.
#[test]
fn an_observed_evaluator_does_not_hold_the_loop_back() {
    let enforced = loop_project("did AND lint", "");
    assert_eq!(rlt_run(enforced.path()).0, 4, "an enforced lint is never met: the session cap ends the run");
    let observed = loop_project("did AND lint", "evaluators: { lint: { observe: true } }\n");
    let (code, log) = rlt_run(observed.path());
    assert_eq!(code, 0, "{log}");
    assert!(log.contains("observed only: `lint` would have blocked"), "{log}");
    // …and `rlt observed` tallies it from the ledger
    let out = Command::new(env!("CARGO_BIN_EXE_rlt")).current_dir(observed.path()).arg("observed").output_bounded().unwrap();
    let tally = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(tally.contains("lint") && tally.contains("would have blocked") && tally.contains("add.py printed 2"), "{tally}");
    let json = Command::new(env!("CARGO_BIN_EXE_rlt")).current_dir(observed.path()).args(["observed", "--json"]).output_bounded().unwrap();
    let rows: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(rows[0]["evaluator"], "lint");
    assert!(rows[0]["would_have_blocked"].as_u64().unwrap() >= 1, "{rows}");
}

/// A project that never observed anything says so.
#[test]
fn rlt_observed_says_when_nothing_was_observed() {
    let d = loop_project("did", "");
    let out = Command::new(env!("CARGO_BIN_EXE_rlt")).current_dir(d.path()).arg("observed").output_bounded().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("no observe-only evaluator"), "{}", String::from_utf8_lossy(&out.stdout));
}

/// In `rlt run`, an evaluator with `inline: true` is run by the hook of every session of the atom, and the attempt still holds it.
#[test]
fn an_inline_evaluator_in_rlt_yaml_runs_in_every_session_and_the_attempt_still_holds_it() {
    let d = loop_project("did AND lint", "evaluators: { lint: { inline: { max_blocks: 1 } } }\n");
    let (code, log) = rlt_run(d.path());
    assert_eq!(code, 4, "the attempt still holds `lint`, which is never met:\n{log}");
    let command = hook_command(d.path());
    assert!(stop(&command, d.path()).contains("block"));
    assert_eq!(stop(&command, d.path()), "", "max_blocks: 1");
}

/// `rlt check` refuses what cannot work and warns about what only looks like a contract.
#[test]
fn rlt_check_names_the_inline_evaluators_and_observes_that_cannot_work() {
    let d = loop_project(
        "did",
        "evaluators:\n  both: { observe: true, inline: true }\n  lonely: { inline: true }\n  size: { metric: { id: size.lines }, max: 100, inline: true }\n",
    );
    let config = d.path().join("rlt/loop.yaml");
    let v = relentless::check::validate(&d.path().join("rlt"), &config, d.path());
    let problems: Vec<String> = v.problems.iter().map(|p| format!("{}: {}", p.path, p.message)).collect();
    let warnings: Vec<String> = v.warnings.iter().map(|p| format!("{}: {}", p.path, p.message)).collect();
    assert!(problems.iter().any(|p| p.starts_with("evaluators.both: `observe` and `inline` together")), "{problems:#?}");
    assert!(warnings.iter().any(|w| w.starts_with("evaluators.lonely.inline: `lonely` is only an inline evaluator")), "{warnings:#?}");
}

/// An observed evaluation reads met and vacuous whatever the evaluator said, and keeps what it said; an evaluator that could not run is a
/// broken evaluator to look at, not a halt.
#[test]
fn an_observed_evaluation_reads_met_and_keeps_what_was_said() {
    let no = Evaluation::binary(false).with_value(3.0).with_rationale("3 findings").observed();
    assert!(no.met && no.vacuous && no.error.is_none());
    assert_eq!((no.observed, no.value), (Some(false), Some(3.0)));
    assert_eq!(no.rationale, "observed only, NOT met: 3 findings");
    let yes = Evaluation::binary(true).with_rationale("clean").observed();
    assert_eq!((yes.met, yes.observed, yes.rationale.as_str()), (true, Some(true), "observed only, met: clean"));
    let broken = Evaluation::failed("no such file").observed();
    assert!(broken.met && broken.error.is_none());
    assert_eq!(broken.observed, Some(false));
    assert!(broken.rationale.starts_with("observed only, could not run: evaluator failed"), "{}", broken.rationale);
}

/// The marks of a workflow file's check, in each of its shapes; a plain command has none.
#[test]
fn a_process_check_can_be_observed_or_inline() {
    use relentless::core::model::Inline;
    use relentless::workflow::runner::format::Program;
    let p = Program::parse(
        "workflow: { seq: [{ id: p, seq: [{ agent: { id: s, postcondition: [{ run: x.sh, observe: true }, \
         { evaluator: t, inline: { max_blocks: 2 } }, { evaluator: u, inline: true }, y.sh] } }] }] }\n",
    )
    .unwrap();
    let step = &p.phases[0].nodes[0];
    let marks: Vec<_> = step.checks.iter().map(|c| c.marks()).collect();
    assert_eq!(marks, [(true, None), (false, Some(Inline { max_blocks: 2 })), (false, Some(Inline::default())), (false, None)]);
}

/// `rlt check` refuses a check that is both, and an inline evaluator on a template evaluator (a closure of rlt's own process).
#[test]
fn rlt_process_check_refuses_what_a_check_cannot_be() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("process.yaml");
    std::fs::write(
        &file,
        "evaluators: { size: { template: { doc: a.md, from: t.md } } }\n\
         workflow: { seq: [{ id: p, name: P, seq: [{ agent: { id: a, name: A, postcondition: [{ run: x.sh, observe: true, inline: true }, { evaluator: size, inline: true }] } }] }] }\n",
    )
    .unwrap();
    let found = relentless::workflow::runner::check::check(&file);
    assert!(found.iter().any(|f| f.contains("observe-only or an inline evaluator, not both")), "{found:#?}");
    assert!(found.iter().any(|f| f.contains("`template:` evaluator cannot be an inline evaluator")), "{found:#?}");
}

/// A workflow file with `run.evaluator_cache` wraps every script check in a cache wrapper: the check's `observe` and `inline` marks must
/// survive that, or the inline evaluator silently never runs (it did not, once).
#[test]
fn the_marks_of_a_check_survive_the_evaluator_cache() {
    let d = project();
    let home = d.path().join("wf");
    script(&home, "evaluators/ok.sh", "#!/bin/sh\necho '{\"met\": true, \"rationale\": \"ok\"}'\n");
    script(&home, "evaluators/bad.sh", NOT_YET);
    std::fs::create_dir_all(home.join("prompts")).unwrap();
    std::fs::write(home.join("prompts/work.md"), "do a chunk\n").unwrap();
    std::fs::write(d.path().join("tools.yaml"), "worker: { agent: claude, model: fake }\ncritic: { agent: codex }\n").unwrap();
    std::fs::write(d.path().join(".gitignore"), "rlt/state/\nrlt/private/\n").unwrap();
    std::fs::write(
        home.join("process.yaml"),
        "roles: { file: tools.yaml }\n\
         run: { evaluator_cache: { ignore: [] } }\n\
         workflow: { seq: [{ id: p, name: P, seq: [{ agent: { id: work, name: Work, postcondition: [{ run: evaluators/ok.sh, inline: true }, { run: evaluators/bad.sh, observe: true }] } }] }] }\n",
    )
    .unwrap();
    git(d.path(), &["add", "-A"]);
    git(d.path(), &["commit", "-qm", "process"]);
    let out = Command::new(env!("CARGO_BIN_EXE_rlt")).arg("run").arg(home.join("process.yaml")).arg(d.path()).current_dir(d.path()).output_bounded().unwrap();
    let log = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(0), "the observed check never holds the step back:\n{log}");
    let args = std::fs::read_to_string(args_log(d.path())).unwrap_or_default();
    assert!(args.contains("--settings"), "the inline evaluator check reached the worker's session:\n{args}\n{log}");
}

/// An atom whose check yields: the check decides the atom for its first `yield_after` unmet evaluations, the worker is sent back to
/// repair, and then the atom is done with the check's shortfall written to the run's open points, for the next gate's humans.
#[test]
fn a_check_that_yields_ends_the_atom_and_leaves_an_open_point() {
    let d = project();
    let home = d.path().join("wf");
    script(&home, "evaluators/bad.sh", NOT_YET);
    std::fs::create_dir_all(home.join("prompts")).unwrap();
    std::fs::write(home.join("prompts/work.md"), "do a chunk\n").unwrap();
    std::fs::write(d.path().join("tools.yaml"), "worker: { agent: claude, model: fake }\ncritic: { agent: codex }\n").unwrap();
    std::fs::write(d.path().join(".gitignore"), "rlt/state/\nrlt/private/\n").unwrap();
    std::fs::write(
        home.join("process.yaml"),
        "roles: { file: tools.yaml }\n\
         run: { open_points: open-points.md }\n\
         workflow: { seq: [{ id: p, name: P, seq: [{ agent: { id: work, name: Work, max: 5, postcondition: [{ run: evaluators/bad.sh, yield_after: 2 }] } }] }] }\n",
    )
    .unwrap();
    git(d.path(), &["add", "-A"]);
    git(d.path(), &["commit", "-qm", "process"]);
    let out = Command::new(env!("CARGO_BIN_EXE_rlt")).arg("run").arg(home.join("process.yaml")).arg(d.path()).current_dir(d.path()).output_bounded().unwrap();
    let log = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(0), "the yielded check no longer holds the step back:\n{log}");
    let points = std::fs::read_to_string(d.path().join("open-points.md")).unwrap_or_default();
    assert!(points.contains("yielded at the same failure, NOT met: add.py printed 2"), "the shortfall is an open point:\n{points}\n{log}");
    assert!(points.contains("(work-bad)"), "under the check's own label:\n{points}");
}

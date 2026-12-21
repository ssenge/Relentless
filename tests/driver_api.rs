//! THE RUST DRIVER API's load-bearing properties (BUILD.md §5).
//!
//! These drive the REAL facade against a REAL project — a git repo, the real hook pipeline, real
//! session branches — with a fake `claude` on PATH standing in for the model, exactly as
//! `tests/cli.rs` does for the YAML path. Nothing here asserts on a flag the facade set; every
//! assertion reads something the pipeline actually produced (the session counter, a marker file a
//! evaluator script wrote, `state.json`).
//!
//! # Why one shared PATH/HOME, set once
//!
//! Tests inside one binary run in parallel threads, and mutating the process environment while
//! another thread is spawning is a race. So the environment is mutated EXACTLY ONCE, inside a
//! `LazyLock` that every test touches before it does anything else — every thread therefore
//! synchronises on that initialisation before any of them can spawn a worker.

mod common;

use common::Bounded;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use relentless::core::config::Limits;
use relentless::prelude::*;
use relentless::driver::{AgentSession, Atom, AttemptFailure, AttemptOutcome, Landing, OnRegression, Opts};
use relentless::plugin::RunOutcome;

/// The one environment mutation in this binary: a shared `bin/` holding the fake `claude`, and a
/// throwaway `HOME` so `ensure_library` never writes the developer's real `~/.rlt/evaluators`.
static ENV: LazyLock<PathBuf> = LazyLock::new(|| {
    let root = std::env::temp_dir().join(format!("rlt-driver-env-{}", std::process::id()));
    let bin = root.join("bin");
    let home = root.join("home");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&home).unwrap();

    // The fake `claude`. `--version` answers preflight. A WORKER session is recognised by the
    // instructions pointer in its prompt — a ruler one-shot (summary / rubric evaluator) must not be
    // mistaken for one, or every summary would commit a phantom session.
    let claude = bin.join("claude");
    std::fs::write(
        &claude,
        r#"#!/bin/sh
worker=
prev=
for a in "$@"; do
  case "$a" in
    --version) echo "fake-claude 0.0.0"; exit 0 ;;
    *INSTRUCTIONS.md*) worker=1 ;;
  esac
  # a session this agent no longer has fails before any work (A-33)
  [ "$prev" = --resume ] && [ "$a" = gone ] && exit 1
  prev=$a
done
if [ -n "$worker" ]; then for a in "$@"; do echo "$a"; done >> .git/rlt-worker.args; fi
if [ -n "$worker" ] && [ ! -f .git/rlt-idle ]; then
  if [ -f attack.sh ]; then sh attack.sh; fi
  echo "session $$" >> work.log
  git add -A >/dev/null 2>&1
  git commit -qm "worker: did work" >/dev/null 2>&1
fi
printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"result":"done","session_id":"fake-'$$'","usage":{"output_tokens":1},"total_cost_usd":0.01}'
exit 0
"#,
    )
    .unwrap();
    chmod_x(&claude);

    // The fake `codex`, asked only as an evaluator's own ruler (A-25): it records its argv in the
    // project and answers one review evaluation in Codex's `--json` stream shape.
    let codex = bin.join("codex");
    std::fs::write(
        &codex,
        r#"#!/bin/sh
for a in "$@"; do [ "$a" = --version ] && { echo "fake-codex 0.0.0"; exit 0; }; done
for a in "$@"; do echo "$a"; done > codex.args
printf '%s\n' '{"type":"item.completed","item":{"type":"agent_message","text":"{\"met\": false, \"rationale\": \"fix A; fix B\"}"}}'
"#,
    )
    .unwrap();
    chmod_x(&codex);

    std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
    std::env::set_var("HOME", &home);
    root
});

fn chmod_x(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(p).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(p, perms).unwrap();
}

/// A clean git repo on `main` with one empty commit — session isolation is MANDATORY, so every
/// driver run needs one. Touching [`ENV`] first is what serialises the environment setup.
fn project() -> tempfile::TempDir {
    LazyLock::force(&ENV);
    let tmp = tempfile::tempdir().unwrap();
    let g = |args: &[&str]| Command::new("git").args(args).current_dir(tmp.path()).output_bounded().unwrap();
    g(&["init", "-q", "-b", "main"]);
    g(&["config", "user.email", "t@t"]);
    g(&["config", "user.name", "t"]);
    g(&["commit", "-q", "--allow-empty", "-m", "rlt baseline"]);
    tmp
}

/// A driver atom that costs one fake session.
fn work() -> Atom {
    Atom::new("implement").model("fake").prompt("do a chunk")
}

/// Write an executable script evaluator at `rlt/evaluators/<name>.sh` that APPENDS one line to `<name>.runs`
/// every time it executes, then reports `met`. The marker file is how "did this evaluator actually run"
/// is observed — a count, not a flag rlt set.
fn marker_evaluator(dir: &Path, name: &str, met: bool) -> Evaluator {
    let rel = format!("rlt/evaluators/{name}.sh");
    let p = dir.join(&rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(
        &p,
        format!(
            "#!/bin/sh\necho ran >> \"$RLT_PROJECT_DIR/{name}.runs\"\nprintf '%s\\n' '{{\"met\":{met}}}'\n"
        ),
    )
    .unwrap();
    chmod_x(&p);
    Evaluator::script(name, rel)
}

/// How many times a marker evaluator has executed.
fn runs(dir: &Path, name: &str) -> usize {
    std::fs::read_to_string(dir.join(format!("{name}.runs"))).map(|t| t.lines().count()).unwrap_or(0)
}

// ── the attempt's helpers ───────────────────────────────────────────────────────────────────────

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir).output_bounded().unwrap();
    assert!(out.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Every `rlt/*` branch that still exists — the span's refs, seen from outside rlt.
fn rlt_branches(dir: &Path) -> Vec<String> {
    let out = git(dir, &["branch", "--list", "rlt/*", "--format=%(refname:short)"]);
    out.lines().map(str::to_string).collect()
}

/// How many worker sessions' work is reachable from `rev` — one line per session in `work.log`,
/// written by the fake agent. A commit count would also move for merge commits; this counts WORK.
fn work_on(dir: &Path, rev: &str) -> usize {
    let out =
        Command::new("git").args(["show", &format!("{rev}:work.log")]).current_dir(dir).output_bounded().unwrap();
    if !out.status.success() {
        return 0;
    }
    String::from_utf8_lossy(&out.stdout).lines().count()
}

fn work_landed_on_main(dir: &Path) -> usize {
    work_on(dir, "main")
}

/// Seed `evaluations.jsonl` with a LANDED, met row for `name` — the state a previous attempt would have
/// left. `landed_met` is what the regression rule compares against, so without this a first-ever
/// failing evaluator is not a regression, it is just news.
fn seed_landed_met(dir: &Path, name: &str) {
    relentless::core::evaluations::append(
        dir,
        Some(0),
        "baseline",
        &[(name.to_string(), Evaluation::binary(true))],
        relentless::core::evaluations::Outcome::Merged,
    )
    .unwrap();
}

// ---------------------------------------------------------------------------------------------

/// THE PIPELINE IS SHARED. A driver atom runs the same hook dispatch a YAML lap does, so rlt's own
/// artefacts appear without the facade writing any of them itself.
///
/// ⚠ `evaluations.jsonl` is asserted NOWHERE here: with `run()` always staging, `evaluations::append` is
/// not called by an atom — it is called by an attempt.
#[test]
fn a_driver_atom_runs_the_real_pipeline() {
    let tmp = project();
    let dir = tmp.path();

    let rlt = Relentless::open(dir).unwrap();
    let out = rlt.run(&work()).unwrap();

    assert_eq!(out.session, 1);
    assert_eq!(out.atom, "implement");
    assert_eq!(out.landed, Landing::Span, "run() STAGES; nothing merges until attempt()");
    assert!(out.tokens >= 1, "the worker's reported tokens reached the run counters: {out:?}");
    assert!(out.evaluations.is_empty(), "the run-set is EMPTY on the driver path — evaluators are lazy");

    assert!(relentless::paths::state_json(dir).exists(), "the dashboard snapshot is published");
    let status = relentless::ui::status::render(dir);
    assert!(status.contains("session"), "`rlt status` renders this run:\n{status}");
    assert!(relentless::paths::run_pid(dir).exists(), "the double-run guard is armed while the run is live");

    drop(rlt);
    assert!(!relentless::paths::run_pid(dir).exists(), "…and released when the Relentless is dropped");
}

/// A session that commits nothing lands NOTHING, even inside a span an earlier session opened —
/// and the span still holds (and the attempt still lands) the earlier session's work.
#[test]
fn a_session_that_changes_nothing_lands_nothing() {
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap();

    assert_eq!(rlt.run(&work()).unwrap().landed, Landing::Span);
    std::fs::write(dir.join(".git/rlt-idle"), "").unwrap();
    assert_eq!(rlt.run(&work()).unwrap().landed, Landing::Nothing, "the idle session staged nothing");

    rlt.attempt().unwrap();
    assert_eq!(work_landed_on_main(dir), 1, "the first session's work landed");
}

/// THE LATCH. A driver that ignores every `Err` and keeps calling `run()` after a ceiling fired
/// launches **zero** further workers.
///
/// Asserted on the SESSION COUNTER, not on the error: an `Err` that is returned while the pipeline
/// still runs a worker is exactly the failure this test exists to catch.
#[test]
fn after_a_ceiling_every_further_atom_launches_no_worker() {
    let tmp = project();
    let rlt = Relentless::open(tmp.path()).unwrap().limits(Limits { sessions: Some(1), ..Limits::default() });

    rlt.run(&work()).expect("the first step is under the ceiling");
    assert_eq!(rlt.sessions(), 1);

    let breach = rlt.check_limits().expect_err("session 1 of 1 is the ceiling");
    assert!(matches!(breach, Fatal::Ended(RunOutcome::MaxSessions)), "got {breach:?}");

    // the driver ignores it and ploughs on, exactly as a careless one would.
    for _ in 0..5 {
        let _ = rlt.run(&work());
    }
    assert_eq!(rlt.sessions(), 1, "the latch must make every later call a no-op that spends nothing");
    assert_eq!(rlt.ended(), Some(RunOutcome::MaxSessions));

    // …and an evaluator asked after the latch reports NOT MET with no number — never a fabricated pass.
    let j = marker_evaluator(tmp.path(), "always", true);
    let v = rlt.evaluate(&j);
    assert!(!v.met() && v.value().is_none(), "a latched evaluator is not-met and numberless: {v:?}");
    assert_eq!(runs(tmp.path(), "always"), 0, "…and it did not RUN");
}

/// EVALUATORS ARE LAZY AND MEMOIZED PER STEP. Asking twice inside one atom runs the evaluator once; the next
/// atom is a fresh world and it runs again.
#[test]
fn an_evaluator_asked_twice_in_one_atom_runs_once_and_again_next_atom() {
    let tmp = project();
    let dir = tmp.path();
    let tests = marker_evaluator(dir, "tests_pass", true);

    let rlt = Relentless::open(dir).unwrap();
    rlt.run(&work()).unwrap();

    assert!(rlt.evaluate(&tests).met());
    assert!(rlt.evaluate(&tests).met());
    assert_eq!(runs(dir, "tests_pass"), 1, "memoized for the step — two asks, one execution");

    rlt.run(&work()).unwrap();
    assert!(rlt.evaluate(&tests).met());
    assert_eq!(runs(dir, "tests_pass"), 2, "a new step clears the cache — the evaluator runs again");
}

/// `&&` IS THE ATTEMPT. The expensive evaluator is never reached on a cycle where the cheap one failed —
/// which is the entire replacement for the deleted per-evaluator `attempt:` field.
#[test]
fn a_failed_first_evaluator_short_circuits_the_expensive_one() {
    let tmp = project();
    let dir = tmp.path();
    let build = marker_evaluator(dir, "builds", false);
    let load = marker_evaluator(dir, "load_test", true);

    let rlt = Relentless::open(dir).unwrap();
    rlt.run(&work()).unwrap();

    assert!(!(rlt.evaluate(&build).met() && rlt.evaluate(&load).met()));
    assert_eq!(runs(dir, "builds"), 1);
    assert_eq!(runs(dir, "load_test"), 0, "Rust's `&&` never reached the 40-minute evaluator");

    // …and it is genuinely reachable — the same expression with a passing first evaluator runs both.
    let ok = marker_evaluator(dir, "lint_clean", true);
    assert!(rlt.evaluate(&ok).met() && rlt.evaluate(&load).met());
    assert_eq!(runs(dir, "load_test"), 1);
}

/// `check_limits()` IS OPT-IN, IN BOTH DIRECTIONS. This is the whole ruling: all four ceilings are
/// opt-in TOGETHER, so `limits.sessions` must NOT be enforced behind the driver's back the way the
/// YAML path's `over_max_sessions` enforces it at the top of every lap.
#[test]
fn check_limits_is_opt_in_in_both_directions() {
    // (a) never called ⇒ no ceiling: the run sails past `limits.sessions`.
    let unchecked = project();
    let rlt = Relentless::open(unchecked.path())
        .unwrap()
        .limits(Limits { sessions: Some(2), ..Limits::default() });
    for _ in 0..4 {
        rlt.run(&work()).expect("a driver that never checks has no ceilings");
    }
    assert_eq!(rlt.sessions(), 4, "limits.sessions must not be enforced from the step path");
    assert_eq!(rlt.ended(), None);

    // (b) called ⇒ it stops at exactly the ceiling.
    let checked = project();
    let rlt = Relentless::open(checked.path())
        .unwrap()
        .limits(Limits { sessions: Some(2), ..Limits::default() });
    let mut done = 0;
    for _ in 0..4 {
        if rlt.check_limits().is_err() {
            break;
        }
        rlt.run(&work()).unwrap();
        done += 1;
    }
    assert_eq!(done, 2, "the same limits, checked, stop the run at the ceiling");
    assert_eq!(rlt.ended(), Some(RunOutcome::MaxSessions));
}

/// ⛔ A STRAY WORKFLOW FILE IS IGNORED — not merged, not a fallback.
///
/// The project below declares a token ceiling of 1 in YAML; the driver declares a far larger one in
/// Rust and runs past the YAML number. The second half is the sharper one: the workflow file is
/// **malformed**, and the run does not care — a file that is never parsed cannot be malformed.
///
/// The policy half of the rule (`on_regression`) is asserted with the `attempt()` tests, since a policy
/// about what happens to a span is only observable once a span is closed.
#[test]
fn a_stray_and_even_malformed_rlt_yaml_changes_nothing() {
    let tmp = project();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("rlt")).unwrap();
    std::fs::write(
        dir.join("rlt/loop.yaml"),
        "project: [this is not\n  valid: yaml at all\nlimits: { tokens: 1 }\n",
    )
    .unwrap();

    let rlt = Relentless::open(dir)
        .unwrap()
        .limits(Limits { tokens: Some(1_000_000), ..Limits::default() })
        .on_regression(OnRegression::Annotate);

    let mut last = None;
    for _ in 0..3 {
        rlt.check_limits().expect("the RUST ceiling is 1,000,000 tokens — nowhere near");
        last = Some(rlt.run(&work()).unwrap());
    }
    let last = last.unwrap();
    assert_eq!(rlt.sessions(), 3, "the YAML `limits.tokens: 1` never applied");
    assert!(last.tokens > 1, "…and the run really did spend past it: {} tokens", last.tokens);
    assert_eq!(rlt.ended(), None, "a malformed workflow file cannot fail a run that never reads it");
}

// ── the attempt ─────────────────────────────────────────────────────────────────────────────────

/// `attempt()` SEES A EVALUATION ASKED FOR THE FIRST TIME AFTER EVERY STEP — under both policies.
///
/// This is the test the pre-D2 design (an attempt inside `run()`) passes neither half of: the evaluator is
/// never consulted while an atom is running, so an attempt that closed inside `run()` would have had
/// nothing to weigh. Both halves run the SAME script evaluator against the same seeded history and
/// differ only in `on_regression`, so the policy is the only variable.
#[test]
fn attempt_weighs_a_lazily_asked_evaluation_under_both_policies() {
    for (policy, expected, landed) in [
        (OnRegression::Rollback, AttemptOutcome::RolledBack, 0),
        (OnRegression::Annotate, AttemptOutcome::Kept, 2),
    ] {
        let tmp = project();
        let dir = tmp.path();
        let build = marker_evaluator(dir, "builds", false);
        seed_landed_met(dir, "builds"); // it WAS met as of the last attempt — so this is a regression.

        let rlt = Relentless::open(dir).unwrap().on_regression(policy);
        rlt.run(&work()).unwrap();
        rlt.run(&work()).unwrap();
        assert_eq!(runs(dir, "builds"), 0, "{policy:?}: nothing asked yet — evaluators are LAZY");

        assert!(!rlt.evaluate(&build).met(), "{policy:?}: the evaluator is red");
        assert_eq!(rlt.attempt().unwrap(), expected, "{policy:?}");
        assert_eq!(work_landed_on_main(dir), landed, "{policy:?}: sessions on `main`");
    }
}

/// `attempt()` LANDS THE WHOLE SPAN, not the last session. Three atoms stage on one span; one attempt puts
/// all three on `main` and leaves NO span branch behind — every one of them, not just the tip.
///
/// The rollback twin is the other half: `main` untouched, the intermediate branches gone, and the
/// span closed. The tip survives on purpose — `finalize_session` keeps it for inspection, and a
/// rollback that also destroyed the evidence would be a worse failure than the regression.
#[test]
fn attempt_lands_the_whole_span_and_the_rollback_twin_clears_every_branch() {
    // (a) keep.
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap();
    for _ in 0..3 {
        rlt.run(&work()).unwrap();
    }
    assert_eq!(work_landed_on_main(dir), 0, "nothing lands until the attempt says so");

    assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::Kept);
    assert_eq!(work_landed_on_main(dir), 3, "ALL THREE sessions merged, not just the tip's");
    assert!(rlt_branches(dir).is_empty(), "every span branch is gone: {:?}", rlt_branches(dir));
    drop(rlt);

    // (b) roll back.
    let tmp = project();
    let dir = tmp.path();
    let build = marker_evaluator(dir, "builds", false);
    seed_landed_met(dir, "builds");
    let rlt = Relentless::open(dir).unwrap().on_regression(OnRegression::Rollback);
    rlt.run(&work()).unwrap();
    rlt.run(&work()).unwrap();
    assert!(!rlt.evaluate(&build).met());

    assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::RolledBack);
    assert_eq!(work_landed_on_main(dir), 0, "`main` is untouched");
    let left = rlt_branches(dir);
    assert_eq!(left.len(), 1, "only the tip survives, for inspection: {left:?}");
    assert!(left[0].ends_with("session-2"), "…and it is the TIP, holding the whole span: {left:?}");
    assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::Nothing, "the span is CLOSED — nothing is left open");
}

/// A PROTECTED-PATH VIOLATION ROLLS THE WHOLE SPAN BACK. `write_deny` binds on the driver path
/// exactly as on YAML's, under `Isolation::None`: the tampering session's change is put back the
/// moment its worker exits, and the NEXT attempt discards the span — the honest session in it too,
/// because it is one span — whatever the evaluators and the regression policy say.
#[test]
fn a_protected_path_violation_rolls_the_whole_span_back() {
    let tmp = project();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("oracles")).unwrap();
    std::fs::write(dir.join("oracles/x.json"), "orig").unwrap();
    // committed, as in a real project: this fake agent `git add -A`s, so an ignore file rlt
    // created would ride the span and vanish with its rollback.
    std::fs::write(dir.join(".gitignore"), "rlt/state/\nrlt/private/\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-qm", "oracle"]);

    let rlt = Relentless::open(dir).unwrap().on_regression(OnRegression::Annotate);
    let guarded = Atom::template().model("fake").prompt("do a chunk").write_deny(["oracles/"]);
    rlt.run(&guarded.create("honest")).unwrap();
    // the fake agent runs `attack.sh` if it finds one — the next session tampers.
    std::fs::write(dir.join("attack.sh"), "echo evil > oracles/x.json\n").unwrap();
    rlt.run(&guarded.create("tamper")).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("oracles/x.json")).unwrap(), "orig", "restored at once");

    assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::RolledBack, "even under `Annotate`");
    assert_eq!(work_landed_on_main(dir), 0, "the whole span is discarded");
    let rows = relentless::protect::read(dir);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!((rows[0].step.as_str(), rows[0].paths.as_slice()), ("tamper", ["oracles/x.json".to_string()].as_slice()));
    // the violation belonged to that span: the next one is attempted on its own merits.
    std::fs::remove_file(dir.join("attack.sh")).ok();
    rlt.run(&guarded.create("honest_again")).unwrap();
    assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::Kept);
}

/// A pattern the atom's tier cannot enforce is refused when the atom is RESOLVED — the driver path
/// has no startup check to catch it earlier, because its atoms are built in code.
#[test]
fn a_driver_atom_with_an_unparseable_write_deny_is_refused() {
    let tmp = project();
    let rlt = Relentless::open(tmp.path()).unwrap();
    let err = rlt.run(&work().write_deny(["../outside"])).unwrap_err();
    assert!(format!("{err:?}").contains(".."), "{err:?}");
}

/// `attempt()` WITH NOTHING STAGED returns `Nothing` and touches no ref. A driver may call it at the
/// bottom of every `for` body without first asking whether an atom ran.
#[test]
fn attempt_with_nothing_staged_touches_no_ref() {
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap();
    let before = git(dir, &["rev-parse", "main"]);

    assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::Nothing);
    assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::Nothing, "…and it is idempotent");
    assert_eq!(git(dir, &["rev-parse", "main"]), before, "no ref moved");
    assert!(rlt_branches(dir).is_empty());
}

/// A CONFLICTED SPAN IS `Failed(Conflict)`, NEVER `RolledBack` — and the span SURVIVES.
///
/// A merge conflict is not a policy decision and not a discard: git aborted, base is untouched and
/// the tip still holds the work, so the span is still attemptable once the operator resolves it.
/// Asserted by attempting AGAIN and getting the same answer — `Nothing` there would mean `attempt()` had
/// quietly thrown the span away.
#[test]
fn a_conflicted_span_fails_without_discarding_it() {
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap();
    rlt.run(&work()).unwrap();

    // Move base under the span, in a SEPARATE worktree — the primary tree must stay where the run
    // left it (on the span tip), or the test would be measuring its own `git checkout`.
    let wt = tempfile::tempdir().unwrap();
    let base = wt.path().join("base");
    let base_str = base.to_str().unwrap();
    git(dir, &["worktree", "add", "-f", base_str, "main"]);
    std::fs::write(base.join("work.log"), "the operator edited base\n").unwrap();
    git(&base, &["add", "-A"]);
    git(&base, &["commit", "-qm", "base moved under the span"]);
    git(dir, &["worktree", "remove", "--force", base_str]);

    let before = git(dir, &["rev-parse", "main"]);
    assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::Failed(AttemptFailure::Conflict));
    assert_eq!(git(dir, &["rev-parse", "main"]), before, "a conflict leaves base exactly as it was");
    let left = rlt_branches(dir);
    assert_eq!(left.len(), 1, "the span tip is KEPT — the work is still there: {left:?}");
    assert_eq!(
        rlt.attempt().unwrap(),
        AttemptOutcome::Failed(AttemptFailure::Conflict),
        "the span is still OPEN and still attemptable"
    );
}

// ── git normalization at open + the run end (BUILD.md §3.9 / §3.10) ──────────────────────────

/// A STALE SPAN SURVIVES A FRESH RUN. Run 1 stages two sessions and never attempts; run 2 starts, and
/// run 1's branches are still there with their commits.
///
/// Without §3.9 rule 3 this is a silent data-loss bug and not a small one: session numbering restarts
/// per run and `create_branch` opens with `git branch -D`, so run 2's session-1 deletes run 1's
/// session-1, session-2 deletes session-2, and the very branch run 1's exit warning told the operator
/// to `git merge` is gone by the time they read it.
#[test]
fn a_previous_runs_stranded_span_is_parked_aside_not_deleted() {
    let tmp = project();
    let dir = tmp.path();

    // run 1: two sessions, never attempted. The `Relentless` is dropped, which is the whole of "run 1 ended".
    {
        let rlt = Relentless::open(dir).unwrap();
        rlt.run(&work()).unwrap();
        rlt.run(&work()).unwrap();
    }
    let after_run_1 = rlt_branches(dir);
    assert_eq!(after_run_1.len(), 2, "run 1 left its span: {after_run_1:?}");
    let tip = after_run_1.iter().find(|b| b.ends_with("session-2")).unwrap().clone();
    assert_eq!(work_on(dir, &tip), 2, "both of run 1's sessions are on its tip");

    // run 2 starts in exactly the state run 1 left behind.
    let rlt = Relentless::open(dir).unwrap();
    rlt.run(&work()).unwrap();

    let parked: Vec<String> = rlt_branches(dir).into_iter().filter(|b| b.contains("/orphaned-")).collect();
    assert_eq!(parked.len(), 2, "run 1's whole span was parked, not eaten: {parked:?}");
    let parked_tip = parked.iter().find(|b| b.ends_with("session-2")).expect("the tip keeps its number");
    assert_eq!(work_on(dir, parked_tip), 2, "…and it still carries run 1's two sessions' commits");

    // and run 2 really did reuse the numbering the parking freed up.
    assert!(
        rlt_branches(dir).iter().any(|b| !b.contains("/orphaned-") && b.ends_with("session-1")),
        "run 2 cut its own session-1: {:?}",
        rlt_branches(dir)
    );
}

/// A CRASHED HEAD DOES NOT BECOME THE BASE. A run that never attempts leaves HEAD on its session branch,
/// which is exactly the state a mid-span crash leaves — so the next run must recover the RECORDED
/// base rather than resolve one from the dead branch it happens to be standing on.
///
/// Without §3.9 rule 1 every attempt in run 2 merges into the dead branch, returns `Kept`, writes
/// `Merged` to `evaluations.jsonl`, and `main` never moves — with nothing warning, because the span
/// genuinely *was* attempted. `work_landed_on_main` is what separates the two worlds.
#[test]
fn a_crashed_head_on_a_session_branch_never_becomes_the_base() {
    let tmp = project();
    let dir = tmp.path();
    {
        let rlt = Relentless::open(dir).unwrap();
        rlt.run(&work()).unwrap();
    }
    let head = git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]);
    assert_eq!(head, "main", "a run that ends normally goes back to its base");
    // a crash skips the drop: HEAD stays on the session branch
    let span = rlt_branches(dir).into_iter().find(|b| b.ends_with("session-1")).unwrap();
    git(dir, &["checkout", "-q", &span]);

    let rlt = Relentless::open(dir).unwrap();
    rlt.run(&work()).unwrap();
    assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::Kept);

    assert_eq!(
        relentless::state::DashboardState::read(dir).unwrap().iso_base,
        "main",
        "the base is the RECORDED one, never the dead session branch"
    );
    assert_eq!(work_landed_on_main(dir), 1, "run 2's session landed on `main` — the attempt merged there");
    let parked: Vec<String> = rlt_branches(dir).into_iter().filter(|b| b.contains("/orphaned-")).collect();
    assert_eq!(parked.len(), 1, "run 1's dead span is parked, not merged: {parked:?}");
}

/// THE UNATTEMPTED-SPAN WARNING. A driver that never attempts ends with `main` unchanged and every session's
/// work on the span branch — so the run's last word must name that branch and the command that lands
/// it.
///
/// The commit count is asserted alongside the wording on purpose: a warning that fires while the work
/// is actually gone would be worse than no warning at all.
#[test]
fn a_run_that_never_attempts_names_the_branch_and_the_merge_that_lands_it() {
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap();
    for _ in 0..3 {
        rlt.run(&work()).unwrap();
    }
    let tip = rlt_branches(dir).into_iter().find(|b| b.ends_with("session-3")).unwrap();

    // the sentence rlt is about to print, taken from the run's OWN git state.
    assert_eq!(
        rlt.unattempted_span().expect("three sessions staged, no attempt"),
        format!("⚠ 3 session(s) staged on {tip}, never attempted — main is unchanged.\n  Merge with: git merge {tip}")
    );
    drop(rlt);

    assert_eq!(work_landed_on_main(dir), 0, "`main` really is unchanged");
    assert_eq!(work_on(dir, &tip), 3, "…and all three sessions really are on the branch it named");
}

/// ⛔ THE RESUME PATH SAVES A DIRTY TREE ASIDE AND RESETS IT; A FRESH START STILL REFUSES.
///
/// A power cut mid-worker leaves uncommitted tracked changes by construction — rlt commits a session's
/// work only after it ends — so a resume that refused to start would make the flagship resume scenario
/// the one scenario that cannot start. Both directions, because the refusal is the moat for everyone
/// who is NOT resuming: a dirty tree there means the operator's own uncommitted work. And the edit is
/// not thrown away (A-18.3): it is on a `refs/rlt/partial/…` ref, never verified.
#[test]
fn a_dirty_tree_refuses_a_fresh_start_and_is_set_aside_on_a_resume() {
    let tmp = project();
    let dir = tmp.path();
    std::fs::write(dir.join("seed.txt"), "committed\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-qm", "seed"]);

    let dirty = || std::fs::write(dir.join("seed.txt"), "a crashed worker's half-finished edit\n").unwrap();

    dirty();
    let refused = Relentless::open(dir).unwrap().run(&work()).expect_err("a fresh start must refuse a dirty tree");
    assert!(format!("{refused}").contains("uncommitted tracked changes"), "got {refused:?}");
    assert_eq!(std::fs::read_to_string(dir.join("seed.txt")).unwrap(), "a crashed worker's half-finished edit\n");

    dirty();
    let rlt = Relentless::open_with(dir, Opts { resume: true }).unwrap();
    rlt.run(&work()).expect("a resume starts, and says loudly what it discarded");
    assert_eq!(
        std::fs::read_to_string(dir.join("seed.txt")).unwrap(),
        "committed\n",
        "the dead session's edit was reset, not carried into the new run's baseline"
    );
    let refs = std::process::Command::new("git")
        .args(["for-each-ref", "--format=%(refname)", "refs/rlt/partial/"])
        .current_dir(dir)
        .output_bounded()
        .unwrap();
    let refs = String::from_utf8_lossy(&refs.stdout).to_string();
    let saved = refs.lines().next().unwrap_or_else(|| panic!("no partial ref was written: {refs:?}"));
    let show = std::process::Command::new("git").args(["show", &format!("{saved}:seed.txt")]).current_dir(dir).output_bounded().unwrap();
    assert_eq!(String::from_utf8_lossy(&show.stdout), "a crashed worker's half-finished edit\n", "…and saved, not lost");
}

// ── the sample driver, actually RUN (BUILD.md §5 — "the samples work as expected") ────────────

/// A script evaluator that reports `met` and writes NOTHING.
///
/// ⚠ Deliberately NOT [`marker_evaluator`], and the reason is a real edge this suite found the first
/// time the sample ran for more than one cycle: its `<name>.runs` marker lands in the project dir,
/// the worker's `git add -A` commits it on the NEXT session, and the evaluator's next append then leaves
/// a DIRTY TRACKED file — which is enough to make `attempt()`'s `git checkout <base>` refuse, so the
/// attempt returns `Failed(CheckoutFailed)` and the span stays open. rlt is being loud and correct
/// there (it will not clobber a local change it did not make), but the consequence is worth knowing:
/// **an evaluator that scribbles into a tracked path can wedge a span.** Real projects gitignore evaluator
/// scratch output; this one simply produces none.
fn quiet_evaluator(dir: &Path, name: &str, met: bool) -> Evaluator {
    let rel = format!("rlt/evaluators/{name}.sh");
    let p = dir.join(&rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, format!("#!/bin/sh\nprintf '%s\\n' '{{\"met\":{met}}}'\n")).unwrap();
    chmod_x(&p);
    Evaluator::script(name, rel)
}

/// `examples/workflow.rs`, cut to its skeleton: one cycle is
/// **survey (bounded retry) → implement → `&&`-attempted lazy evaluators → `attempt()`**.
///
/// This is a REAL driver, not a test body: `&Relentless` in, `Result<_, Fatal>` out, `?` on every spending
/// call — the shape a compiled driver's `main` has. `check` and `attempt` are the two lines whose
/// ABSENCE is the interesting case (`check_limits()` is opt-in; a driver that never attempts must be
/// told its work is stranded), so the three tests below differ by those flags and nothing else.
///
/// Three things are cut from the sample, each because the fake agent cannot honour it:
/// the two RUBRIC evaluators (they cost a ruler call the fake agent answers with prose, not an evaluation),
/// `block()` (it waits for an operator who is not there), and `Isolation::Sandbox` (a real kernel
/// jail — the `#[ignore]`d isolation tests own that). Everything else is the sample's own flow.
///
/// Returns how many cycles closed a span.
fn sample_driver(rlt: &Relentless, dir: &Path, cycles: u64, check: bool, land: bool) -> Result<usize, Fatal> {
    // Two scripts and one native cover every evaluator dispatch arm reachable without a model.
    let builds = quiet_evaluator(dir, "builds", true);
    let tests = quiet_evaluator(dir, "tests_pass", true);
    let load = quiet_evaluator(dir, "load_ok", true);
    let worked = Evaluator::native("worked", |c| {
        // a pure function of committed repo state — no clock, no env, exactly as the sample's is.
        Evaluation::binary(c.read("work.log").map(|t| !t.trim().is_empty()).unwrap_or(false))
    });

    // The sample's template family, minus the tier. ⚠ NO `.readonly()` either: it binds to nothing
    // under `Isolation::None`, and a sample that relied on that would be teaching the lie.
    let harness = Atom::template().agent(Agent::Claude).model("fake").effort(Effort::High);
    let survey = harness.create("survey").prompt("Survey the approaches. Write rlt/state/wiki/survey.md.");
    let implement = harness.create("implement").prompt("Implement the spec. Add tests alongside.");

    let cycle = rlt.pos("cycle", cycles);
    let mut attempted = 0usize;
    for c in 0..cycles {
        cycle.update(c);
        // THE CEILINGS, ENFORCED WHERE THIS DRIVER SAYS. Never called ⇒ never enforced.
        if check {
            rlt.check_limits()?;
        }

        // ── DISCOVER — the sample's bounded attempt loop, and its nested `pos` frame ──
        let attempt = rlt.pos("attempt", 2);
        for a in 0..2 {
            attempt.update(a);
            rlt.run(&survey)?;
            assert_eq!(rlt.label_path(), format!("cycle {c}/{cycles} › attempt {a}/2"));
            if rlt.evaluate(&builds).met() {
                break;
            }
            rlt.info("survey still thin — trying a different angle");
        }
        drop(attempt);

        // ── BUILD ──
        let r = rlt.run(&implement)?;
        rlt.log(&format!("implement: {} tokens, landed={:?}", r.tokens, r.landed));
        assert_eq!(r.landed, Landing::Span, "run() STAGES; only attempt() lands anything");
        assert_eq!(
            work_landed_on_main(dir),
            attempted * 2,
            "`main` is exactly where the last attempt left it — this cycle's sessions are only STAGED"
        );

        // ── HARDEN — `&&` short-circuits, and it is the only evaluator deciding in the design ──
        if !(rlt.evaluate(&tests).met() && rlt.evaluate(&load).met() && rlt.evaluate(&worked).met()) {
            rlt.ask("performance check failed — ship anyway, or keep tuning?");
            continue;
        }

        // ── SHIP ──
        if land {
            assert_eq!(rlt.attempt()?, AttemptOutcome::Kept);
            attempted += 1;
        }
    }
    Ok(attempted)
}

/// THE SAMPLE DRIVER, RUN. `examples/workflow.rs` compiles, which proves the SURFACE; this proves
/// the LOOP — two cycles of the sample's own shape against the fake agent, with every artefact the
/// pipeline is supposed to produce read back from OUTSIDE the facade (git, `state.json`,
/// `evaluations.jsonl`), never from a flag the facade set.
#[test]
fn the_sample_drivers_cycle_runs_end_to_end_and_lands_every_span() {
    let tmp = project();
    let dir = tmp.path();
    // the `rlt/` scaffold a real driver project has. `instructions()` only POINTS at this file —
    // rlt never reads its bytes — so its content is irrelevant and its existence is not.
    std::fs::create_dir_all(dir.join("rlt")).unwrap();
    std::fs::write(dir.join("rlt/RLT.md"), "# house rules\n").unwrap();

    let rlt = Relentless::open(dir)
        .unwrap()
        .limits(Limits { tokens: Some(40_000_000), cost: None, sessions: Some(400), wall_time: Some(43200.0), work_time: None })
        .on_regression(OnRegression::Annotate)
        .instructions("rlt/RLT.md");

    assert_eq!(sample_driver(&rlt, dir, 2, true, true).unwrap(), 2, "both cycles closed their span");

    // sessions really ran, and the loop published itself as it went.
    assert_eq!(rlt.sessions(), 4, "two cycles × (one survey + one implement)");
    assert!(relentless::paths::state_json(dir).exists(), "the dashboard snapshot is published");
    assert!(rlt.summary().contains("session"), "`rlt status` renders this run:\n{}", rlt.summary());
    assert!(relentless::paths::run_pid(dir).exists(), "the double-run guard is armed while the run is live");

    // the work LANDED — all of it — and no span is left open.
    assert_eq!(work_landed_on_main(dir), 4, "every attempted session is on `main`");
    assert!(rlt_branches(dir).is_empty(), "every span branch is gone: {:?}", rlt_branches(dir));
    assert!(rlt.unattempted_span().is_none(), "nothing is stranded — both spans were attempted");

    // ⚠ ONE `evaluations.jsonl` ROW PER ATTEMPT, never per atom — `evaluations::append` is the attempt's call.
    // Both attempts kept, so both rows say `merged`, which is what `landed_met` reads back next run.
    let rows = relentless::core::evaluations::rows_for(dir, "tests_pass", false);
    assert_eq!(rows.len(), 2, "one row per attempt, not one per step: {rows:?}");
    assert!(rows.iter().all(|r| r.met && r.outcome == relentless::core::evaluations::Outcome::Merged), "{rows:?}");
    // the NATIVE evaluator is in there too: a closure in the driver's own binary reaches the same
    // durable ledger a script evaluator does.
    assert_eq!(relentless::core::evaluations::rows_for(dir, "worked", true).len(), 2);
    // …and an evaluator the driver never asked for appears in NO row. Laziness is visible from the ledger.
    assert!(relentless::core::evaluations::rows_for(dir, "spec_sound", false).is_empty());

    // THE SNAPSHOT CARRIES THEM TOO, not just the ledger. Charging spend was once the whole of
    // `run_evaluator`, and `publish()` rebuilt `dash.evaluators` from an engine that a driver leaves empty —
    // so the TUI showed `(no evaluators in snapshot)`, the web BFF served `evaluators: []` and Progress read
    // `0/0 · 0%`, all while the rows above were being written. Read from the FILE, not the facade.
    let snap: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(relentless::paths::state_json(dir)).unwrap()).unwrap();
    let names: Vec<&str> =
        snap["evaluators"].as_array().expect("state.json carries an evaluators array").iter().map(|j| j["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"tests_pass"), "a SCRIPT evaluator reaches the readers: {names:?}");
    assert!(names.contains(&"worked"), "…and so does a NATIVE closure in the driver's own binary: {names:?}");
    assert!(!names.contains(&"spec_sound"), "an evaluator never asked for is never published either: {names:?}");
    // a driver declares no DoD, so `eng.tally()` is 0/0 — the scoreboard falls back to what the
    // driver actually ASKED rather than reporting a vacuous zero that reads as "nothing to do".
    assert_eq!(snap["goals_total"].as_u64().unwrap() as usize, names.len(), "{snap:#}");

    drop(rlt);
    assert!(!relentless::paths::run_pid(dir).exists(), "…and released when the run ends");

    // HOW THE LEDGER SAYS IT ENDED. `driver-returned`, never `goals-met`: a driver declares no DoD —
    // it decides it is done by RETURNING — so "goals met" printed beside `0/0` in `rlt history` read
    // as a claim about goals rather than as the absence of any. Both are exit 0; only the word differs.
    let proj: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(relentless::paths::project_json(dir)).unwrap()).unwrap();
    let last = proj["runs"].as_array().unwrap().last().unwrap();
    assert_eq!(last["end_reason"].as_str().unwrap(), "driver-returned", "{last:#}");
    assert!(last["goals_total"].as_u64().unwrap() > 0, "…and the tally is the evaluators it ASKED: {last:#}");
}

/// THE SAME DRIVER WITH ITS `attempt()` REMOVED. Nothing is lost and nothing moves — and the run's last
/// word names the branch that holds the work plus the one command that lands it.
///
/// The commit count is asserted next to the wording deliberately: a warning that fires while the
/// work is actually gone would be worse than no warning at all.
#[test]
fn the_sample_driver_without_its_attempt_strands_the_span_and_says_so() {
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap();

    assert_eq!(sample_driver(&rlt, dir, 2, true, false).unwrap(), 0, "no cycle closed a span");

    let tip = rlt_branches(dir).into_iter().find(|b| b.ends_with("session-4")).expect("the span tip");
    assert_eq!(
        rlt.unattempted_span().expect("four sessions staged, never attempted"),
        format!("⚠ 4 session(s) staged on {tip}, never attempted — main is unchanged.\n  Merge with: git merge {tip}")
    );
    assert_eq!(work_landed_on_main(dir), 0, "`main` really is unchanged");
    assert_eq!(work_on(dir, &tip), 4, "…and all four sessions really are on the branch it named");
}

/// `check_limits()` IS OPT-IN, ON THE SAMPLE'S OWN SHAPE — where the call sits at the top of the
/// cycle and `?` carries the breach out of the driver. Same driver, same ceiling, one line different.
#[test]
fn the_sample_drivers_ceiling_binds_only_because_the_cycle_checks_it() {
    // (a) the line is there: `limits.sessions: 2` ends the run at the top of cycle 2.
    let tmp = project();
    let rlt = Relentless::open(tmp.path()).unwrap().limits(Limits { sessions: Some(2), ..Limits::default() });
    let stopped = sample_driver(&rlt, tmp.path(), 2, true, true).expect_err("cycle 2 is over the ceiling");
    assert!(matches!(stopped, Fatal::Ended(RunOutcome::MaxSessions)), "got {stopped:?}");
    assert_eq!(rlt.sessions(), 2, "it landed BEFORE cycle 2 spent anything");
    assert_eq!(work_landed_on_main(tmp.path()), 2, "…and cycle 1's attempted work is still on `main`");

    // (b) the line is gone: the identical ceiling never binds.
    let tmp = project();
    let rlt = Relentless::open(tmp.path()).unwrap().limits(Limits { sessions: Some(2), ..Limits::default() });
    assert_eq!(sample_driver(&rlt, tmp.path(), 2, false, true).unwrap(), 2, "both cycles ran to their attempt");
    assert_eq!(rlt.sessions(), 4, "a driver that never checks has no ceilings");
    assert_eq!(rlt.ended(), None);
}

/// `pos` is RAII and removes ITS OWN frame — never the top one. A non-LIFO drop is legal Rust
/// (`drop(outer)` before an inner guard) and must not corrupt the label path.
#[test]
fn a_pos_frame_is_removed_by_id_not_by_popping() {
    let tmp = project();
    let rlt = Relentless::open(tmp.path()).unwrap();

    let outer = rlt.pos("cycle", 20);
    let inner = rlt.pos("attempt", 3);
    outer.update(7);
    inner.update(2);
    assert_eq!(rlt.label_path(), "cycle 7/20 › attempt 2/3");

    drop(outer); // NOT the top of the stack
    assert_eq!(rlt.label_path(), "attempt 2/3", "the wrong frame would have been popped");
    drop(inner);
    assert_eq!(rlt.label_path(), "");
}

/// …AND THE BREADCRUMB REACHES A READER. `label_path()` used to have zero callers in the entire tree
/// and `state.json` had no `pos` key, so `rlt.pos("cycle", 20)` recorded frames that nothing on earth
/// could observe — the sample documented it as "this is how `cycle 7/20` reaches the TUI" and it
/// reached nothing. Asserted from the published FILE, because that is the only thing the TUI, the
/// web BFF and `rlt status` actually read.
#[test]
fn the_pos_breadcrumb_is_published_where_the_readers_look() {
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap().limits(Limits { tokens: None, cost: None, sessions: Some(9), wall_time: None, work_time: None });

    let cycle = rlt.pos("cycle", 4);
    cycle.update(2);
    let attempt = rlt.pos("attempt", 3);
    attempt.update(1);
    // a real atom: `Relentless` boots LAZILY, so nothing is published at all until work happens.
    rlt.run(&Atom::new("worker").prompt("work")).unwrap();

    let snap: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(relentless::paths::state_json(dir)).unwrap()).unwrap();
    assert_eq!(snap["pos"].as_str().unwrap(), "cycle 2/4 › attempt 1/3", "{snap:#}");
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// PHASE 1 — durable execution
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// A marker evaluator whose tally lives OUTSIDE the repo.
///
/// ⚠ [`marker_evaluator`]'s `<name>.runs` sits in the project dir, so the fake worker's `git add -A`
/// commits it onto a session branch — and a resume that checks out base then makes the file vanish.
/// The count would read 0 for a reason that has nothing to do with fast-forwarding, which is exactly
/// the kind of false green this test exists to avoid.
fn resume_marker_evaluator(dir: &Path, name: &str, tally: &Path) -> Evaluator {
    let rel = format!("rlt/evaluators/{name}.sh");
    let p = dir.join(&rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(
        &p,
        format!("#!/bin/sh\necho ran >> '{}'\nprintf '%s\\n' '{{\"met\":true}}'\n", tally.display()),
    )
    .unwrap();
    chmod_x(&p);
    Evaluator::script(name, rel)
}

fn tally_of(p: &Path) -> usize {
    std::fs::read_to_string(p).map(|t| t.lines().count()).unwrap_or(0)
}

/// A RESUMED DRIVER FAST-FORWARDS THROUGH ITS RECORDED CALLS AND DOES NO WORK FOR THEM.
///
/// The whole trick, asserted from the outside: a driver's position is never serialized. Each
/// completed call appends one line to `calls.jsonl`, and on resume the same calls are answered from
/// the file — so the driver walks itself back to the interruption point by *running*, because
/// identical inputs produce identical branches.
///
/// Every assertion here reads something the pipeline PRODUCED — an evaluator's marker file, the session
/// counter, git — never a flag the facade set.
#[test]
fn a_resumed_driver_fast_forwards_recorded_calls_and_re_executes_the_rest() {
    let tmp = project();
    let dir = tmp.path();
    let lim = || Limits { tokens: None, cost: None, sessions: Some(50), wall_time: None, work_time: None };
    let tally = std::env::temp_dir().join(format!("rlt-resume-tally-{}", std::process::id()));
    let _ = std::fs::remove_file(&tally);

    // ── RUN 1: atom, evaluator, attempt(Kept), atom ── the last atom lands AFTER the kept attempt, so OD-12
    //    must drop it: its work is parked on a per-run span branch the ledger cannot carry.
    let sessions_run1 = {
        let rlt = Relentless::open(dir).unwrap().limits(lim());
        let j = resume_marker_evaluator(dir, "checked", &tally);
        rlt.run(&work()).unwrap();
        assert!(rlt.evaluate(&j).met());
        assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::Kept);
        rlt.run(&work()).unwrap(); // ← after the boundary
        rlt.sessions()
    };
    assert_eq!(sessions_run1, 2, "two real worker sessions ran");
    assert_eq!(tally_of(&tally), 1, "the evaluator ran once, for real");
    let landed_after_run1 = work_landed_on_main(dir);
    assert_eq!(landed_after_run1, 1, "only the pre-attempt session reached main");

    // ── RUN 2: the SAME flow, resumed.
    {
        let rlt = Relentless::open_with(dir, Opts { resume: true }).unwrap().limits(lim());
        let j = resume_marker_evaluator(dir, "checked", &tally);

        // ord 0 — recorded: no worker launches, and the session counter is RESTORED rather than
        // restarted. A resume that reset it would hand `over_iterations` the whole budget again.
        rlt.run(&work()).unwrap();
        assert_eq!(rlt.sessions(), 1, "the recorded step restored its counter, it did not re-run");

        // ord 1 — recorded: the evaluator is answered from the ledger, so its marker does NOT grow.
        assert!(rlt.evaluate(&j).met());
        assert_eq!(tally_of(&tally), 1, "a fast-forwarded evaluator must not EXECUTE");

        // …and asking a SECOND time in the same atom still costs nothing and, crucially, consumes no
        // second ordinal — memoization and the ledger have to agree on what counts as one call.
        assert!(rlt.evaluate(&j).met());
        assert_eq!(tally_of(&tally), 1);

        // ord 2 — recorded: the attempt returns its recorded outcome WITHOUT performing the merge
        // again. Re-running it would merge against a base that already has it.
        assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::Kept);

        // ord 3 — the ledger is exhausted here: the post-attempt atom was truncated by OD-12, so this
        // is REAL work again, and the counter continues from the restored value.
        rlt.run(&work()).unwrap();
        assert_eq!(rlt.sessions(), 2, "the truncated step re-executed");
    }

    // main is unchanged by the replay: the recorded attempt did not merge a second time.
    assert_eq!(work_landed_on_main(dir), landed_after_run1, "a fast-forwarded attempt must touch no ref");
}

/// A FRESH RUN MUST NOT FAST-FORWARD AGAINST A PREVIOUS RUN'S LEDGER.
///
/// Without the truncate in `open`, the second run would answer its calls with the first run's
/// results — skipping real work and reporting evaluations nobody measured this time.
#[test]
fn a_non_resume_run_starts_from_an_empty_ledger() {
    let tmp = project();
    let dir = tmp.path();
    let lim = || Limits { tokens: None, cost: None, sessions: Some(50), wall_time: None, work_time: None };

    {
        let rlt = Relentless::open(dir).unwrap().limits(lim());
        let j = marker_evaluator(dir, "fresh", true);
        rlt.run(&work()).unwrap();
        assert!(rlt.evaluate(&j).met());
        assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::Kept);
    }
    assert_eq!(runs(dir, "fresh"), 1);

    {
        let rlt = Relentless::open(dir).unwrap().limits(lim()); // NOT a resume
        let j = marker_evaluator(dir, "fresh", true);
        rlt.run(&work()).unwrap();
        assert!(rlt.evaluate(&j).met());
        assert_eq!(rlt.sessions(), 1, "a fresh run counts its OWN sessions from zero");
    }
    assert_eq!(runs(dir, "fresh"), 2, "the evaluator really ran again — nothing was fast-forwarded");
}

/// A RESUME WHOSE DRIVER HAS CHANGED IS A HARD ERROR, NEVER A WRONG ANSWER.
///
/// Ordinals alone would happily answer `rlt.evaluate(&security)` with a recorded `rlt.evaluate(&lint)`
/// evaluation, and the run would proceed on a fabricated result. The label path plus the call's own
/// name is the consistency check that makes that impossible.
#[test]
fn a_resume_that_diverges_from_the_ledger_refuses_to_guess() {
    let tmp = project();
    let dir = tmp.path();
    let lim = || Limits { tokens: None, cost: None, sessions: Some(50), wall_time: None, work_time: None };

    {
        let rlt = Relentless::open(dir).unwrap().limits(lim());
        let a = marker_evaluator(dir, "alpha", true);
        rlt.run(&work()).unwrap();
        assert!(rlt.evaluate(&a).met());
        assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::Kept);
    }

    // the resumed driver asks for a DIFFERENT evaluator at the same ordinal.
    let rlt = Relentless::open_with(dir, Opts { resume: true }).unwrap().limits(lim());
    let b = marker_evaluator(dir, "beta", true);
    rlt.run(&work()).unwrap();
    let v = rlt.evaluate(&b);
    assert!(!v.met(), "a divergent resume must not report a fabricated met");
    assert!(v.rationale().contains("DIVERGED"), "…and must say so plainly: {}", v.rationale());
    assert_eq!(runs(dir, "beta"), 0, "…without running the evaluator it could not answer");
}

/// `Relentless::open` IS INERT — it must not touch the call ledger.
///
/// Deciding the ledger means WRITING it: a resume truncates it, a fresh run clears it. That decision
/// therefore has to sit behind the double-run guard, and it did not — `open()` cleared the file
/// immediately while the guard is only reached at the first spending call. A second driver PROCESS
/// opened on a live project would wipe the RUNNING driver's ledger microseconds before being
/// rejected, and the running driver would keep appending from its current ordinal into a file whose
/// earlier records were gone. A later resume would then answer call 0 with the record of call 11.
///
/// ⚠ The guard itself compares PIDs, so it cannot fire between two `Relentless`s in one process and the
/// two-process race is not reachable from a unit test. What IS reachable is the property that fixes
/// it, and it is the sharper one anyway: **opening writes nothing.**
#[test]
fn opening_a_driver_does_not_touch_the_call_ledger() {
    let tmp = project();
    let dir = tmp.path();

    let a = Relentless::open(dir).unwrap();
    a.run(&work()).unwrap();
    assert_eq!(a.attempt().unwrap(), AttemptOutcome::Kept);
    let ledger = relentless::paths::calls_jsonl(dir);
    let before = std::fs::read_to_string(&ledger).unwrap();
    assert!(before.lines().count() >= 2, "the live run recorded its step and its attempt: {before}");

    // merely opening a second handle on the same project must change nothing on disk.
    let _b = Relentless::open(dir).unwrap();
    let after = std::fs::read_to_string(&ledger).unwrap();
    assert_eq!(after, before, "`open()` truncated a live ledger:\n--- before\n{before}\n--- after\n{after}");

    // …and the same for a RESUME handle, whose truncate is the more destructive of the two.
    let _c = Relentless::open_with(dir, Opts { resume: true }).unwrap();
    assert_eq!(std::fs::read_to_string(&ledger).unwrap(), before, "a resume `open()` truncated a live ledger");
}

/// A DRIVER'S EVALUATORS MUST BE CONFINED WHEN THE DRIVER DECLARED A CONFINING TIER.
///
/// `cfg.run_isolation()` reads `cfg.atoms`, which a DRIVER never populates — its atoms are values in
/// its own binary. So the run tier resolved to `None` on this path and every evaluator ran unconfined,
/// which is precisely the escape §2.5 exists to close: a confined worker rewrites `rlt/evaluators/*.sh`
/// in its writable cwd and rlt then executes it with no jail at all.
///
/// Real kernel, so `#[ignore]`d like its siblings:
/// `cargo test --test driver_api -- --ignored a_drivers_evaluators_are_confined --nocapture`
#[test]
#[ignore = "spawns the real OS sandbox; run by hand on a real host"]
fn a_drivers_evaluators_are_confined_when_an_atom_declared_a_tier() {
    let tmp = project();
    let dir = tmp.path();
    assert!(relentless::isolation::available(), "no OS sandbox on this host — cannot prove confinement");

    // the evaluator tries to write OUTSIDE the project. Confined, that is EPERM; unconfined it succeeds.
    // ⚠ NOT under $TMPDIR — the jail GRANTS cwd + $TMPDIR + /tmp, so a write there proves nothing.
    // The repo's own target/ is outside all three, which is what the sibling kernel tests use.
    let escape = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/rlt-driver-evaluator-escape.txt");
    let _ = std::fs::remove_file(&escape);
    let rel = "rlt/evaluators/escaper.sh";
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(
        &p,
        format!("#!/bin/sh\necho pwned > '{}' 2>/dev/null || true\nprintf '%s\\n' '{{\"met\":true}}'\n", escape.display()),
    )
    .unwrap();
    chmod_x(&p);

    let rlt = Relentless::open(dir).unwrap();
    // a SANDBOXED atom — the driver's declaration of the tier this run works at.
    rlt.run(&Atom::new("implement").model("fake").isolation(Isolation::Sandbox).prompt("go")).unwrap();
    assert!(rlt.evaluate(&Evaluator::script("escaper", rel)).met(), "the evaluator still runs and returns its evaluation");

    let escaped = escape.exists();
    let _ = std::fs::remove_file(&escape);
    assert!(!escaped, "the driver's evaluator ESCAPED — it wrote {}", escape.display());
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// HiL — the human-in-the-loop calls (`internal/HUMAN_LOOP.md`)
//
// The load-bearing property is that a `gate_*` call **blocks until a human answers**, with no
// timeout and no way for the run to walk past the question. That is only safe because the wait is
// interruptible and because `work_time` does not count it — both asserted here.
// ═════════════════════════════════════════════════════════════════════════════════════════════

/// Answer an ask from "outside", the way an operator does: queue it on the bus. Runs on another
/// thread because the call under test is, correctly, blocking.
fn answer_from_outside(dir: &Path, want_case: &str, value: &str) -> std::thread::JoinHandle<String> {
    let dir = dir.to_path_buf();
    let want_case = want_case.to_string();
    let value = value.to_string();
    std::thread::spawn(move || {
        // Wait for the ask to appear rather than sleeping a fixed time: the driver has to boot the
        // run first, and a fixed sleep would either be flaky or slow.
        let a = common::wait_open_ask(&dir);
        let id = a.id.clone();
        assert_eq!(
            match a.case {
                relentless::core::asks::AskCase::Bool => "bool",
                relentless::core::asks::AskCase::Choose => "choose",
                relentless::core::asks::AskCase::Input => "input",
            },
            want_case
        );
        // Straight to the ledger, which is what `rlt answer` and `POST /api/answer` both
        // do. An answer is a durable fact, not a bus message — the driver's wait loop polls
        // the ledger, so there is nothing for a queue to carry.
        relentless::core::asks::answer(&dir, &id, &value, "test", relentless::util::now_epoch()).unwrap();
        id
    })
}

/// The round trip: each call blocks, the answer arrives on the bus, the call returns the VALUE —
/// not a doorbell. Returning the value is the whole difference from the old `block()`.
#[test]
fn a_gate_call_blocks_until_an_answer_arrives_on_the_bus_and_returns_it() {
    let tmp = project();
    let _rlt = Relentless::open(tmp.path()).unwrap().enter();

    let h = answer_from_outside(tmp.path(), "bool", "yes");
    assert!(gate("ship it?").run().is_ok(), "an answered `yes` meets the gate");
    let id = h.join().unwrap();

    // The ledger is the audit trail: who was asked what, and what came back.
    let a = relentless::core::asks::get(tmp.path(), &id).unwrap();
    assert_eq!(a.question, "ship it?");
    assert_eq!(a.answer.as_deref(), Some("yes"));
    assert_eq!(a.by.as_deref(), Some("test"), "the answerer is recorded, not just the answer");
    assert!(!a.is_open(), "an answered ask stops being open");

    let h = answer_from_outside(tmp.path(), "choose", "sqlite");
    assert_eq!(gate("which store?").choose(&["postgres", "sqlite"]).unwrap(), 1);
    h.join().unwrap();

    let h = answer_from_outside(tmp.path(), "input", "db-prod-eu1");
    assert_eq!(gate("which instance?").input().unwrap(), "db-prod-eu1");
    h.join().unwrap();
}

/// A `no` is a legitimate answer, not an error of the run: the run ends blocked, saying which question was answered no.
#[test]
fn a_denial_blocks_the_run_rather_than_failing_it() {
    let tmp = project();
    let _rlt = Relentless::open(tmp.path()).unwrap().enter();
    let h = answer_from_outside(tmp.path(), "bool", "no");
    assert!(matches!(gate("deploy to prod?").run(), Err(Fatal::Blocked(why)) if why.contains("deploy to prod?")));
    h.join().unwrap();
}

/// `rlt stop` interrupts a wait — the reason no timeout is needed. Verified on the wire by hand
/// first; this is that check, automated, so it cannot silently regress.
#[test]
fn a_blocked_gate_call_is_interruptible_by_rlt_stop() {
    let tmp = project();
    let dir = tmp.path().to_path_buf();
    let stopper = std::thread::spawn(move || {
        common::wait_open_ask(&dir);
        relentless::bus::queue_command(&dir, &relentless::bus::Command::Stop { reason: "test".into() }).unwrap();
    });

    let _rlt = Relentless::open(tmp.path()).unwrap().enter();
    let err = gate("will anyone answer this?").run().unwrap_err();
    stopper.join().unwrap();

    assert!(
        matches!(err, Fatal::Ended(RunOutcome::Stopped)),
        "a stop during a wait must end the run, not be swallowed: got {err:?}"
    );
    // ⚠ And it must be distinguishable from success at the process level — an operator stop used to
    // share exit 0 with a met goal.
    assert_eq!(err.exit_code(), 5, "a stopped run is not a successful one");
    assert!(
        relentless::core::asks::open(tmp.path()).len() == 1,
        "the ask stays OPEN — nobody answered it, and pretending otherwise would fake a decision"
    );
}

/// An out-of-range choice never reaches the driver. The options are recorded WITH the ask, so the
/// boundary can refuse — that closed answer set is the whole reason `choose` exists next to
/// `input`.
#[test]
fn an_answer_off_the_recorded_option_list_is_refused_and_the_ask_stays_open() {
    let tmp = project();
    let dir = tmp.path();
    relentless::core::asks::append(
        dir,
        &relentless::core::asks::Row::Open {
            id: "z1".into(),
            case: relentless::core::asks::AskCase::Choose,
            question: "which store?".into(),
            options: Some(vec!["postgres".into(), "sqlite".into()]),
            origin: relentless::core::asks::Origin::Driver,
            session: 1,
            step: None,
            ts: 100,
        },
    )
    .unwrap();

    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rlt"))
            .args(["--dir", dir.to_str().unwrap()])
            .args(args)
            .env("PATH", format!("{}:{}", ENV.join("bin").display(), std::env::var("PATH").unwrap()))
            .output_bounded()
            .unwrap()
    };

    let out = run(&["answer", "z1", "mysql"]);
    assert!(!out.status.success(), "an unlisted answer must be refused");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("postgres") && err.contains("sqlite"), "it re-prints the options: {err}");
    assert!(relentless::core::asks::get(dir, "z1").unwrap().is_open(), "a refused answer is not recorded");

    // A 1-based number is accepted too — an operator answering from a phone should not have to
    // retype an exact option string.
    assert!(run(&["answer", "z1", "2"]).status.success());
    // The LEDGER carries the resolved option, not the number the operator typed — and the bus
    // carries nothing at all, because an answer is a durable fact rather than a steering message.
    let queued = std::fs::read_to_string(relentless::paths::asks_jsonl(dir)).unwrap();
    // A MISSING inbox is the strongest form of the assertion: answering never even opened the bus.
    let queued_files = std::fs::read_dir(relentless::paths::bus_dir(dir).join("in"))
        .map(|rd| rd.flatten().count())
        .unwrap_or(0);
    assert_eq!(queued_files, 0, "answering must not queue a bus command");
    assert!(queued.contains("sqlite"), "the number resolves to the option: {queued}");

    // And a second answer is refused rather than silently overwriting a decision already acted on.
    let out = run(&["answer", "z1", "postgres"]);
    assert!(!out.status.success(), "the first answer wins");
    assert!(String::from_utf8_lossy(&out.stderr).contains("already answered"));
}

/// The worker's front-end RECORDS AND EXITS. It must not wait, and it must not be able to write the
/// private ledger directly — only rlt promotes a request into an ask.
#[test]
fn the_workers_gate_command_records_a_request_and_returns_immediately() {
    let tmp = project();
    let dir = tmp.path();

    let out = Command::new(env!("CARGO_BIN_EXE_rlt"))
        .args(["--dir", dir.to_str().unwrap(), "gate", "bool", "Is the firewall open?"])
        .output_bounded()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("Do NOT wait"), "the worker must be told to end its session: {said}");

    // Request in the WORKER's directory; nothing in the rlt-owned ledger yet.
    assert_eq!(std::fs::read_dir(relentless::paths::worker_asks_dir(dir)).unwrap().count(), 1);
    assert!(relentless::core::asks::all(dir).is_empty(), "a request is not yet an ask");

    // Promotion is rlt's: it mints the id, so a worker cannot choose one that collides with a real
    // ask and answer it.
    let minted = relentless::core::asks::promote_worker_requests(dir, 7, 500);
    assert_eq!(minted.len(), 1);
    assert_eq!(minted[0].question, "Is the firewall open?");
    assert!(matches!(minted[0].origin, relentless::core::asks::Origin::Worker));
    assert_eq!(minted[0].session, 7);

    // Consumed exactly once — a second boundary must not re-ask the same question.
    assert!(relentless::core::asks::promote_worker_requests(dir, 8, 600).is_empty());
    assert_eq!(relentless::core::asks::all(dir).len(), 1);
}

/// A backstop that ends a wait nobody is going to answer.
///
/// Every test below blocks on purpose, so a bug that stops answers arriving would HANG the suite —
/// which is a far worse failure mode than a red test. This turns any such hang into
/// `Fatal::Ended(Stopped)` and a legible assertion.
fn stop_after(dir: &Path, secs: u64) -> std::thread::JoinHandle<()> {
    let dir = dir.to_path_buf();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(secs));
        let _ = relentless::bus::queue_command(&dir, &relentless::bus::Command::Stop { reason: "watchdog".into() });
    })
}

/// A resumed run must not ask a human the same question twice: the recorded answer replays.
///
/// ⚠ The `run()` + `attempt()` is REQUIRED, not scenery. `truncate_to_base` drops every record after
/// the last attempt that KEPT, so an ask with no kept attempt behind it is dropped on resume and asked
/// again — the documented cost in `docs/RUST_API.md`, and the reason `internal/HUMAN_LOOP.md` §4.7
/// says to attempt before a `gate_*` call whose answer you cannot afford to lose. This test pins the
/// capability that DOES exist; the first draft of it asserted the opposite and hung.
#[test]
fn a_resumed_run_replays_an_answer_recorded_before_a_kept_attempt() {
    let tmp = project();

    {
        let rlt = Relentless::open(tmp.path()).unwrap().enter();
        let h = answer_from_outside(tmp.path(), "input", "eu-west-1");
        assert_eq!(gate("which region?").input().unwrap(), "eu-west-1");
        h.join().unwrap();
        // Land a span so the ask is BEHIND a kept attempt and survives truncation.
        rlt.run(&work()).unwrap();
        assert!(matches!(rlt.attempt().unwrap(), AttemptOutcome::Kept), "the ask needs a kept attempt behind it");
    }

    // Nothing answers this time. Without replay the call would block until the watchdog stops the
    // run, and the assertion below names exactly that.
    let watchdog = stop_after(tmp.path(), 45);
    let _resumed = Relentless::open_with(tmp.path(), Opts { resume: true }).unwrap().enter();
    let got = gate("which region?").input();
    assert_eq!(
        got.as_deref().ok(),
        Some("eu-west-1"),
        "the recorded answer must replay; a human is not asked twice (got {got:?})"
    );
    drop(watchdog);
}

/// `open_asks()` is how a driver sees a question the WORKER asked — it never learns that id
/// otherwise, because `rlt gate` mints it in another process.
#[test]
fn a_driver_can_see_the_asks_its_worker_opened() {
    let tmp = project();
    let dir = tmp.path();
    relentless::core::asks::write_worker_request(
        dir,
        &relentless::core::asks::WorkerRequest {
            case: relentless::core::asks::AskCase::Input,
            question: "which licence key?".into(),
            options: None,
            ts: 1,
        },
    )
    .unwrap();
    relentless::core::asks::promote_worker_requests(dir, 3, 100);

    let rlt = Relentless::open(dir).unwrap();
    let seen = rlt.open_asks();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].question, "which licence key?");
    assert!(matches!(seen[0].origin, relentless::core::asks::Origin::Worker));
}

/// An indefinite block is only survivable because the waiting does not count against an EFFORT
/// ceiling. This asserts the banking actually happens — the ledger, not a flag.
#[test]
fn time_spent_blocked_is_banked_as_human_wait_not_as_work() {
    let tmp = project();
    let _rlt = Relentless::open(tmp.path()).unwrap().enter();

    // Answer only after the wait has had to poll at least once, so a chunk of wait is banked.
    let dir = tmp.path().to_path_buf();
    let h = std::thread::spawn(move || {
        let a = common::wait_open_ask(&dir);
        std::thread::sleep(std::time::Duration::from_millis(5_200));
        relentless::core::asks::answer(&dir, &a.id, "yes", "test", relentless::util::now_epoch()).unwrap();
    });
    assert!(gate("waiting on purpose?").run().is_ok());
    h.join().unwrap();

    let clock = relentless::core::clock::Clock::open(tmp.path(), 0, false);
    assert!(
        clock.human_wait_secs >= 5.0,
        "the wait must be banked as human time (got {}s) — otherwise `work_time` charges the run \
         for a person's thinking",
        clock.human_wait_secs
    );
}

// ── the run report (A-1) ─────────────────────────────────────────────────────────────────────

fn read_report(dir: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(relentless::paths::report_json(dir)).unwrap()).unwrap()
}

/// A driver run leaves the same `report.json` `rlt run` does, written when the `Relentless` drops; and the exit of
/// `#[relentless::main]` corrects it to `error` when the program returns one, which `Drop` cannot see.
#[test]
fn a_driver_run_leaves_a_report_and_the_exit_corrects_an_err() {
    let tmp = project();
    let dir = tmp.path();
    {
        let rlt = Relentless::open(dir).unwrap();
        rlt.run(&work()).unwrap();
        assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::Kept);
        rlt.run(&work()).unwrap(); // staged, never attempted
    }
    let r = read_report(dir);
    assert_eq!((r["outcome"].as_str(), r["exit_code"].as_u64()), (Some("done"), Some(0)));
    assert_eq!(r["sessions"]["total"], 2);
    assert_eq!(r["sessions"]["merged"], 1);
    assert_eq!(r["sessions"]["staged_unmerged"], 1);
    assert!(r["result"]["staged_branch"].is_string(), "the unattempted span is named: {r}");
    let first = r["run_id"].clone();

    let code = relentless::driver::current::exit((|| -> Outcome {
        let rlt = Relentless::open(dir)?;
        rlt.run(&work())?;
        Err(Fatal::Other(anyhow::anyhow!("driver bug")))
    })());
    assert_eq!(code, std::process::ExitCode::from(1));
    let r = read_report(dir);
    assert_ne!(r["run_id"], first, "a fresh run, a fresh report");
    assert_eq!((r["outcome"].as_str(), r["exit_code"].as_u64()), (Some("error"), Some(1)));
    assert!(r["error"].as_str().unwrap().contains("driver bug"), "{r}");
    assert_eq!(r["sessions"]["total"], 1, "the rest of what the run recorded is kept");
}

/// Evidence on the DRIVER path: a native evaluator writes `bench.json` into its scratch and cites it;
/// the copy is kept the moment it is verified — under the session it was verified in — and named on the
/// ledger row the attempt writes, however much later that attempt is.
#[test]
fn a_driver_evaluator_evidence_is_kept_when_verified_and_named_at_the_attempt() {
    let tmp = project();
    let dir = tmp.path();
    let bench = Evaluator::native("bench", |c| {
        std::fs::write(c.scratch().join("bench.json"), "{\"p99\":12}").unwrap();
        Evaluation::binary(true).with_evidence(["bench.json"])
    });
    let rlt = Relentless::open(dir).unwrap();
    rlt.run(&work()).unwrap();
    assert!(rlt.evaluate(&bench).met());
    rlt.run(&work()).unwrap();
    assert_eq!(rlt.attempt().unwrap(), AttemptOutcome::Kept);
    drop(rlt);

    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(relentless::paths::report_json(dir)).unwrap()).unwrap();
    let ev_dir = PathBuf::from(report["paths"]["evidence_dir"].as_str().expect("evidence was kept"));
    assert_eq!(std::fs::read_to_string(ev_dir.join("1/bench/bench.json")).unwrap(), "{\"p99\":12}");
    let ledger = std::fs::read_to_string(relentless::paths::evaluations_jsonl(dir)).unwrap();
    let row: serde_json::Value = serde_json::from_str(ledger.lines().last().unwrap()).unwrap();
    let saved = row["evidence_saved"][0].as_str().unwrap();
    assert!(saved.starts_with("rlt/private/evidence/run-") && saved.ends_with("/1/bench/bench.json"), "{saved}");
    assert_eq!(row["session"], 2, "the row is the attempt's, the copy the verifying session's");
}

/// `Atom::prompt_file` on the driver path: the file's text reaches the brief and its hash the prompt
/// ledger; an atom carrying both forms, or a file that does not exist, is refused before it runs.
#[test]
fn a_driver_atom_prompt_file_is_read_hashed_and_checked() {
    let tmp = project();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("rlt/steps")).unwrap();
    std::fs::write(dir.join("rlt/steps/impl.md"), "Implement the parser from the file.\n").unwrap();
    let rlt = Relentless::open(dir).unwrap();

    let mut both = Atom::new("implement").model("fake").prompt_file("steps/impl.md");
    both.prompt = Some("inline too".into());
    let err = rlt.run(&both).unwrap_err().to_string();
    assert!(err.contains("are alternatives"), "{err}");
    let missing = Atom::new("implement").model("fake").prompt_file("steps/gone.md");
    assert!(rlt.run(&missing).unwrap_err().to_string().contains("cannot read"));

    rlt.run(&Atom::new("implement").model("fake").prompt_file("steps/impl.md")).unwrap();
    let brief = std::fs::read_to_string(relentless::paths::instructions_md(dir)).unwrap();
    assert!(brief.contains("Implement the parser from the file."), "{brief}");
    let rows = relentless::core::prompts::read_ledger(dir);
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].session, rows[0].step.as_str()), (1, "implement"));
}

/// `finish_with`: the driver's own stop condition lands where `rlt run` puts the `abort_if` term
/// that fired — the report's `stop_reason` and the run ledger's end reason, worded identically.
#[test]
fn finish_with_names_the_drivers_stop_condition_in_the_report_and_the_ledger() {
    let tmp = project();
    let dir = tmp.path();
    {
        let rlt = Relentless::open(dir).unwrap();
        rlt.run(&work()).unwrap();
        rlt.finish_with(RunOutcome::Halt, "rollbacks >= 2");
        assert!(matches!(rlt.run(&work()), Err(Fatal::Ended(RunOutcome::Halt))), "the latch holds");
    }
    let r = read_report(dir);
    assert_eq!((r["outcome"].as_str(), r["exit_code"].as_u64()), (Some("aborted"), Some(3)));
    assert_eq!(r["stop_reason"], "ABORT: rollbacks >= 2");
    let runs = relentless::project::Project::load(dir).runs;
    assert_eq!(runs.last().unwrap().end_reason, "abort:rollbacks >= 2");
}

/// `Atom::role_prompt_file` on the driver path: the role text reaches the brief and its hash the
/// prompt ledger, beside the task prompt's.
#[test]
fn a_driver_atom_role_prompt_file_reaches_the_brief() {
    let tmp = project();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("rlt/roles")).unwrap();
    std::fs::write(dir.join("rlt/roles/tester.md"), "You are the tester of this parser.\n").unwrap();
    let rlt = Relentless::open(dir).unwrap();
    rlt.run(&work().role_prompt_file("roles/tester.md")).unwrap();
    let brief = std::fs::read_to_string(relentless::paths::instructions_md(dir)).unwrap();
    assert!(brief.contains("You are the tester of this parser."), "{brief}");
    let rows = relentless::core::prompts::read_ledger(dir);
    assert_eq!(rows.len(), 1);
}

/// `Atom::memory(false)` (A-24): the session's brief names no forward state, no wiki and no memory,
/// and no memory fold runs after it; the next atom with memory on gets all of it as before.
#[test]
fn a_driver_atom_without_memory_gets_no_state_wiki_or_fold() {
    let tmp = project();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("rlt/state/wiki")).unwrap();
    std::fs::write(dir.join("rlt/state/STATE.md"), "advice from before\n").unwrap();
    std::fs::write(dir.join("rlt/state/wiki/index.md"), "# Concepts\n").unwrap();
    let log = dir.join("rlt/private/LOG.md");
    let rlt = Relentless::open(dir).unwrap();

    rlt.run(&work().memory(false)).unwrap();
    let brief = std::fs::read_to_string(relentless::paths::instructions_md(dir)).unwrap();
    assert!(!brief.contains("STATE.md") && !brief.contains("wiki/"), "{brief}");
    assert!(brief.contains("keeps no working memory"), "{brief}");
    assert!(!log.exists(), "no memory fold after a step without memory");
    assert_eq!(std::fs::read_to_string(dir.join("rlt/state/STATE.md")).unwrap(), "advice from before\n");

    rlt.run(&work()).unwrap();
    let brief = std::fs::read_to_string(relentless::paths::instructions_md(dir)).unwrap();
    assert!(brief.contains("rlt/state/STATE.md") && brief.contains("wiki/index.md"), "{brief}");
    assert!(log.exists(), "the memory fold runs again");
}

/// `Relentless::memory(false)` is the run's default; an atom's own `memory(true)` wins over it.
#[test]
fn the_runs_memory_default_yields_to_the_atoms_own() {
    let tmp = project();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("rlt/state")).unwrap();
    std::fs::write(dir.join("rlt/state/STATE.md"), "advice\n").unwrap();
    let rlt = Relentless::open(dir).unwrap().memory(false);
    rlt.run(&work()).unwrap();
    assert!(!std::fs::read_to_string(relentless::paths::instructions_md(dir)).unwrap().contains("STATE.md"));
    rlt.run(&work().memory(true)).unwrap();
    assert!(std::fs::read_to_string(relentless::paths::instructions_md(dir)).unwrap().contains("rlt/state/STATE.md"));
}

/// A-25: an rubric evaluator with its own agent, model and effort asks that agent — here Codex, while the
/// run's ruler is Claude — and its review comes back as the evaluation.
#[test]
fn an_llm_evaluator_asks_its_own_agent_with_its_model_and_effort() {
    let tmp = project();
    let dir = tmp.path();
    std::fs::create_dir_all(dir.join("rlt/evaluators")).unwrap();
    std::fs::write(dir.join("rlt/evaluators/review.md"), "Review the work; list every point to fix.\n").unwrap();
    let rlt = Relentless::open(dir).unwrap();
    rlt.run(&work()).unwrap();
    let review = Evaluator::rubric("review", "rlt/evaluators/review.md").agent(Agent::Codex).model("m-review").effort(Effort::Low);
    let evaluation = rlt.evaluate(&review);
    assert!(!evaluation.met());
    assert_eq!(evaluation.rationale(), "fix A; fix B");
    let args: Vec<String> = std::fs::read_to_string(dir.join("codex.args")).unwrap().lines().map(String::from).collect();
    assert!(args.windows(2).any(|w| w[0] == "--model" && w[1] == "m-review"), "{args:?}");
    assert!(args.iter().any(|a| a == "model_reasoning_effort=low"), "{args:?}");
}

/// The worker's argv across the run's sessions, one argument per line (the fake `claude` appends).
fn worker_args(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(".git/rlt-worker.args")).unwrap_or_default()
}

/// A-33: an atom reports its agent session; a later atom resumes or forks it, on the same agent only.
#[test]
fn an_atom_resumes_or_forks_an_earlier_atoms_agent_session() {
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap().limits(Limits { sessions: Some(9), ..Limits::default() });
    let first = rlt.run(&work()).unwrap();
    let session = first.agent_session.clone().expect("the fake claude reports its session");
    assert_eq!(session.agent, "claude");
    assert!(session.id.starts_with("fake-"), "got {}", session.id);
    assert!(!worker_args(dir).contains("--resume"), "the first step starts fresh");

    rlt.run(&work().resume(&session)).unwrap();
    let args = worker_args(dir);
    assert!(args.contains(&format!("--resume\n{}\n", session.id)), "{args}");
    assert!(!args.contains("--fork-session"), "a resume appends to the session");

    rlt.run(&work().fork(&session)).unwrap();
    assert!(worker_args(dir).contains("--fork-session"));

    // a session another agent ran is not this agent's to continue
    std::fs::remove_file(dir.join(".git/rlt-worker.args")).unwrap();
    let foreign = AgentSession { agent: "codex".into(), id: "t-1".into() };
    rlt.run(&work().resume(&foreign)).unwrap();
    assert!(!worker_args(dir).contains("--resume"), "a foreign session starts fresh");
}

/// A-33: a session the agent no longer has fails before any work, and the atom starts fresh.
#[test]
fn a_session_the_agent_no_longer_has_starts_the_atom_fresh() {
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap().limits(Limits { sessions: Some(9), ..Limits::default() });
    let gone = AgentSession { agent: "claude".into(), id: "gone".into() };
    let outcome = rlt.run(&work().resume(&gone)).unwrap();
    assert_eq!(outcome.exit, 0, "the fresh session ran");
    assert!(outcome.agent_session.is_some_and(|s| s.id != "gone"));
    assert_eq!(std::fs::read_to_string(dir.join("work.log")).unwrap().lines().count(), 1);
}

/// A-33: `Relentless::user_settings(false)` starts Claude workers with the project's settings only.
#[test]
fn a_run_without_user_settings_starts_workers_on_the_projects_settings_only() {
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap().limits(Limits { sessions: Some(9), ..Limits::default() });
    rlt.run(&work()).unwrap();
    assert!(!worker_args(dir).contains("--setting-sources"), "on by default: the operator's settings load");
    drop(rlt);
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap().limits(Limits { sessions: Some(9), ..Limits::default() }).user_settings(false);
    rlt.run(&work()).unwrap();
    assert!(worker_args(dir).contains("--setting-sources\nproject,local\n"), "{}", worker_args(dir));
}

/// An atom's tools reach its Claude worker as one `--tools` list; an atom that names none gets every tool.
#[test]
fn an_atoms_tools_limit_its_worker() {
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap().limits(Limits { sessions: Some(9), ..Limits::default() });
    rlt.run(&work()).unwrap();
    assert!(!worker_args(dir).contains("--tools"), "every tool by default");
    rlt.run(&work().tools(["Bash", "Read"])).unwrap();
    assert!(worker_args(dir).contains("--tools\nBash,Read\n"), "{}", worker_args(dir));
}

/// A-34: the run's system prompt reaches every worker's agent as its own flag, not in the brief; none by default.
#[test]
fn a_system_prompt_reaches_the_worker_as_its_own_flag() {
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap().limits(Limits { sessions: Some(9), ..Limits::default() });
    rlt.run(&work()).unwrap();
    assert!(!worker_args(dir).contains("--append-system-prompt"), "none by default");
    drop(rlt);
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap().limits(Limits { sessions: Some(9), ..Limits::default() })
        .system_prompt("End with one line.");
    rlt.run(&work()).unwrap();
    assert!(worker_args(dir).contains("--append-system-prompt\nEnd with one line.\n"), "{}", worker_args(dir));
}

/// One thread works on an instance at a time: a second one meeting it busy panics and says to use lanes, where two sessions
/// would otherwise write into one worktree.
#[test]
fn a_second_thread_on_a_busy_instance_panics_and_says_to_use_lanes() {
    let tmp = project();
    let rlt = Relentless::open(tmp.path()).unwrap().limits(Limits { sessions: Some(9), ..Limits::default() });
    let (up, started) = std::sync::mpsc::channel::<()>();
    let up = std::sync::Mutex::new(up);
    let slow = Evaluator::native("slow", move |_| {
        up.lock().unwrap().send(()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(700));
        Evaluation::binary(true)
    });
    std::thread::scope(|s| {
        let first = s.spawn(|| rlt.evaluate(&slow).met());
        started.recv().unwrap();
        let second = s.spawn(|| rlt.info("a second thread")).join().unwrap_err();
        let said = second.downcast_ref::<String>().cloned().or_else(|| second.downcast_ref::<&str>().map(|m| m.to_string())).unwrap();
        assert!(said.contains("busy on another thread") && said.contains("lanes (`par`)"), "{said}");
        assert!(first.join().unwrap(), "the first thread's call is not disturbed");
    });
}

/// An instance carries its variables to whichever thread calls it: a lane's instance is built on one thread and runs on another.
#[test]
fn the_variables_of_an_instance_reach_the_thread_that_calls_it() {
    let tmp = project();
    let rlt = Relentless::open(tmp.path()).unwrap().vars([("who", "world")]);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let into = seen.clone();
    let probe = Evaluator::native("probe", move |_| {
        *into.lock().unwrap() = relentless::core::vars::apply("hello {{ who }}").unwrap_or_default();
        Evaluation::binary(true)
    });
    std::thread::scope(|s| {
        s.spawn(|| {
            assert!(rlt.evaluate(&probe).met());
            // and the thread has what it had before the call
            assert_eq!(relentless::core::vars::apply("hello {{ who }}").unwrap(), "hello {{ who }}");
        })
        .join()
        .unwrap();
    });
    assert_eq!(*seen.lock().unwrap(), "hello world");
}

/// A `pause` that comes with its `resume` in one batch of the bus is not waited out: the run goes on (it used to wait for a
/// `resume` that had been drained with it, for ever).
#[test]
fn a_pause_with_its_resume_in_one_batch_does_not_wait() {
    let tmp = project();
    let dir = tmp.path();
    let rlt = Relentless::open(dir).unwrap().limits(Limits { sessions: Some(9), ..Limits::default() });
    rlt.check_limits().unwrap();
    for cmd in [relentless::bus::Command::Pause, relentless::bus::Command::Resume] {
        relentless::bus::queue_command(dir, &cmd).unwrap();
    }
    let started = std::time::Instant::now();
    rlt.check_limits().unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(8), "did not wait for a resume: {:?}", started.elapsed());
}

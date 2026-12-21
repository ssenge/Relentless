//! `Workflow::run`, the executor of a term, against a real project (a git repository) and a fake agent: the order
//! of a `seq`, a guarded choice (`when`/`otherwise`), `until` (asked first, stops when met, keeps to its `max`), `choice` (the first try
//! that is met is kept, the others rolled back), `attempt` (rolled back when its `keep_if` does not hold), `par` (lanes
//! joined), every atom an attempt of its own, and an abort that ends the whole term as an `Err`.

mod common;

use relentless::prelude::*;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

/// A `bin/` with the fake `claude` (a worker session writes and commits `worker-<pid>.txt`) and a throwaway `HOME`.
static ENV: LazyLock<PathBuf> = LazyLock::new(|| {
    let root = std::env::temp_dir().join(format!("rlt-algebra-env-{}", std::process::id()));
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
  echo "session $$" > "worker-$$.txt"
  git add -A >/dev/null 2>&1
  git commit -qm "worker: did work" >/dev/null 2>&1
fi
printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"result":"done","session_id":"fake-'$$'","usage":{"output_tokens":1},"total_cost_usd":0.01}'
"#,
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
    std::env::set_var("HOME", &home);
    root
});

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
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
    // the marks' log is ignored: an unmet mark's line stays where an unmet atom's other changes are taken back
    std::fs::write(d.path().join(".gitignore"), "log.txt\n").unwrap();
    git(d.path(), &["add", "-A"]);
    git(d.path(), &["commit", "-qm", "base"]);
    d
}

/// The run on `dir`, current on this thread, with two evaluators a condition can name: `yes` (met) and `no` (not met).
fn open(dir: &Path) -> Current {
    Relentless::open(dir).unwrap().evaluators([
        Evaluator::native("yes", |_| Evaluation::binary(true)),
        Evaluator::native("no", |_| Evaluation::binary(false)),
    ]).enter()
}

/// Whether `w` was met; an ending other than unmet fails the test.
fn met(w: &Workflow) -> bool {
    match w.run() {
        Ok(()) => true,
        Err(Fatal::Unmet(_)) => false,
        Err(e) => panic!("{e}"),
    }
}

/// One worker session named `name`.
fn work(name: &str) -> Workflow {
    task("do a chunk").id(name).worker(Role::agent("claude").model("fake"))
}

/// The workers' files on `main`.
fn on_main(dir: &Path) -> usize {
    git(dir, &["ls-tree", "--name-only", "main"]).lines().filter(|f| f.starts_with("worker-")).count()
}

/// A script atom that logs `name` to `log.txt` and is met (or not).
fn mark(name: &str, met: bool) -> Workflow {
    script(&format!("echo {name} >> log.txt{}", if met { "" } else { " && exit 1" })).id(name)
}

/// What the marks logged, in order.
fn log(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("log.txt")).unwrap_or_default().lines().map(String::from).collect()
}

#[test]
fn a_seq_runs_in_order_and_its_first_unmet_item_ends_it() {
    let d = project();
    let _rlt = open(d.path());
    assert!(met(&(mark("a", true) >> mark("b", true) >> mark("c", true))));
    assert!(!met(&seq([mark("d", true), mark("e", false), mark("f", true)])));
    assert_eq!(log(d.path()), ["a", "b", "c", "d", "e"]);
}

#[test]
fn when_runs_its_body_or_its_otherwise_by_the_condition() {
    let d = project();
    let _rlt = open(d.path());
    assert!(met(&when(evaluator("yes"), mark("then", true)).otherwise(mark("else", true))));
    assert!(met(&when(evaluator("no"), mark("then", true)).otherwise(mark("else", true))));
    assert!(met(&when(evaluator("no") & evaluator("yes"), mark("never", false))), "no body to run is met");
    assert_eq!(log(d.path()), ["then", "else"]);
}

/// `until` repeats while its condition does not hold: three runs make `done` met; a `max` of two stops short.
#[test]
fn until_stops_when_its_condition_holds_and_keeps_to_its_max() {
    let d = project();
    let dir = d.path().to_path_buf();
    let done = Evaluator::native("done", move |_| Evaluation::binary(log(&dir).len() >= 3));
    let _rlt = Relentless::open(d.path()).unwrap().evaluators([done]).enter();
    assert!(!met(&mark("count", true).until(evaluator("done")).max(2)));
    assert_eq!(log(d.path()).len(), 2);
    assert!(met(&mark("count", true).until(evaluator("done")).max(5)));
    assert_eq!(log(d.path()).len(), 3, "it stops as soon as the condition holds");
}

/// `until(c, A) = (¬c·A)*·c`: a condition that holds already runs `A` never; one that holds after k runs runs it k times;
/// one that never holds runs it exactly `max` times, and the `until` is unmet.
#[test]
fn until_asks_its_condition_first_and_runs_its_body_at_most_max_times() {
    let d = project();
    let dir = d.path().to_path_buf();
    let two = Evaluator::native("two", move |_| Evaluation::binary(log(&dir).len() >= 2));
    let _rlt = Relentless::open(d.path()).unwrap().evaluators([
        Evaluator::native("yes", |_| Evaluation::binary(true)),
        Evaluator::native("no", |_| Evaluation::binary(false)),
        two,
    ]).enter();
    assert!(met(&mark("never", true).until(evaluator("yes")).max(3)));
    assert!(log(d.path()).is_empty(), "a condition that holds first: the body does not run");
    assert!(met(&mark("k", true).until(evaluator("two")).max(5)));
    assert_eq!(log(d.path()), ["k", "k"], "met after two runs: two runs");
    assert!(!met(&mark("max", true).until(evaluator("no")).max(3)));
    assert_eq!(log(d.path()), ["k", "k", "max", "max", "max"], "never met: exactly `max` runs, then unmet");
}

/// A choice keeps its first try that is met: the try before it (its postcondition unmet) is rolled back.
#[test]
fn a_choice_keeps_the_first_passing_try_and_rolls_back_the_others() {
    let d = project();
    let rlt = open(d.path());
    let w = work("first").postcondition("no") | work("second").postcondition("yes") | work("third");
    assert!(met(&w));
    assert_eq!(on_main(d.path()), 1, "only the second try's work landed");
    assert_eq!(rlt.attempt_state().rollbacks, 1, "the first try was rolled back");
}

#[test]
fn an_attempt_whose_keep_if_does_not_hold_is_rolled_back() {
    let d = project();
    let _rlt = open(d.path());
    assert!(!met(&attempt(work("try")).keep_if(evaluator("no"))));
    assert_eq!(on_main(d.path()), 0);
    assert!(met(&attempt(work("keep"))));
    assert_eq!(on_main(d.path()), 1);
}

/// An atom alone is an attempt of its own: met, its work is kept; not met, it is rolled back.
#[test]
fn every_atom_is_an_attempt_of_its_own() {
    let d = project();
    let rlt = open(d.path());
    assert!(!met(&work("unmet").postcondition("no")));
    assert_eq!(on_main(d.path()), 0, "the unmet atom's work was rolled back");
    assert!(met(&work("met")));
    assert_eq!(on_main(d.path()), 1, "the met atom's work was kept");
    assert!(rlt.unattempted_span().is_none(), "nothing is left staged");
}

#[test]
fn par_runs_its_items_in_forks_and_merges_them_in_order() {
    let d = project();
    let _rlt = open(d.path());
    assert!(met(&par([work("a"), work("b")])));
    assert_eq!(on_main(d.path()), 2, "both forks' work is on main");
    assert_eq!(git(d.path(), &["log", "--merges", "--format=%s", "main"]).lines().filter(|s| s.starts_with("rlt: join par")).count(), 2,
               "each lane joined in order");
}

/// A direct-style function joined into a `par` runs in its lane: what its own `.run()` calls do lands in the lane's
/// worktree and comes back with the lane's join.
#[test]
fn a_rust_function_in_a_par_runs_in_its_lane() {
    let d = project();
    let _rlt = open(d.path());
    let mine = || script("echo mine > mine.txt").run();
    assert!(met(&par([Workflow::from(mine), mark("other", true)])));
    assert_eq!(git(d.path(), &["show", "main:mine.txt"]), "mine", "the function's script ran in its lane and was joined");
}

/// A precondition that does not hold ends the whole term as an `Err`, before its atom runs: what follows does not run.
#[test]
fn an_abort_ends_the_whole_term_as_an_err() {
    let d = project();
    let _rlt = open(d.path());
    let err = (mark("a", true) >> mark("guarded", true).precondition(evaluator("no")) >> mark("b", true)).run().unwrap_err();
    assert!(err.to_string().contains("precondition `no`"), "{err}");
    assert_eq!(log(d.path()), ["a"]);
}

/// A script is met by its exit code and what it wrote is committed.
#[test]
fn a_script_commits_what_it_wrote() {
    let d = project();
    let _rlt = open(d.path());
    assert!(met(&script("echo made > made.txt")));
    assert_eq!(git(d.path(), &["show", "HEAD:made.txt"]), "made");
    assert!(!met(&script("exit 1")));
}

/// `each` runs its body once per item of the list.
#[test]
fn each_runs_its_body_per_item() {
    let d = project();
    std::fs::write(d.path().join("units.yaml"), "units:\n  - id: one\n  - id: two\n").unwrap();
    git(d.path(), &["add", "-A"]);
    git(d.path(), &["commit", "-qm", "units"]);
    let _rlt = open(d.path());
    assert!(met(&each("units.yaml", mark("item", true))));
    assert_eq!(log(d.path()).len(), 2);
}

/// `check` reads a term without running it, its names resolved as `run` resolves them: a read nothing before writes is
/// an error, a condition naming no evaluator too; what the outermost `seq` reads is what the workflow takes from outside.
#[test]
fn check_reads_a_term_with_the_runs_names() {
    let d = project();
    let _rlt = open(d.path());
    let term = seq([script("plan").writes("plan.md"), script("build").reads("plan.md").writes("build.log"),
                    script("make").writes("made.txt").until(evaluator("yes") & evaluator("ghost")).max(2), script("ship").reads("task.md").writes("ship.log")])
        .reads("README");
    let found: Vec<(bool, String)> = term.check().unwrap().into_iter().map(|f| (f.is_error(), f.problem.path)).collect();
    assert_eq!(found, [(true, "workflow.seq[2].script.until".to_string()), (true, "workflow.seq[3].script.reads[0]".to_string())]);
    assert!(script("ship").reads("task.md").check().unwrap().is_empty(), "an atom's own reads are what it takes from outside");
}

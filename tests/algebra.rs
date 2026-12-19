//! `Relentless::run_workflow`, the Rust interpreter of a term, against a real project (a git repository) and a fake agent:
//! the order of a `seq`, a guarded choice (`when`/`else`), `until` (stops when met, keeps to its `max`), `choice` (the first
//! try that is met is kept, the others rolled back), `attempt` (rolled back when its `keep_if` does not hold), `par` (forks
//! merged), a Rust function as an atom, and an abort that ends the whole term as an `Err`.

mod common;

use relentless::prelude::*;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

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
    git(d.path(), &["add", "-A"]);
    git(d.path(), &["commit", "-qm", "base"]);
    d
}

/// The instance on `dir`, with two evaluators a condition can name: `yes` (met) and `no` (not met).
fn open(dir: &Path) -> Relentless {
    Relentless::open(dir).unwrap().evaluators([
        Evaluator::native("yes", |_| Evaluation::binary(true)),
        Evaluator::native("no", |_| Evaluation::binary(false)),
    ])
}

/// One worker session.
fn work(name: &str, contract: Contract) -> Workflow {
    agent(Atom::new(name).model("fake").prompt("do a chunk"), contract)
}

/// The workers' files on `main`.
fn on_main(dir: &Path) -> usize {
    git(dir, &["ls-tree", "--name-only", "main"]).lines().filter(|f| f.starts_with("worker-")).count()
}

/// A function atom that logs its name and is met (or not).
fn mark(log: &Arc<Mutex<Vec<String>>>, name: &'static str, met: bool) -> Workflow {
    let log = log.clone();
    func(name, Contract::default(), move |_| {
        log.lock().unwrap().push(name.into());
        Ok(met)
    })
}

#[test]
fn a_seq_runs_in_order_and_its_first_unmet_item_ends_it() {
    let d = project();
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut rlt = open(d.path());
    assert!(rlt.run_workflow(&(mark(&log, "a", true) >> mark(&log, "b", true) >> mark(&log, "c", true))).unwrap());
    assert!(!rlt.run_workflow(&seq([mark(&log, "d", true), mark(&log, "e", false), mark(&log, "f", true)])).unwrap());
    assert_eq!(*log.lock().unwrap(), ["a", "b", "c", "d", "e"]);
}

#[test]
fn when_runs_its_body_or_its_else_by_the_condition() {
    let d = project();
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut rlt = open(d.path());
    assert!(rlt.run_workflow(&when_else("yes", mark(&log, "then", true), mark(&log, "else", true))).unwrap());
    assert!(rlt.run_workflow(&when_else("no", mark(&log, "then", true), mark(&log, "else", true))).unwrap());
    assert!(rlt.run_workflow(&when("no AND yes", mark(&log, "never", false))).unwrap(), "no body to run is met");
    assert_eq!(*log.lock().unwrap(), ["then", "else"]);
}

/// `until` repeats while its condition does not hold: three runs make `done` met; a `max` of two stops short.
#[test]
fn until_stops_when_its_condition_holds_and_keeps_to_its_max() {
    let d = project();
    let runs = Arc::new(AtomicUsize::new(0));
    let seen = runs.clone();
    let done = Evaluator::native("done", move |_| Evaluation::binary(seen.load(Ordering::SeqCst) >= 3));
    let mut rlt = open(d.path()).evaluators([done]);
    let count = runs.clone();
    let body = func("count", Contract::default(), move |_| Ok(count.fetch_add(1, Ordering::SeqCst) < 100));
    assert!(!rlt.run_workflow(&until("done", 2, body.clone())).unwrap());
    assert_eq!(runs.load(Ordering::SeqCst), 2);
    assert!(rlt.run_workflow(&until("done", 5, body)).unwrap());
    assert_eq!(runs.load(Ordering::SeqCst), 3, "it stops as soon as the condition holds");
}

/// A choice keeps its first try that is met: the try before it (its postcondition unmet) is rolled back.
#[test]
fn a_choice_keeps_the_first_passing_try_and_rolls_back_the_others() {
    let d = project();
    let mut rlt = open(d.path());
    let w = work("first", Contract::default().post("no")) | work("second", Contract::default().post("yes")) | work("third", Contract::default());
    assert!(rlt.run_workflow(&w).unwrap());
    assert_eq!(on_main(d.path()), 1, "only the second try's work landed");
    assert_eq!(rlt.attempt_state().rollbacks, 1, "the first try was rolled back");
}

#[test]
fn an_attempt_whose_keep_if_does_not_hold_is_rolled_back() {
    let d = project();
    let mut rlt = open(d.path());
    assert!(!rlt.run_workflow(&attempt_keep_if("no", work("try", Contract::default()))).unwrap());
    assert_eq!(on_main(d.path()), 0);
    assert!(rlt.run_workflow(&attempt(work("keep", Contract::default()))).unwrap());
    assert_eq!(on_main(d.path()), 1);
}

#[test]
fn par_runs_its_items_in_forks_and_merges_them_in_order() {
    let d = project();
    let mut rlt = open(d.path());
    assert!(rlt.run_workflow(&par([work("a", Contract::default()), work("b", Contract::default())])).unwrap());
    assert_eq!(on_main(d.path()), 2, "both forks' work is on main");
    assert_eq!(git(d.path(), &["log", "--merges", "--format=%s", "main"]).lines().filter(|s| s.contains("merge fork")).count(), 2);
}

/// A function's `Err` ends the term (what follows does not run); an unmet precondition does too, before the atom runs.
#[test]
fn an_abort_ends_the_whole_term_as_an_err() {
    let d = project();
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut rlt = open(d.path());
    let abort = func("abort", Contract::default(), |_| Err(Fatal::from_message("stop here".into())));
    let err = rlt.run_workflow(&(mark(&log, "a", true) >> abort >> mark(&log, "b", true))).unwrap_err();
    assert!(err.to_string().contains("stop here"), "{err}");
    let guarded = func("guarded", Contract::default().pre("no"), |_| Ok(true));
    let err = rlt.run_workflow(&(guarded >> mark(&log, "c", true))).unwrap_err();
    assert!(err.to_string().contains("precondition `no`"), "{err}");
    assert_eq!(*log.lock().unwrap(), ["a"]);
}

/// A script is met by its exit code and what it wrote is committed; a name is an atom given to the run, or an `Err`.
#[test]
fn a_script_commits_what_it_wrote_and_a_name_resolves_to_its_atom() {
    let d = project();
    let mut rlt = open(d.path()).atoms([("make", script("make", "echo made > made.txt"))]);
    assert!(rlt.run_workflow(&named("make")).unwrap());
    assert_eq!(git(d.path(), &["show", "HEAD:made.txt"]), "made");
    assert!(!rlt.run_workflow(&script("fail", "exit 1")).unwrap());
    assert!(rlt.run_workflow(&named("nothing")).unwrap_err().to_string().contains("no atom named `nothing`"));
}

/// `each` runs its body once per item of the list.
#[test]
fn each_runs_its_body_per_item() {
    let d = project();
    std::fs::write(d.path().join("units.yaml"), "units:\n  - id: one\n  - id: two\n").unwrap();
    git(d.path(), &["add", "-A"]);
    git(d.path(), &["commit", "-qm", "units"]);
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut rlt = open(d.path());
    assert!(rlt.run_workflow(&each("units.yaml", mark(&log, "item", true))).unwrap());
    assert_eq!(log.lock().unwrap().len(), 2);
}

/// `rlt.check` reads a term without running it, its names resolved as `run_workflow` resolves them: a read nothing
/// before writes is an error, a condition naming no evaluator too; the evaluators and atoms given here resolve.
#[test]
fn check_reads_a_term_with_the_instances_names() {
    let d = project();
    let made = Contract { writes: Some(vec!["made.txt".into()]), ..Contract::default() };
    let rlt = open(d.path()).atoms([("make", func("make", made, |_| Ok(true)))]);
    let reads = |r: &str| Contract { reads: Some(vec![r.into()]), writes: Some(vec![]), ..Contract::default() };
    let plan = func("plan", Contract { writes: Some(vec!["plan.md".into()]), ..Contract::default() }, |_| Ok(true));
    let term = plan >> func("build", reads("plan.md"), |_| Ok(true)) >> until("yes AND ghost", 2, named("make"))
        >> func("ship", reads("task.md"), |_| Ok(true));
    let found: Vec<(bool, String)> = rlt.check(&term, ["README"]).into_iter().map(|f| (f.is_error(), f.problem.path)).collect();
    assert_eq!(found, [(true, "workflow.seq[2].until".to_string()), (true, "workflow.seq[3].reads[0]".to_string())]);
    assert!(rlt.check(&func("ship", reads("task.md"), |_| Ok(true)), ["task.md"]).is_empty());
}

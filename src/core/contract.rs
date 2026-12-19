//! Contracts at run time (rework stage 4): the rules every path that runs an atom — the loop engine, the process runner
//! and the Rust interpreter — applies the same way. A PRECONDITION that does not hold keeps the atom from running and
//! ends the run with [`unmet_precondition`]'s reason. The WRITE CHECK holds the files an atom changed (new and deleted
//! ones included; git-ignored ones, rlt's own `rlt/` and the `.gitignore` rlt keeps never count) to its declared `writes`. An INVARIANT's conditions
//! must stay met ([`broken_condition`]) and its ratcheted numbers must not get worse ([`broken_ratchet`]). How each path
//! asks its evaluators is its own; the rules are these.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{anyhow, Result};

use crate::core::model::{Evaluation, Evaluator};
use crate::core::ratchet::RatchetCfg;
use crate::protect::PatternSet;

/// rlt's own folder: what rlt writes there (state, records, evaluators' scratch) is never an atom's write.
const OWN: &str = "rlt/";
/// The file rlt keeps ignoring its runtime folders (`git::ensure_rlt_gitignored`), uncommitted at a run's start.
/// shortcut: an atom's own edit of `.gitignore` is not checked either; split it from rlt's lines if that matters.
const GITIGNORE: &str = ".gitignore";

/// What an atom of the loop engine promises beyond the run's (lowered from its contract): its precondition and
/// postcondition (each a condition of the condition language), what it reads and writes, and its own invariant's
/// conditions, ratchets and regression rule, added to the run's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StepContract {
    pub precondition: Vec<String>,
    pub postcondition: Vec<String>,
    pub reads: Option<Vec<String>>,
    pub writes: Option<Vec<String>>,
    pub stays: Vec<String>,
    pub ratchet: BTreeMap<String, RatchetCfg>,
    pub no_regression: bool,
}

/// The reason a run ends when atom `atom`'s precondition `condition` does not hold.
pub fn unmet_precondition(atom: &str, condition: &str) -> String {
    format!("`{atom}` does not run: its precondition `{condition}` does not hold")
}

/// Whether the condition `expr` holds over the evaluators it names, each asked by `ask` (its evaluation applied, or why
/// it can't tell).
pub fn holds(expr: &str, mut ask: impl FnMut(&str) -> Result<Evaluator, String>) -> Result<bool, String> {
    let mut asked = Vec::new();
    for name in crate::core::stop::evaluator_names(expr).map_err(|e| format!("{e:#}"))? {
        asked.push(ask(&name)?);
    }
    crate::core::stop::evaluate(expr, &crate::core::stop::StopContext::from_evaluators(&asked)).map_err(|e| format!("{e:#}"))
}

/// The files changed in `dir` since the commit `since`: up to the commit `until`, or (none) in the working tree with
/// the untracked files git does not ignore. Renames count as a deletion and an addition; rlt's own files are left out.
pub fn changed(dir: &Path, since: &str, until: Option<&str>) -> Result<Vec<String>> {
    let mut args = vec!["diff", "--name-only", "--no-renames", since];
    args.extend(until);
    let mut names = git(dir, &args)?;
    if until.is_none() {
        names.extend(git(dir, &["ls-files", "--others", "--exclude-standard"])?);
    }
    names.retain(|n| !n.starts_with(OWN) && n != GITIGNORE);
    names.sort();
    names.dedup();
    Ok(names)
}

/// The paths of `changed` that neither `writes` nor `exempt` covers. A pattern covers a path it matches and everything
/// under a directory it matches (`src` covers `src/a.rs`).
pub fn outside(dir: &Path, changed: &[String], writes: &[String], exempt: &[String]) -> Result<Vec<String>> {
    let allowed = PatternSet::compile(dir, &[writes, exempt].concat())?;
    Ok(changed.iter().filter(|p| !covered(&allowed, p)).cloned().collect())
}

/// Whether `set` matches `path` or one of the directories above it.
fn covered(set: &PatternSet, path: &str) -> bool {
    let mut at = path;
    loop {
        if set.matches(at) {
            return true;
        }
        match at.rfind('/') {
            Some(i) => at = &at[..i],
            None => return false,
        }
    }
}

/// The write check of an atom that declares `writes`: met when every file it changed since `since` (up to `until`, or in
/// the working tree) is covered by them or by `exempt`; unmet with the paths outside; an error when git can't tell.
pub fn write_check(dir: &Path, (since, until): (&str, Option<&str>), writes: &[String], exempt: &[String]) -> Evaluation {
    let out = changed(dir, since, until).and_then(|c| outside(dir, &c, writes, exempt));
    match out {
        Ok(out) if out.is_empty() => Evaluation::binary(true).with_rationale("every file it changed is one it declares in `writes`"),
        Ok(out) => Evaluation::binary(false).with_rationale(violation(&out, writes)),
        Err(e) => Evaluation::failed(format!("the write check can't tell what changed: {e:#}")),
    }
}

/// The reason a write check fails: the files outside `writes`.
pub fn violation(out: &[String], writes: &[String]) -> String {
    format!("it changed files outside its `writes` ({}): {}", writes.join(", "), out.join(", "))
}

/// Why the invariant condition `name` broke: it was met before the atom (`before`) and is not after it (`now`); none
/// when it holds, or was never met (nothing to keep).
pub fn broken_condition(name: &str, before: Option<&Evaluation>, now: &Evaluation) -> Option<String> {
    (before.is_some_and(Evaluation::met) && !now.met())
        .then(|| format!("invariant `{name}` was met before the atom and is not after it: {}", now.rationale()))
}

/// Why the ratchet on `name` broke: its number moved the wrong way from `before` beyond its tolerance, or it was measured
/// before and is not now; none when it holds or there was nothing to hold it to. A ratchet without a direction holds
/// nothing (assembly refuses one).
pub fn broken_ratchet(name: &str, cfg: &RatchetCfg, before: Option<f64>, now: Option<f64>) -> Option<String> {
    let r = cfg.resolve(None)?;
    match (before, now) {
        (Some(b), Some(n)) if r.regressed(b, n) => Some(format!("ratchet `{name}` got worse in the atom: {b} → {n}")),
        (Some(b), None) => Some(format!("ratchet `{name}` was {b} before the atom and is not measured after it")),
        _ => None,
    }
}

/// The lines git prints for `args` in `dir`, or why it failed.
fn git(dir: &Path, args: &[&str]) -> Result<Vec<String>> {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output()?;
    if !out.status.success() {
        return Err(anyhow!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).lines().filter(|l| !l.is_empty()).map(String::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ratchet::Direction;

    /// A git repo with one commit holding `src/a.rs`, `docs/x.md` and a `.gitignore` for `*.log`.
    fn repo() -> (tempfile::TempDir, String) {
        let d = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(d.path()).args(args).status().unwrap().success());
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.name", "t"]);
        run(&["config", "user.email", "t@t"]);
        for (f, s) in [("src/a.rs", "a"), ("docs/x.md", "x"), (".gitignore", "*.log\n")] {
            std::fs::create_dir_all(d.path().join(f).parent().unwrap()).unwrap();
            std::fs::write(d.path().join(f), s).unwrap();
        }
        run(&["add", "-A"]);
        run(&["commit", "-qm", "base"]);
        let head = git(d.path(), &["rev-parse", "HEAD"]).unwrap().remove(0);
        (d, head)
    }

    /// New, changed and deleted files count; ignored ones and `rlt/` don't; a directory pattern covers what is under it.
    #[test]
    fn the_write_check_counts_every_change_but_ignored_ones_and_rlt() {
        let (d, base) = repo();
        std::fs::write(d.path().join("src/a.rs"), "b").unwrap();
        std::fs::write(d.path().join("src/new.rs"), "n").unwrap();
        std::fs::remove_file(d.path().join("docs/x.md")).unwrap();
        std::fs::write(d.path().join("build.log"), "ignored").unwrap();
        std::fs::write(d.path().join(".gitignore"), "*.log\nrlt/private/\n").unwrap();
        std::fs::create_dir_all(d.path().join("rlt/state")).unwrap();
        std::fs::write(d.path().join("rlt/state/STATE.md"), "own").unwrap();
        assert_eq!(changed(d.path(), &base, None).unwrap(), ["docs/x.md", "src/a.rs", "src/new.rs"]);
        let check = |writes: &[&str]| write_check(d.path(), (&base, None), &writes.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &[]);
        assert!(check(&["src", "docs/**"]).met(), "inside `writes`");
        let out = check(&["src/**"]);
        assert!(!out.met() && out.rationale().contains("docs/x.md") && !out.rationale().contains("src/a.rs"), "{}", out.rationale());
        assert!(write_check(d.path(), (&base, None), &["src/**".into()], &["docs/x.md".into()]).met(), "an exempt path is no violation");
        assert!(write_check(d.path(), ("nope", None), &[], &[]).error().is_some(), "git can't tell: an error, never met");
    }

    /// An invariant condition breaks only when it was met before; a ratchet when its number got worse or went unmeasured.
    #[test]
    fn an_invariant_breaks_only_on_what_was_kept() {
        let (met, unmet) = (Evaluation::binary(true), Evaluation::binary(false));
        assert!(broken_condition("c", Some(&met), &unmet).is_some());
        assert!(broken_condition("c", Some(&unmet), &unmet).is_none() && broken_condition("c", None, &unmet).is_none());
        assert!(broken_condition("c", Some(&met), &met).is_none());
        let down = RatchetCfg { direction: Some(Direction::Down), tolerance: 0.5, tolerance_pct: None, baseline: None };
        assert!(broken_ratchet("cc", &down, Some(3.0), Some(4.0)).is_some());
        assert!(broken_ratchet("cc", &down, Some(3.0), Some(3.4)).is_none(), "within its tolerance");
        assert!(broken_ratchet("cc", &down, Some(3.0), None).is_some() && broken_ratchet("cc", &down, None, Some(9.0)).is_none());
    }

    /// A condition reads the evaluators it names as `ask` gives them; one that can't tell is the error.
    #[test]
    fn holds_reads_the_condition_over_the_evaluators_asked() {
        let ask = |name: &str| -> Result<Evaluator, String> {
            let mut e = Evaluator::native(name, |_| Evaluation::binary(true));
            e.apply(Evaluation::binary(name == "yes"));
            Ok(e)
        };
        assert_eq!(holds("yes", ask), Ok(true));
        assert_eq!(holds("yes AND no", ask), Ok(false));
        assert!(holds("x", |_| Err("can't tell".into())).is_err());
    }
}

//! The git a workflow needs between its atoms: committing what a script atom wrote, the ref of where the base
//! branch stood before an atom, what changed since an atom's result, and taking later results back.

use std::path::Path;
use std::process::Command;

use anyhow::anyhow;

/// Runs git in `dir`; fails when git does.
pub(crate) fn git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    if out.status.success() { Ok(()) } else { Err(anyhow!("git {} failed in {}", args.join(" "), dir.display())) }
}

/// Runs git in `dir` and returns its output; fails when git does.
pub(crate) fn git_out(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output()?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).trim().to_string()) }
    else { Err(anyhow!("git {} failed in {}", args.join(" "), dir.display())) }
}

/// Commits what changed under `paths`; false when nothing did. A path git ignores is left out: a lane keeps the run's append-only
/// files (notes, open points) in its own `rlt/private/`, which git never holds, and `git add` refuses an ignored path.
pub fn commit(dir: &Path, paths: &[&str], message: &str) -> anyhow::Result<bool> {
    let held: Vec<&str> = paths.iter().copied().filter(|p| git(dir, &["check-ignore", "-q", p]).is_err()).collect();
    if held.is_empty() {
        return Ok(false);
    }
    git(dir, &[&["add", "-A", "--"], &held[..]].concat())?;
    let staged = git(dir, &["diff", "--cached", "--quiet"]).is_err();
    if staged {
        git(dir, &["commit", "-q", "-m", message])?;
    }
    Ok(staged)
}

/// The ref that holds where the base branch stood before the atom with key `key` ran.
pub fn before(key: &str) -> String {
    format!("refs/rlt/before/{key}")
}

/// The ref that holds where the project stood before the repair in place of the atom with key `key` (its first, when
/// one failure gets several): what changed since is the repair's work, not the atom's.
pub fn repaired(key: &str) -> String {
    format!("refs/rlt/repaired/{key}")
}

/// What changed under `paths` (pathspecs; none: nothing) between `commit` and the working tree: files modified, added
/// or deleted since, and new files git doesn't ignore. An error when git can't tell (the commit is gone).
pub fn changed_since(dir: &Path, commit: &str, paths: &[String]) -> anyhow::Result<Vec<String>> {
    if paths.is_empty() {
        return Ok(vec![]);
    }
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let tracked = git_out(dir, &[&["diff", "--name-only", commit, "--"], &paths[..]].concat())?;
    let new = git_out(dir, &[&["ls-files", "--others", "--exclude-standard", "--"], &paths[..]].concat())?;
    Ok(tracked.lines().chain(new.lines()).filter(|l| !l.is_empty()).map(String::from).collect())
}

/// What changed in `only` (pathspecs; none: the whole project) since `commit`, as a stat and a diff cut at
/// `limit` bytes; `skip` are pathspecs left out (the run's own records).
pub fn changes_since(dir: &Path, commit: &str, only: &[String], skip: &[String], limit: usize) -> (String, String) {
    let mut paths: Vec<String> = if only.is_empty() { vec![".".to_string()] } else { only.to_vec() };
    paths.extend(skip.iter().map(|s| format!(":!{s}")));
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let stat = git_out(dir, &[&["diff", "--stat", commit, "HEAD", "--"], &paths[..]].concat()).unwrap_or_default();
    let mut diff = git_out(dir, &[&["diff", commit, "HEAD", "--"], &paths[..]].concat()).unwrap_or_default();
    if diff.len() > limit {
        let cut = diff.char_indices().take_while(|(i, _)| *i < limit).last().map_or(0, |(i, _)| i);
        diff.truncate(cut);
        diff.push_str("\n… (cut; see `git diff` in the project folder)");
    }
    (stat, diff)
}

/// Takes back what the atom with key `key` and every later atom changed, back to where the base branch
/// stood before it. The files in `own` (the humans', the run's records) stay as they are now.
pub fn take_back(dir: &Path, key: &str, own: &[String]) -> anyhow::Result<()> {
    let at = before(key);
    git(dir, &["cat-file", "-e", &at])
        .map_err(|_| anyhow!("step {key} never ran in {}: nothing to go back to", dir.display()))?;
    let keep: Vec<String> = own.iter().map(|f| format!(":!{f}")).collect();
    let keep: Vec<&str> = keep.iter().map(String::as_str).collect();
    git(dir, &["reset", "-q", &at])?;
    git(dir, &[&["checkout", "-q", "--", "."], keep.as_slice()].concat())?;
    git(dir, &[&["clean", "-fdq", "--", "."], keep.as_slice()].concat())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A git repo in a fresh temporary folder, on `main`, with an identity.
    pub(crate) fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for args in [&["init", "-q", "-b", "main"][..], &["config", "user.name", "t"], &["config", "user.email", "t@t"]] {
            git(dir.path(), args).unwrap();
        }
        dir
    }

    /// An atom's reads count as changed when anything under them changed since its result (committed or not, new or
    /// deleted), and its changes are those to its reads alone.
    #[test]
    fn changed_since_looks_only_at_the_named_paths() {
        let dir = repo();
        std::fs::create_dir_all(dir.path().join("app")).unwrap();
        std::fs::write(dir.path().join("app/a.java"), "a").unwrap();
        commit(dir.path(), &["."], "result").unwrap();
        let at = git_out(dir.path(), &["rev-parse", "HEAD"]).unwrap();
        std::fs::write(dir.path().join("notes.md"), "n").unwrap();
        commit(dir.path(), &["."], "elsewhere").unwrap();
        assert!(changed_since(dir.path(), &at, &["app/".into()]).unwrap().is_empty());
        std::fs::write(dir.path().join("app/new.java"), "n").unwrap();
        assert_eq!(changed_since(dir.path(), &at, &["app/".into()]).unwrap(), ["app/new.java"], "a new file, uncommitted");
        std::fs::remove_file(dir.path().join("app/new.java")).unwrap();
        std::fs::write(dir.path().join("app/a.java"), "b").unwrap();
        commit(dir.path(), &["."], "input").unwrap();
        assert_eq!(changed_since(dir.path(), &at, &["app/".into()]).unwrap(), ["app/a.java"]);
        std::fs::remove_file(dir.path().join("app/a.java")).unwrap();
        assert_eq!(changed_since(dir.path(), &at, &["app/**".into()]).unwrap(), ["app/a.java"], "deleted, by a glob");
        assert!(changed_since(dir.path(), &at, &[]).unwrap().is_empty(), "no paths: nothing read");
        assert!(changed_since(dir.path(), "0000000000000000000000000000000000000000", &["app/".into()]).is_err());
        let (stat, _) = changes_since(dir.path(), &at, &["app/".into()], &[], 1000);
        assert!(stat.contains("app/a.java") && !stat.contains("notes.md"), "{stat}");
        assert!(changes_since(dir.path(), &at, &[], &[], 1000).0.contains("notes.md"));
        assert!(changes_since(dir.path(), &at, &[], &[], 5).1.ends_with("(cut; see `git diff` in the project folder)"));
    }

    /// A path git ignores is not committed and is no failure (a lane's private copy of an append-only file); the others still are.
    #[test]
    fn commit_leaves_out_an_ignored_path() {
        let dir = repo();
        let write = |f: &str, s: &str| {
            std::fs::create_dir_all(dir.path().join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.path().join(f), s).unwrap();
        };
        write(".gitignore", "rlt/private/\n");
        write("rlt/private/lane/open-points", "p");
        write("docs/points.md", "q");
        assert!(!commit(dir.path(), &["rlt/private/lane/open-points"], "only the ignored").unwrap());
        assert!(commit(dir.path(), &["rlt/private/lane/open-points", "docs/points.md", ".gitignore"], "both").unwrap());
        let held = git_out(dir.path(), &["ls-files"]).unwrap();
        assert!(held.contains("docs/points.md") && !held.contains("open-points"), "{held}");
    }

    /// Going back to before an atom drops what it and later atoms wrote, and keeps the humans' files.
    #[test]
    fn take_back_drops_later_results_and_keeps_the_own_files() {
        let dir = repo();
        let write = |f: &str, s: &str| std::fs::write(dir.path().join(f), s).unwrap();
        write("task.md", "old");
        write("out.txt", "before");
        commit(dir.path(), &["."], "inputs").unwrap();
        git(dir.path(), &["update-ref", &before("2.5"), "HEAD"]).unwrap();
        write("out.txt", "step 2.5");
        write("new.txt", "step 2.6");
        commit(dir.path(), &["."], "steps").unwrap();
        write("task.md", "edited by the human");
        take_back(dir.path(), "2.5", &["task.md".into()]).unwrap();
        let read = |f: &str| std::fs::read_to_string(dir.path().join(f)).ok();
        assert_eq!(read("out.txt").as_deref(), Some("before"));
        assert_eq!(read("new.txt"), None);
        assert_eq!(read("task.md").as_deref(), Some("edited by the human"));
        assert!(take_back(dir.path(), "3.1", &[]).is_err(), "a step that never ran has nothing to go back to");
    }
}

/// What is changed and not committed in a project at a moment: its modified tracked files, its untracked ones (git-ignored
/// files are neither).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Uncommitted {
    modified: Vec<String>,
    untracked: Vec<String>,
}

/// What is changed and not committed in `project` now.
pub fn uncommitted(project: &Path) -> Uncommitted {
    let lines = |args: &[&str]| git_out(project, args).unwrap_or_default().lines().map(String::from).collect::<Vec<_>>();
    Uncommitted { modified: lines(&["diff", "--name-only", "HEAD"]), untracked: lines(&["ls-files", "--others", "--exclude-standard"]) }
}

/// Takes back what was changed and not committed in `project` since `before`: an unmet atom's leftovers. What was
/// already changed then stays as it is.
pub fn take_back_since(project: &Path, before: &Uncommitted) {
    let now = uncommitted(project);
    for f in now.modified.iter().filter(|f| !before.modified.contains(f)) {
        let _ = git(project, &["checkout", "-q", "HEAD", "--", f]);
    }
    for f in now.untracked.iter().filter(|f| !before.untracked.contains(f)) {
        let _ = std::fs::remove_file(project.join(f));
    }
}

//! Evaluators resolved by NAME, from disk — there is no registry (§5.1).
//!
//! ```text
//! all_tests_pass
//!   1. <the workflow file's folder>/evaluators/all_tests_pass.{sh,md}  (next to the file — shadows everything)
//!   2. <project>/rlt/evaluators/all_tests_pass.{sh,md}              (THIS project's)
//!   3. ~/.rlt/evaluators/all_tests_pass.*                           → the STANDARD LIBRARY (below)
//!   4. else → HARD ERROR AT STARTUP, listing what IS available
//! ```
//! `.sh` = script evaluator, `.md` = rubric evaluator (the FILE IS THE RUBRIC). A workflow file in
//! `<project>/rlt/` makes 1 and 2 the same folder.
//! The **extension decides the kind**: `.sh` = script, `.md` = rubric ⇒ LLM. An `.md` evaluator
//! declares its `inputs:` in its OWN yaml frontmatter — one self-contained file, no registry.
//!
//! # The standard library ships INSIDE the binary (§6.1)
//! The evaluators are `include_str!`'d — exactly as [`crate::skills`] does the `/rlt:*` skills — and
//! rlt writes them to `~/.rlt/evaluators/` on `rlt init`, and on `rlt run` when a file is missing or
//! has DRIFTED from the embedded copy. Install rlt → the evaluators are installed. No `rlt evaluators`
//! subcommand, no HTTP client, no network.
//!
//! # Security (§6.1)
//! `~/.rlt/evaluators/` is worker-writable and outside git/rollback: one session that writes there
//! corrupts the grader for every project on the machine. So (a) rlt NEVER hands the worker that
//! path, and (b) [`ensure_library`] verifies every library file against its embedded copy on
//! startup and rewrites any drift.

use crate::core::model::EvaluatorKind;
use anyhow::{bail, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// The standard evaluator library, embedded at compile time from the same `plugin/evaluators/` files the
/// Claude plugin ships. `(filename, body)`. Parameterless by convention (§5.1); anything needing an
/// argument is a three-line script in the project's own `rlt/evaluators/`.
pub const LIBRARY: &[(&str, &str)] = &[
    ("cargo_test.sh", include_str!("../../plugin/evaluators/cargo_test.sh")),
    ("build_ok.sh", include_str!("../../plugin/evaluators/build_ok.sh")),
    ("lint_clean.sh", include_str!("../../plugin/evaluators/lint_clean.sh")),
    ("git_clean.sh", include_str!("../../plugin/evaluators/git_clean.sh")),
    ("no_regression.sh", include_str!("../../plugin/evaluators/no_regression.sh")),
    ("stalled.sh", include_str!("../../plugin/evaluators/stalled.sh")),
    ("cmd_exit.sh", include_str!("../../plugin/evaluators/cmd_exit.sh")),
    ("grep_count.sh", include_str!("../../plugin/evaluators/grep_count.sh")),
];

/// `~/.rlt/evaluators/` — the user-home library dir. `None` if `$HOME` is unset.
pub fn home_evaluators_dir() -> Option<PathBuf> {
    std::env::home_dir().map(|h| h.join(".rlt").join("evaluators"))
}

/// The evaluators dir next to a workflow file: `<config_base>/evaluators/` (`rlt/evaluators/` for a file in
/// `rlt/`, COMMITTED).
pub fn project_evaluators_dir(config_base: &Path) -> PathBuf {
    config_base.join("evaluators")
}

/// Where an evaluator NAME is looked for, in order: next to the workflow file (`config_base`), then the
/// project's `rlt/evaluators/`, then the library `~/.rlt/evaluators/`.
pub fn search_dirs(config_base: &Path, project: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![project_evaluators_dir(config_base), project_evaluators_dir(&crate::paths::config_base(project))];
    dirs.extend(home_evaluators_dir());
    dirs
}

/// Write the embedded library to `~/.rlt/evaluators/`, (re)writing any file that is missing or has
/// DRIFTED from its embedded copy (§6.1 security). Best-effort: a home dir we cannot write is a
/// warning, not a hard failure — the loop still runs against project evaluators.
pub fn ensure_library() -> Result<()> {
    let Some(dir) = home_evaluators_dir() else {
        eprintln!("  ⚠ no home directory — skipping the ~/.rlt/evaluators standard library install");
        return Ok(());
    };
    std::fs::create_dir_all(&dir)?;
    for (name, body) in LIBRARY {
        let path = dir.join(name);
        // rewrite iff missing or drifted — the worker can write here, so the embedded copy is the
        // authority and any local edit is reverted.
        let drifted = std::fs::read_to_string(&path).map(|cur| cur != *body).unwrap_or(true);
        if drifted {
            std::fs::write(&path, body)?;
            make_executable(&path);
        }
    }
    Ok(())
}

/// Whether an evaluator's name is a path to its file (it has a `/` or an extension) rather than a name to look up.
pub fn is_path(name: &str) -> bool {
    name.contains('/') || Path::new(name).extension().is_some()
}

/// `name` as a condition writes it: a path without a `/` (`readability.md`) gets `./`, so the condition language reads
/// it as one path (a `.` alone would start an accessor).
pub fn condition_name(name: &str) -> String {
    if is_path(name) && !name.contains('/') { format!("./{name}") } else { name.to_string() }
}

/// Resolve an evaluator's name or path: a path ([`is_path`]) is its file in `config_base` (or absolute), a name is
/// looked up by [`resolve`].
pub fn resolve_any(name: &str, config_base: &Path, project: &Path) -> Result<EvaluatorKind> {
    if !is_path(name) {
        return resolve(name, config_base, project);
    }
    let path = config_base.join(name);
    if !path.is_file() {
        bail!("no evaluator file `{name}` — {} is no file", path.display());
    }
    Ok(kind_for(&path))
}

/// Resolve an evaluator NAME to its runnable [`EvaluatorKind`], searching [`search_dirs`] in order, `.sh`
/// before `.md` in each. HARD ERROR listing what exists if nothing resolves (§5.1 atom 4).
pub fn resolve(name: &str, config_base: &Path, project: &Path) -> Result<EvaluatorKind> {
    let dirs = search_dirs(config_base, project);
    let found = dirs.iter().flat_map(|d| ["sh", "md"].map(|e| d.join(format!("{name}.{e}")))).find(|p| p.is_file());
    if let Some(path) = found {
        return Ok(kind_for(&path));
    }
    bail!(
        "no evaluator named `{name}` — resolved none of {}.\n  available evaluators: {}",
        dirs.iter().map(|d| format!("{}/{name}.{{sh,md}}", d.display())).collect::<Vec<_>>().join(", "),
        available(config_base, project).join(", ")
    );
}

/// The [`EvaluatorKind`] for a resolved file: extension decides. An `.md` reads its `inputs:` from its
/// own frontmatter here, at resolution time.
pub(crate) fn kind_for(path: &Path) -> EvaluatorKind {
    if path.extension().and_then(|e| e.to_str()) == Some("md") {
        let inputs = std::fs::read_to_string(path)
            .ok()
            .map(|t| parse_inputs(&crate::core::vars::apply(&t).unwrap_or(t)))
            .unwrap_or_default();
        EvaluatorKind::Llm { path: path.to_path_buf(), inputs }
    } else {
        EvaluatorKind::Script { path: path.to_path_buf() }
    }
}

/// Every evaluator name that resolves — in [`search_dirs`] — for the "here is what exists" hint on a
/// resolution failure.
pub fn available(config_base: &Path, project: &Path) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut push_dir = |dir: &Path| {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                match p.extension().and_then(|x| x.to_str()) {
                    Some("sh") | Some("md") => {
                        if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                            if !names.iter().any(|n| n == stem) {
                                names.push(stem.to_string());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    };
    for d in search_dirs(config_base, project) {
        push_dir(&d);
    }
    names.sort();
    names
}

#[derive(Deserialize, Default)]
struct Frontmatter {
    #[serde(default)]
    inputs: Vec<String>,
}

/// Parse the `inputs:` list from an `.md` evaluator's yaml frontmatter (the leading `---`…`---` block).
/// No frontmatter, or no `inputs:`, ⇒ an empty list (a rubric evaluator that reads nothing).
fn parse_inputs(md: &str) -> Vec<String> {
    let t = md.trim_start_matches('\u{feff}').trim_start();
    let Some(rest) = t.strip_prefix("---") else { return vec![] };
    // the frontmatter ends at the next line that is exactly `---`.
    let Some(end) = rest.find("\n---") else { return vec![] };
    serde_yaml::from_str::<Frontmatter>(&rest[..end]).map(|f| f.inputs).unwrap_or_default()
}

fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(path) {
        let mut perms = meta.permissions();
        perms.set_mode(perms.mode() | 0o755);
        let _ = std::fs::set_permissions(path, perms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An evaluator is found next to the workflow file first, then in the project's `rlt/evaluators/`; a name in
    /// neither is refused, naming both folders.
    #[test]
    fn an_evaluator_resolves_next_to_the_workflow_file_then_in_the_project() {
        let tmp = tempfile::tempdir().unwrap();
        let (files, project) = (tmp.path().join("workflows"), tmp.path().join("project"));
        for (dir, name) in [(&files, "both"), (&files, "beside"), (&project.join("rlt"), "both"), (&project.join("rlt"), "own")] {
            std::fs::create_dir_all(dir.join("evaluators")).unwrap();
            std::fs::write(dir.join(format!("evaluators/{name}.sh")), "#!/bin/sh\n").unwrap();
        }
        let path = |name: &str| match resolve(name, &files, &project).unwrap() {
            EvaluatorKind::Script { path } => path,
            other => panic!("{other:?}"),
        };
        assert_eq!(path("both"), files.join("evaluators/both.sh"), "the file's folder shadows the project's");
        assert_eq!(path("beside"), files.join("evaluators/beside.sh"));
        assert_eq!(path("own"), project.join("rlt/evaluators/own.sh"));
        let err = resolve("ghost", &files, &project).unwrap_err().to_string();
        assert!(err.contains("workflows/evaluators/ghost") && err.contains("project/rlt/evaluators/ghost"), "{err}");
        let names = available(&files, &project);
        assert!(["both", "beside", "own"].iter().all(|n| names.contains(&n.to_string())), "{names:?}");
    }
}

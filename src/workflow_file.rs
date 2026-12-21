//! The workflow file a project's run runs: a fresh run notes its file in `rlt/private/workflow.json`, so a `--resume`
//! continues the run of that file and no other.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context as _, Result};

/// `rlt/private/workflow.json` of `project`.
fn note(project: &Path) -> PathBuf {
    crate::paths::private_dir(project).join("workflow.json")
}

/// The file's canonical path (as given when it can't be had).
fn canonical(file: &Path) -> PathBuf {
    std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf())
}

/// Notes at a fresh start which workflow file runs on `project`.
pub fn record(project: &Path, file: &Path) -> Result<()> {
    let path = note(project);
    std::fs::create_dir_all(crate::paths::private_dir(project)).with_context(|| format!("creating {}", path.display()))?;
    let doc = serde_json::json!({"file": canonical(file)});
    std::fs::write(&path, doc.to_string()).with_context(|| format!("writing {}", path.display()))
}

/// The workflow file the project's last fresh start ran, if one was noted.
pub fn recorded(project: &Path) -> Option<PathBuf> {
    let doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(note(project)).ok()?).ok()?;
    doc["file"].as_str().map(PathBuf::from)
}

/// A `--resume` continues the run of the file it was started with: another file is refused, naming both.
pub fn resume_check(project: &Path, file: &Path) -> Result<()> {
    let Some(started) = recorded(project) else { return Ok(()) };
    let this = canonical(file);
    if started != this {
        return Err(anyhow!(
            "--resume: the run in {} was started with {}, not {} — resume it with that file, or start {} afresh",
            project.display(),
            started.display(),
            this.display(),
            this.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOP: &str = "workflow: { seq: [w], until: done }\n";

    /// A fresh start notes its file; a resume with it passes, with another file it is refused naming both; a project
    /// that noted nothing resumes any file.
    #[test]
    fn a_resume_continues_only_the_file_it_was_started_with() {
        let dir = tempfile::tempdir().unwrap();
        let (project, a, b) = (dir.path().join("proj"), dir.path().join("a.yaml"), dir.path().join("b.yaml"));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(&a, LOOP).unwrap();
        std::fs::write(&b, LOOP).unwrap();
        assert!(resume_check(&project, &b).is_ok(), "nothing noted");
        record(&project, &a).unwrap();
        assert_eq!(recorded(&project), Some(std::fs::canonicalize(&a).unwrap()));
        assert!(resume_check(&project, &a).is_ok());
        let err = resume_check(&project, &b).unwrap_err().to_string();
        assert!(err.contains("a.yaml") && err.contains("b.yaml"), "{err}");
    }
}

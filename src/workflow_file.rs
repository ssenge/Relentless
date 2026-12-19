//! A workflow file — any name, any place — is a LOOP or a PROCESS, told apart by its keys: a top-level `phases:` is a
//! process, anything else a loop. One command runs either (`rlt run <file> [<project>]`); a flag of the other type is
//! an error that says which type the file is. A fresh run notes its file in `rlt/private/workflow.json`, so a
//! `--resume` continues the run of that file and no other.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context as _, Result};

/// What a workflow file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Loop,
    Process,
}

impl Type {
    /// `loop` or `process`, as messages say it.
    pub fn name(self) -> &'static str {
        match self {
            Type::Loop => "loop",
            Type::Process => "process",
        }
    }
}

/// The type of the workflow file at `file`: a process when its top level has `phases:`, else a loop.
pub fn type_of(file: &Path) -> Result<Type> {
    let text = std::fs::read_to_string(file).with_context(|| format!("reading the workflow file {}", file.display()))?;
    Ok(type_of_text(&text))
}

/// [`type_of`] on a file's text; text that is no YAML map is a loop (whose parser then says what is wrong).
pub fn type_of_text(text: &str) -> Type {
    let doc: Option<serde_yaml::Value> = serde_yaml::from_str(text).ok();
    match doc.as_ref().and_then(|d| d.get("phases")) {
        Some(_) => Type::Process,
        None => Type::Loop,
    }
}

/// Refuses a flag of the other type: `given` holds each flag with its type and whether it was given.
pub fn refuse_foreign_flags(file: &Path, ty: Type, given: &[(&str, Type, bool)]) -> Result<()> {
    match given.iter().find(|(_, of, set)| *set && *of != ty) {
        Some((flag, of, _)) => bail!("`{flag}` is a flag of a {}; {} is a {}", of.name(), file.display(), ty.name()),
        None => Ok(()),
    }
}

/// Refuses a file of `want`'s type for a command that takes only that type (`rlt plan`, `rlt evaluate`, `rlt show`).
pub fn require(file: &Path, want: Type, command: &str) -> Result<()> {
    let ty = type_of(file)?;
    if ty != want {
        bail!("{command} takes a {} file; {} is a {}", want.name(), file.display(), ty.name());
    }
    Ok(())
}

/// `rlt/private/workflow.json` of `project`.
fn note(project: &Path) -> PathBuf {
    crate::paths::private_dir(project).join("workflow.json")
}

/// The file's canonical path (as given when it can't be had).
fn canonical(file: &Path) -> PathBuf {
    std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf())
}

/// Notes at a fresh start which workflow file runs on `project`.
pub fn record(project: &Path, file: &Path, ty: Type) -> Result<()> {
    let path = note(project);
    std::fs::create_dir_all(crate::paths::private_dir(project)).with_context(|| format!("creating {}", path.display()))?;
    let doc = serde_json::json!({"file": canonical(file), "type": ty.name()});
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

    /// A top-level `phases:` makes a process; anything else (also text that is no map) a loop.
    #[test]
    fn phases_make_a_process_and_anything_else_a_loop() {
        assert_eq!(type_of_text("phases: []\n"), Type::Process);
        assert_eq!(type_of_text("roles: { worker: { agent: claude } }\nphases:\n- id: a\n"), Type::Process);
        assert_eq!(type_of_text("sequence: { steps: [w] }\nsteps: { w: { phases: 1 } }\n"), Type::Loop, "only the top level counts");
        assert_eq!(type_of_text(""), Type::Loop);
        assert_eq!(type_of_text("- a list\n"), Type::Loop);
        assert!(type_of(Path::new("/no/such/file.yaml")).unwrap_err().to_string().contains("/no/such/file.yaml"));
    }

    /// A flag of the other type is refused, naming the flag and the file's type; the file's own flags pass.
    #[test]
    fn a_flag_of_the_other_type_is_refused() {
        let given = |from: bool, max: bool| [("--from", Type::Process, from), ("--max-sessions", Type::Loop, max), ("--resume", Type::Loop, true)];
        let f = Path::new("x.yaml");
        let err = refuse_foreign_flags(f, Type::Loop, &given(true, false)).unwrap_err().to_string();
        assert_eq!(err, "`--from` is a flag of a process; x.yaml is a loop");
        let err = refuse_foreign_flags(f, Type::Process, &given(false, true)).unwrap_err().to_string();
        assert_eq!(err, "`--max-sessions` is a flag of a loop; x.yaml is a process");
        assert!(refuse_foreign_flags(f, Type::Loop, &given(false, true)).is_ok());
        assert!(refuse_foreign_flags(f, Type::Process, &[("--from", Type::Process, true)]).is_ok());
    }

    /// A command of one type refuses a file of the other.
    #[test]
    fn a_command_of_one_type_refuses_the_other() {
        let dir = tempfile::tempdir().unwrap();
        let (l, p) = (dir.path().join("l.yaml"), dir.path().join("p.yaml"));
        std::fs::write(&l, "sequence: {}\n").unwrap();
        std::fs::write(&p, "phases: []\n").unwrap();
        assert!(require(&l, Type::Loop, "rlt plan").is_ok());
        let err = require(&p, Type::Loop, "rlt plan").unwrap_err().to_string();
        assert!(err.starts_with("rlt plan takes a loop file;") && err.ends_with("p.yaml is a process"), "{err}");
    }

    /// A fresh start notes its file; a resume with it passes, with another file it is refused naming both; a project
    /// that noted nothing resumes any file.
    #[test]
    fn a_resume_continues_only_the_file_it_was_started_with() {
        let dir = tempfile::tempdir().unwrap();
        let (project, a, b) = (dir.path().join("proj"), dir.path().join("a.yaml"), dir.path().join("b.yaml"));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(&a, "sequence: {}\n").unwrap();
        std::fs::write(&b, "sequence: {}\n").unwrap();
        assert!(resume_check(&project, &b).is_ok(), "nothing noted");
        record(&project, &a, Type::Loop).unwrap();
        assert_eq!(recorded(&project), Some(std::fs::canonicalize(&a).unwrap()));
        assert!(resume_check(&project, &a).is_ok());
        let err = resume_check(&project, &b).unwrap_err().to_string();
        assert!(err.contains("a.yaml") && err.contains("b.yaml"), "{err}");
    }
}

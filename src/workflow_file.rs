//! A workflow file — any name, any place — runs on the LOOP ENGINE, the RUNNER or the RUST INTERPRETER, told apart by its
//! term's shape (`crate::workflow::term`): a top-level `until` (or no term) is the loop engine's, a `seq` of phases the
//! runner's, every other term the Rust interpreter's (`Workflow::run`). One command runs any (`rlt run <file> [<project>]`); a flag of the other engine is an error that says which
//! engine runs the file. A fresh run notes its file in `rlt/private/workflow.json`, so a
//! `--resume` continues the run of that file and no other.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context as _, Result};

/// Which engine runs a workflow file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Loop,
    Runner,
    /// every other term: the Rust interpreter runs it (`Workflow::run`)
    Rust,
}

impl Type {
    /// `loop` or `runner`, as the run record notes it.
    pub fn name(self) -> &'static str {
        match self {
            Type::Loop => "loop",
            Type::Runner => "runner",
            Type::Rust => "rust",
        }
    }

    /// The engine, as messages say it.
    pub fn engine(self) -> &'static str {
        match self {
            Type::Loop => "loop engine",
            Type::Runner => "runner",
            Type::Rust => "Rust interpreter",
        }
    }
}

/// The engine that runs the workflow file at `file`.
pub fn type_of(file: &Path) -> Result<Type> {
    let text = std::fs::read_to_string(file).with_context(|| format!("reading the workflow file {}", file.display()))?;
    Ok(type_of_text(&text))
}

/// [`type_of`] on a file's text; text that is no YAML map runs on the loop engine (whose parser then says what is wrong).
pub fn type_of_text(text: &str) -> Type {
    crate::workflow::term::shape_of_text(text)
}

/// Refuses a flag of the other engine: `given` holds each flag with its engine and whether it was given.
pub fn refuse_foreign_flags(file: &Path, ty: Type, given: &[(&str, Type, bool)]) -> Result<()> {
    match given.iter().find(|(_, of, set)| *set && *of != ty) {
        Some((flag, of, _)) => bail!("`{flag}` is a flag of the {}; {} runs on the {}", of.engine(), file.display(), ty.engine()),
        None => Ok(()),
    }
}

/// Refuses a file of the other engine for a command that takes only `want`'s (`rlt plan`, `rlt evaluate`, `rlt show`).
pub fn require(file: &Path, want: Type, command: &str) -> Result<()> {
    let ty = type_of(file)?;
    if ty != want {
        bail!("{command} takes a workflow of the {}; {} runs on the {}", want.engine(), file.display(), ty.engine());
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

    const LOOP: &str = "workflow: { seq: [w], until: done }\n";
    const PROCESS: &str = "workflow: { seq: [] }\n";

    /// A top-level `until` (or no term) runs on the loop engine, a `seq` of phases on the runner, any other term on the
    /// Rust interpreter.
    #[test]
    fn the_terms_shape_picks_the_engine() {
        assert_eq!(type_of_text(PROCESS), Type::Runner);
        assert_eq!(type_of_text("workflow: { seq: [{ id: p, seq: [] }] }\n"), Type::Runner);
        assert_eq!(type_of_text("workflow: { seq: [{ gate: { question: q } }] }\n"), Type::Rust);
        assert_eq!(type_of_text("workflow: { choice: [a], until: x }\n"), Type::Rust, "a choice's `until` is no loop");
        assert_eq!(type_of_text("workflow: w\n"), Type::Rust);
        assert_eq!(type_of_text(LOOP), Type::Loop);
        assert_eq!(type_of_text("atoms: { w: {} }\n"), Type::Loop, "a file of evaluators and atoms");
        assert_eq!(type_of_text(""), Type::Loop);
        assert_eq!(type_of_text("- a list\n"), Type::Loop);
        assert!(type_of(Path::new("/no/such/file.yaml")).unwrap_err().to_string().contains("/no/such/file.yaml"));
    }

    /// A flag of the other engine is refused, naming the flag and the file's engine; the file's own flags pass.
    #[test]
    fn a_flag_of_the_other_engine_is_refused() {
        let given = |from: bool, max: bool| [("--from", Type::Runner, from), ("--max-sessions", Type::Loop, max), ("--resume", Type::Loop, true)];
        let f = Path::new("x.yaml");
        let err = refuse_foreign_flags(f, Type::Loop, &given(true, false)).unwrap_err().to_string();
        assert_eq!(err, "`--from` is a flag of the runner; x.yaml runs on the loop engine");
        let err = refuse_foreign_flags(f, Type::Runner, &given(false, true)).unwrap_err().to_string();
        assert_eq!(err, "`--max-sessions` is a flag of the loop engine; x.yaml runs on the runner");
        assert!(refuse_foreign_flags(f, Type::Loop, &given(false, true)).is_ok());
        assert!(refuse_foreign_flags(f, Type::Runner, &[("--from", Type::Runner, true)]).is_ok());
    }

    /// A command of one engine refuses a file of the other.
    #[test]
    fn a_command_of_one_engine_refuses_the_other() {
        let dir = tempfile::tempdir().unwrap();
        let (l, p) = (dir.path().join("l.yaml"), dir.path().join("p.yaml"));
        std::fs::write(&l, LOOP).unwrap();
        std::fs::write(&p, PROCESS).unwrap();
        assert!(require(&l, Type::Loop, "rlt plan").is_ok());
        let err = require(&p, Type::Loop, "rlt plan").unwrap_err().to_string();
        assert!(err.starts_with("rlt plan takes a workflow of the loop engine;") && err.ends_with("p.yaml runs on the runner"), "{err}");
    }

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
        record(&project, &a, Type::Loop).unwrap();
        assert_eq!(recorded(&project), Some(std::fs::canonicalize(&a).unwrap()));
        assert!(resume_check(&project, &a).is_ok());
        let err = resume_check(&project, &b).unwrap_err().to_string();
        assert!(err.contains("a.yaml") && err.contains("b.yaml"), "{err}");
    }
}

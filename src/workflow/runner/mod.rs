//! The runner (A-37): one of the two interpreters of a workflow term. `rlt run <file> <project>` runs every shape the
//! loop engine does not (`crate::workflow::term` lowers the term into the [`format::Program`] here): named `seq`s as
//! phases, `each`, `par` lanes, gates, `choice`, the repair, re-entry and refresh. Each [`format::Node`] is an atom of a
//! closed set of kinds (a script, an agent's work evaluated by its postcondition and a critic, a gate, a condition, an
//! exam, a skip) or a container (`each`, `par`), with its prompt, checks, critic and limits as data. The interpreter
//! builds each node into the block rlt already has ([`super::Flow`]); the YAML has no logic of its own. An atom's
//! identity is its id; its step number (its position) and a gate's name are computed from position.
//!
//! `rlt check <file>` validates the file; `rlt show <file> …` prints its numbered steps, its overview, an atom's brief or
//! a report of a project's run.

pub mod agent;
pub mod bases;
pub mod builtin;
pub mod blocks;
pub mod brief;
pub mod cache;
pub mod check;
pub mod contract;
pub mod gate;
pub mod exec;
pub mod declared;
pub mod decider;
pub mod exam;
pub mod form;
pub mod format;
pub mod guide;
pub mod hooks;
pub mod inputs;
pub mod choice;
pub mod lane_files;
pub mod lane_main;
pub mod lane_remote;
pub mod lanes;
pub mod leftovers;
pub mod number;
pub mod overview;
pub mod proc;
pub mod profile;
pub mod report;
pub mod rerun;
pub mod run;
pub mod scenario;
pub mod scripted;
pub mod settings;
pub mod standing;
pub mod template;
pub mod tries;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{anyhow, bail, Result};

/// How `rlt show` is called; what it prints is a process's, read-only.
pub const SHOW_USAGE: &str = "usage: rlt show <file> --list\n       rlt show <file> --overview [--columns <key>,…] [--only-with <key>]\n       \
    rlt show <file> --brief <step> <project>\n       \
    rlt show <file> --report map|timeline|profile <project> [--json] [--since <epoch>] [--current <step>] [--stopped] [--log <file>]";

/// The flags of `rlt show` that take a value, so the file and the project can be told from their values.
const SHOW_VALUED: [&str; 7] = ["--brief", "--report", "--columns", "--only-with", "--since", "--current", "--log"];

/// `rlt show <file> …`: the process's read-only views — its numbered atoms (`--list`), its overview, an atom's brief or a
/// report of a project's run; `args` are the arguments after `show`.
pub fn show(args: &[String]) -> Result<ExitCode> {
    let positional = positionals(args);
    let Some(file) = positional.first().map(PathBuf::from) else { bail!("{SHOW_USAGE}") };
    crate::workflow_file::require(&file, crate::workflow_file::Type::Runner, "rlt show")?;
    let has = |flag: &str| args.iter().any(|a| a == flag);
    if has("--list") {
        let process = format::Program::load(&file).map_err(|e| anyhow!("{}: {e}", file.display()))?;
        let list: Vec<serde_json::Value> = number::number(&process).iter().map(number::Numbered::json).collect();
        println!("{}", serde_json::to_string_pretty(&list)?);
        return Ok(ExitCode::SUCCESS);
    }
    if has("--overview") {
        overview::command(&file, args)?;
        return Ok(ExitCode::SUCCESS);
    }
    let Some(project) = positional.get(1).map(PathBuf::from) else { bail!("{SHOW_USAGE}") };
    if let Some(step) = args.iter().position(|a| a == "--brief").and_then(|i| args.get(i + 1)) {
        return brief::command(&file, &project, step);
    }
    if has("--report") {
        return report::command(&file, &project, args);
    }
    bail!("{SHOW_USAGE}")
}

/// `rlt run <workflow file> --scenario <scenario.yaml>… [--projects <dir>] [--keep]`: plays the scenarios.
pub fn scenarios(file: &Path, files: &[PathBuf], projects: Option<&Path>, keep: bool) -> Result<ExitCode> {
    scenario::play(file, files, projects, keep)
}

/// The arguments that aren't flags or flags' values: the file, then the project.
fn positionals(args: &[String]) -> Vec<String> {
    args.iter().enumerate()
        .filter(|(i, a)| !a.starts_with("--") && (*i == 0 || !SHOW_VALUED.contains(&args[i - 1].as_str())))
        .map(|(_, a)| a.clone()).collect()
}

/// `rlt check <workflow file>`: prints the warnings (`⚠`) and problems one per line and an evaluation JSON last; exit 1
/// when there are problems. The term's evaluator files are looked up in `project`.
pub fn check_command(file: &Path, project: &Path) -> ExitCode {
    let mut problems = check::check(file);
    let (errors, warnings) = crate::check::term::split(crate::check::term::file(file, project));
    problems.extend(errors.iter().map(ToString::to_string));
    let warnings: Vec<String> = warnings.iter().map(ToString::to_string).collect();
    for w in &warnings {
        eprintln!("⚠ {w}");
    }
    for p in &problems {
        eprintln!("{p}");
    }
    let evaluation = serde_json::json!({"met": problems.is_empty(),
        "rationale": if problems.is_empty() { "the workflow file is sound".to_string() } else { problems.join("; ") },
        "problems": problems, "warnings": warnings});
    println!("{evaluation}");
    if problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(1) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The file and the project are the arguments that no flag takes, wherever the flags stand.
    #[test]
    fn the_file_and_the_project_are_the_positional_arguments() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(positionals(&args(&["p.yaml", "--report", "map", "proj", "--json", "--since", "5"])), ["p.yaml", "proj"]);
        assert_eq!(positionals(&args(&["p.yaml", "--brief", "build", "proj"])), ["p.yaml", "proj"]);
    }

    /// `rlt show` reads a workflow of the runner only, and names what it takes.
    #[test]
    fn show_takes_a_process_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("l.yaml");
        std::fs::write(&file, "").unwrap();
        let err = show(&[file.display().to_string(), "--list".into()]).unwrap_err().to_string();
        assert!(err.contains("rlt show takes a workflow of the runner") && err.ends_with("runs on the loop engine"), "{err}");
        std::fs::write(&file, "workflow: { seq: [] }\n").unwrap();
        assert!(show(&[file.display().to_string(), "--list".into()]).is_ok());
        assert!(show(&[file.display().to_string(), "--brief".into(), "x".into()]).unwrap_err().to_string().contains("usage: rlt show"), "no project");
    }
}

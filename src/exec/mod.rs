//! The executor: ONE `.run()` for every workflow, whether Rust built its term or a workflow file said it. A term is run
//! by [`term`] on an [`context::Exec`] (the run: rlt's facade with the library's blocks, [`crate::workflow::Flow`]:
//! history, re-entry, refresh, repair), every shape of it: `seq` (a named one is a phase), `until`, `when`, `choice`,
//! `attempt`, `par` and `each` (lanes in worktrees, [`lanes`]), `import`. Each atom runs by its kind (a script, an
//! agent's task evaluated by its postcondition and a critic, a gate, a condition, an exam, a skip) with its node
//! ([`format::Node`], from [`listing`]): its prompt, checks, critic and limits as data. An atom's identity is its id; its
//! number (its position) and a gate's name are computed from position. A workflow file's run-level keys configure the
//! run ([`config`]); `rlt run <file>` starts it ([`run`]).
//!
//! `rlt check <file>` validates the file ([`check`] for its atoms); `rlt show <file> …` prints its numbered atoms, its
//! overview, an atom's brief or a report of a project's run.

pub mod agent;
pub mod bases;
pub mod builtin;
pub mod blocks;
pub mod brief;
pub mod cache;
pub mod check;
pub mod contract;
pub mod gate;
pub mod commands;
pub mod config;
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
pub mod listing;
pub mod number;
pub mod overview;
pub mod context;
pub mod profile;
pub mod report;
pub mod rerun;
pub mod run;
pub mod scenario;
pub mod scripted;
pub mod settings;
pub mod standing;
pub mod template;
pub mod term;
pub mod tries;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{anyhow, bail, Result};

/// How `rlt show` is called; what it prints is a workflow's, read-only.
pub const SHOW_USAGE: &str = "usage: rlt show <file> --list\n       rlt show <file> --overview [--columns <key>,…] [--only-with <key>]\n       \
    rlt show <file> --brief <step> <project>\n       \
    rlt show <file> --report map|timeline|profile <project> [--json] [--since <epoch>] [--current <step>] [--stopped] [--log <file>]";

/// The flags of `rlt show` that take a value, so the file and the project can be told from their values.
const SHOW_VALUED: [&str; 7] = ["--brief", "--report", "--columns", "--only-with", "--since", "--current", "--log"];

/// `rlt show <file> …`: the workflow's read-only views — its numbered atoms (`--list`), its overview, an atom's brief or a
/// report of a project's run; `args` are the arguments after `show`.
pub fn show(args: &[String]) -> Result<ExitCode> {
    let positional = positionals(args);
    let Some(file) = positional.first().map(PathBuf::from) else { bail!("{SHOW_USAGE}") };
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

    /// `rlt show` reads any workflow file, and names what it takes.
    #[test]
    fn show_takes_a_workflow_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("l.yaml");
        std::fs::write(&file, "workflow: { seq: [w], until: done }\n").unwrap();
        assert!(show(&[file.display().to_string(), "--list".into()]).is_ok());
        assert!(show(&[file.display().to_string(), "--brief".into(), "x".into()]).unwrap_err().to_string().contains("usage: rlt show"), "no project");
    }
}

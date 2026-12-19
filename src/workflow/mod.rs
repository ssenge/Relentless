//! Workflow building blocks on the driver API (A-26 to A-31, A-36): a process of named steps, each a script, an
//! agent's work (discussed first by other agents, if asked) verified by checks and a critic and repaired, a
//! condition, or a human's approval; with a step history, re-entry at a step with a note, and the repair when
//! a step fails. A library over `rlt.run`, `rlt.evaluate`, `rlt.attempt` and `rlt.gate_bool`: no second execution
//! model.
//!
//! A step's key is the first word of its name (`"2.5"` of `"2.5 Resolve bindings"`): what `--from` and
//! `--until` name, and what the history goes by.

mod agent;
mod approval;
mod brief;
mod discussion;
mod flow;
mod git;
mod history;
mod instructions;
pub mod modules;
pub mod process;
pub mod term;
mod review;
mod roles;
pub(crate) mod scratch;
mod task;
mod refresh;
mod repair;

pub use brief::{task, with_lead, with_section};
pub use flow::{Flow, Run, When};
pub use git::{before, changed_since, changes_since, commit, repaired, take_back};
pub use history::{History, DEFAULT as HISTORY};
pub use roles::{Role, RoleSpec, Roles, RolesSpec};
pub use refresh::ReadSet;
pub use task::{Outcome, Task};
pub use repair::{run, SPENT};

/// A step's key: the first word of its name.
pub fn key(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or(name)
}

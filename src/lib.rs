//! Relentless (`rlt`) — a Ralph-loop harness for Claude Code workers.
//!
//! This library crate exposes the harness internals so they can be driven from integration
//! tests (`tests/`) and, in principle, embedded. The `rlt` binary (`main.rs`) is a thin CLI
//! over these modules.
//!
//! # Layout
//!
//! The dependency graph was always a clean acyclic DAG; the flat 30-file layout just hid it.
//! Four groups now make the layering visible, and each one's module doc says what it is for:
//!
//! ```text
//!   core/     what the harness IS          model · stop · engine · evaluator · memory · config
//!   backend/  what agent we DRIVE          backend · stream · worker
//!   os/       processes, signals, reaping  proc · reap · spawns · signals · detach
//!   ui/       read-only views on a run     dashboard · status · serve · localtime
//! ```
//!
//! Everything else sits at the top level because it spans the groups (`exec` runs a term on all
//! four, `session` runs one atom's session) or is a leaf they all lean on (`util`, `paths`, `state`, `bus`, `git`).
//!
//! The pure cores — `core::model`, `core::engine`, `core::stop`, `core::config`, `util`, `paths`,
//! and `git`'s decision logic — are the most valuable to test directly.
//!
//! Everything stays `pub`: the integration tests drive these internals by design. A narrower
//! facade was considered and rejected as YAGNI.

pub mod backend;
pub mod core;
pub mod os;
pub mod ui;

pub mod activity;
pub mod algebra;
pub mod assembly;
pub mod bus;
pub mod capability;
pub mod check;
pub mod context;
pub mod doctor;
pub mod exec;
pub mod driver;
pub mod features;
pub mod git;
pub mod inline;
pub mod images;
pub mod lanes;
pub mod hooks;
pub mod init;
pub mod isolation;
pub mod session;
pub mod metrics;
pub mod observed;
pub mod paths;
pub mod plugin;
pub mod retry;
pub mod problem;
pub mod project;
pub mod protect;
pub mod registry;
pub mod report;
pub mod schema;
pub mod skills;
pub mod state;
pub mod summary;
pub mod usage;
pub mod util;
pub mod wiki;
pub mod workflow;
pub mod workflow_file;

/// Everything a Rust driver needs from one `use relentless::prelude::*;`.
///
/// This is the ONE curated surface in an otherwise no-facade crate, and it earns the exception:
/// a driver is written by a human against a documented API, not by a test reaching into internals,
/// and `Isolation`/`Limits`/`Evaluation` live three different modules apart because of where the
/// HARNESS needs them, not where a driver would look.
///
/// ⚠ It re-exports the SHIPPED types rather than driver-local twins. There is exactly one
/// [`Limits`](crate::core::config::Limits), one [`Isolation`](crate::isolation::Isolation), one
/// [`Evaluator`](crate::core::model::Evaluator) and one [`Evaluation`](crate::core::model::Evaluation) in rlt; a
/// second definition on the driver path would be a split-brain waiting to drift.
pub mod prelude {
    pub use crate::core::config::Limits;
    pub use crate::core::model::{Evaluator, EvaluatorCtx, Evaluation};
    pub use crate::core::ratchet::{Direction, AttemptState, Ratchet};
    pub use crate::core::vars::render;
    pub use crate::core::asks::Ask;
    pub use crate::driver::{Relentless, Agent, Effort, Fatal, Current, Group, OnRegression, Opts};
    pub use crate::isolation::Isolation;
    pub use crate::metrics::{Combine, MetricEvaluator, Scope, ScoreEvaluator, Stat};
    pub use crate::algebra::{attempt, block, choice, condition, each, evaluator, exam, gate, import, par, script, seq, skip, task,
                             when, Condition, Invariant, Module, Outcome, Role, Slots, Workflow};
}

/// `#[relentless::main]` on `fn main() -> Workflow` (rlt runs the workflow it returns) or `fn main() -> Outcome` (direct
/// style): the program runs on the project in the current directory, `?` passes an ending on, and how it ended is the
/// run's ending and the process's exit code.
pub use relentless_macros::main;

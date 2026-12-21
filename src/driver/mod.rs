//! The run a [`Workflow`](crate::algebra::Workflow) runs on: [`Relentless`], the engine's calls on one project (a session,
//! an attempt, an evaluation, a fork, a merge, a human's answer), which the executor of a term ([`crate::exec`]) runs its atoms on.
//! A program does not hold one: [`current`] opens the project for it and `#[relentless::main]` ends the run. A program
//! with run settings of its own (limits, isolation, a ruler) builds one and makes it current ([`Relentless::enter`]); the
//! tests of the engine drive its calls directly.
//!
//! Run end is `Drop for Relentless`: the ledger, `state.json` and the unattempted-span warning are written there.
//! ⛔ rlt never auto-merges an unattempted span and never auto-rolls it back — it names the branch and the `git merge`
//! that lands it, and leaves the call to the operator.
//!
//! [`Atom`] is the session an agent atom runs, lowered from it (as the executor makes an atom's `Node` of a term): what
//! `task(..)` says, filled with the run's defaults. `Evaluator` and `Evaluation` are the shipped [`crate::core::model`]
//! types, one definition of an evaluator whichever path built it.

pub mod current;
mod facade;
pub(crate) mod locked;
mod group;
mod atom;
mod types;

pub use current::Current;
pub use facade::{Relentless, PosFrame};
pub(crate) use facade::file_evaluator;
pub use group::{Group, GroupEvaluation};
pub use atom::Atom;
pub use types::{
    Agent, AgentSession, Effort, Fatal, AttemptFailure, AttemptOutcome, Landing, OnRegression, Opts, AtomOutcome,
};

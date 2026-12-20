//! The demo in Rust: an agent fixes `add.py` until the tests pass and it reads well (at most three rounds), then a human
//! approves. `examples/demo/workflow.yaml` is the same workflow as a file. Its prompt and evaluators are in
//! `examples/demo/`, the folder of this file's name; the project is the current directory (a git repository holding
//! `add.py`, as `examples/demo/projects/demo/`):
//!   cd <project> && cargo run --manifest-path <relentless>/Cargo.toml --example demo            # direct style
//!   cd <project> && cargo run --manifest-path <relentless>/Cargo.toml --example demo -- term    # one term

use relentless::prelude::*;

/// The agent's work: `prompts/fix.md`, writing only `add.py`, again until `tests` is met and `readability` gives 80.
pub fn fix() -> Workflow {
    agent("prompts/fix.md").writes("add.py").until("tests AND readability >= 80").max(3)
}

/// The human's decision.
pub fn approve() -> Workflow {
    gate("Approve the change to add.py?")
}

#[relentless::main]
fn main() -> Outcome {
    if std::env::args().any(|a| a == "term") {
        return (fix() >> approve()).run();
    }
    fix().run()?;
    approve().run()
}

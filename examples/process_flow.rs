//! The README's process workflow, in Rust: the same atoms as `examples/hello/process.yaml` (an agent atom with an evaluator and a
//! critic, then a human's approval), written with the building blocks the runner itself is made of.
//!
//! Run it in a git repository that holds `add.py` and `tools.yaml` (copy `examples/hello/projects/demo`):
//!     cargo run --example process_flow          (the approval waits for `rlt answer`)

use relentless::prelude::*;
use relentless::workflow::{self, Flow, Roles, Run, Assignment};
use std::path::Path;

fn main() -> std::process::ExitCode {
    workflow::run(drive)
}

fn drive() -> Result<(), Fatal> {
    let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello");   // the workflow's prompts/ and evaluators/
    let args: Vec<String> = std::env::args().skip(1).collect();
    let roles = Roles::load("tools.yaml".as_ref(), &["worker", "critic"])?;     // which agent works, which one reviews
    let flow = Flow::new(Relentless::open_with(".", Opts::default())?, Run::from_args(&args)?).history("reports/steps.jsonl");

    let fix = Assignment::new(roles.atom("worker", "1 Fix add.py", home.join("prompts/fix.md").display().to_string()))
        .check(Evaluator::script("tests", home.join("evaluators/tests.sh")))       // must be met
        .critic(roles.evaluator("critic", "fix-review", home.join("evaluators/fix-review.md")))   // a second agent reviews
        .repairs(2);
    flow.assign(&fix)?;
    flow.approval("2 Approve", "add.py", "Approve the fix to add.py?", "decisions.md", &[])?;   // a human decides
    Ok(())
}

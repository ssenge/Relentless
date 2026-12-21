//! The README's loop workflow, in Rust: an agent fixes `add.py`, an evaluator Relentless runs itself decides whether it
//! is fixed, and a round is kept only when nothing regressed. The same job as `rlt run` with the three-line workflow file
//! of the README.
//!
//! Run it in a git repository that holds `add.py` and `rlt/evaluators/tests.sh` (copy `examples/hello/projects/demo` and
//! move `examples/hello/evaluators/tests.sh` to `rlt/evaluators/`):   cargo run --example fix_add

use relentless::prelude::*;

#[relentless::main]
fn main() -> Outcome {
    let fix = task("Fix add.py so that `python3 add.py` prints 3. Change only add.py.").id("fix");
    match fix.until(evaluator("tests")).max(5).run() {
        Err(Fatal::Unmet(_)) => block("add.py is still wrong after five rounds: a human is needed").run(),
        done => done,
    }
}

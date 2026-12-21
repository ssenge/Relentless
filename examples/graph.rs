//! The README's graph workflow: control flow no workflow file can say. Up to three tries at the fix; after each, a quick
//! evaluator and then a slow one (`&&` never runs the slow evaluator on a try the quick one rejected); when none passes,
//! a human is asked. It is a Rust program: any `if`, `for`, `match` or library works the same way.
//!
//! Run it in a git repository that holds `add.py` and `rlt/evaluators/{tests,no_literal}.sh` (the demo project of
//! `examples/hello`, its evaluators moved to `rlt/evaluators/`):   cargo run --example graph

use relentless::prelude::*;

#[relentless::main]
fn main() -> Outcome {
    let fix = task("Fix add.py so that `python3 add.py` prints 3 by adding the numbers. Change only add.py.").id("fix");
    let (quick, slow) = (evaluator("tests"), evaluator("no_literal"));   // in a real project: the full suite
    for _ in 0..3 {
        fix.run()?;
        if quick.met()? && slow.met()? {
            return Ok(());
        }
    }
    block("none of three tries passed: a human is needed").run()
}

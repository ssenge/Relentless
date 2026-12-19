//! The README's loop workflow, in Rust: an agent fixes `add.py`, an evaluator Relentless runs itself decides whether it is fixed, a
//! failed attempt goes back with its reason, and the work is kept only when the evaluator is met. The same job as `rlt run` with
//! the three-line workflow file of the README.
//!
//! Run it in a git repository that holds `add.py` and `rlt/evaluators/tests.sh` (copy `examples/hello/projects/demo` and move
//! `examples/hello/evaluators/tests.sh` to `rlt/evaluators/`):   cargo run --example fix_add

use relentless::prelude::*;

fn main() -> std::process::ExitCode {
    relentless::driver::run(|| {
        let rlt = Relentless::open(".")?;
        let tests = Evaluator::script("tests", "rlt/evaluators/tests.sh");
        let fix = Atom::new("fix").prompt("Fix add.py so that `python3 add.py` prints 3. Change only add.py.");

        let mut news = "This is the first attempt.".to_string();
        for attempt in 1..=5 {
            rlt.check_limits()?;
            rlt.run(&fix.clone().news(news))?;      // a fresh agent session, staged on its own branch
            let evaluation = rlt.evaluate(&tests);      // Relentless runs the evaluator, never the agent
            if evaluation.met() {
                rlt.attempt()?;                         // the attempt: the work is kept (the branch is merged)
                return Ok(());
            }
            news = format!("Attempt {attempt} did not pass: {}", evaluation.rationale);   // the reason goes back
        }
        rlt.block("add.py is still wrong after five attempts: a human is needed")?;
        Ok(())
    })
}

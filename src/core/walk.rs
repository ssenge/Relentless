//! The YAML walk (RUST_API §11.2) — the whole of the YAML path's flow, in ~30 lines.
//!
//! ```text
//! for entry in the walk's entries:     # laps forever, until the workflow's `until` or a ceiling
//!     for _ in 0 .. entry.reps():      # until+max / once
//!         dispatch(entry.step)
//!         if entry.until and eval(entry.until): break
//!     else if entry.until: ABORT       # `max` spent, condition never held — a broken contract
//! ```
//!
//! This is the ONLY execution model in the tree: it dispatches through the SAME primitive a Rust
//! driver's `rlt.run()` calls — one primitive, two drivers over it. The hand-written lexer +
//! parser + branching cursor that used to read the terse line syntax is gone (BUILD.md §4 row 13).
//! There is no `if:` either (owner simplification, 2026-08-04, §14.14), so a lap ALWAYS dispatches:
//! the old "a lap ended with every branch false" refusal is unrepresentable here rather than
//! guarded — which is why deleting it was safe.
//!
//! The walk is written as a cursor rather than as literal nested `for`s because the caller is the
//! handler pipeline: `PickAtom` asks for ONE atom name per session and everything between two
//! dispatches (the worker, the evaluators, the attempt) happens in between. `until` is therefore evaluated
//! at the top of the next lap — after the dispatch it is verifying, which is the same order the
//! pseudo-code above reads in.

use crate::core::config::WalkEntry;
use anyhow::{bail, Result};

/// A cursor over `sequence.atoms` yielding ONE atom name per call, wrapping forever (§5.5).
/// The `until` expression is evaluated by a caller-supplied closure, so the walk stays free of
/// evaluator state.
pub struct Walk {
    entries: Vec<WalkEntry>,
    idx: usize,
    /// dispatches of `entries[idx]` so far in this visit.
    reps: u32,
}

impl Walk {
    pub fn new(entries: Vec<WalkEntry>) -> Self {
        Walk { entries, idx: 0, reps: 0 }
    }

    /// The next atom to dispatch. `eval` decides an `until` expression.
    ///
    /// Errors only on an EMPTY entry list, which never reaches here on either path — a driver
    /// project's atoms arrive through `ctx.next_atom` (`PickAtom` takes it first) and `rlt run`
    /// needs a list. It bails rather than indexing into nothing.
    pub fn next_atom(&mut self, eval: &mut impl FnMut(&str) -> Result<bool>) -> Result<String> {
        if self.entries.is_empty() {
            bail!("the workflow is empty — `rlt run` needs at least one atom in the `seq` of its `until`");
        }
        loop {
            if self.idx >= self.entries.len() {
                self.idx = 0; // wrap
            }
            let e = &self.entries[self.idx];
            // `until` is checked only AFTER a dispatch — a condition that is already true at the
            // top of a lap still buys one session, exactly as `repeat … until` reads.
            let converged = match (&e.until, self.reps) {
                (Some(c), r) if r > 0 => eval(c)?,
                _ => false,
            };
            // `max` bounds `until`; a plain entry runs once. `assemble` refuses `until` without `max`
            // and a `max` below 1 — so `cap >= 1` always, and an entry carrying an `until` is bounded
            // by exactly its `max`.
            let cap = e.max.unwrap_or(1);
            if converged {
                self.idx += 1;
                self.reps = 0;
                continue;
            }
            if self.reps >= cap {
                // ⛔ `max` BOUNDS an `until`; it does not SATISFY it. An entry that burns its whole
                // budget without the condition ever holding has FAILED, and the walk says so —
                // `PickAtom` turns this into an abort carrying the reason.
                //
                // Advancing here (what this did until 2026-08-05) made exhaustion and convergence
                // take the SAME branch, so a bound blown was indistinguishable from a bound
                // respected. A real run spent three `survey` sessions against an evaluator that was
                // timing out, moved on as if it had converged, and the only trace was one log line.
                if let Some(cond) = &e.until {
                    bail!("atom `{}` exhausted `max: {cap}` without `until: {cond}` ever holding", e.atom);
                }
                self.idx += 1;
                self.reps = 0;
                continue;
            }
            self.reps += 1;
            return Ok(e.atom.clone());
        }
    }

    /// Where the walk stands after its last dispatch: `(entry index, dispatches of it so far)`.
    /// `rlt run --resume` records it on every atom of the call ledger.
    pub fn position(&self) -> (usize, u32) {
        (self.idx, self.reps)
    }

    /// Put the walk back where a previous process left it, right after it dispatched `step`.
    ///
    /// Restoring the position is exact where replaying the dispatches is not: which way an
    /// `until:` went is not on record, and both answers can yield the same next atom with different
    /// repetition counts. ⛔ A position that does not name `step` means `sequence.steps` changed
    /// since the ledger was written — refused, like the driver's `resume DIVERGED`.
    pub fn seek(&mut self, idx: usize, reps: u32, step: &str) -> Result<()> {
        match self.entries.get(idx) {
            Some(e) if e.atom == step && reps >= 1 => {
                (self.idx, self.reps) = (idx, reps);
                Ok(())
            }
            _ => bail!(
                "resume DIVERGED: the ledger recorded step `{step}` at sequence entry {idx}, but \
                 `sequence.steps` has {} there — the sequence changed since the run was interrupted.\n  \
                 Re-run WITHOUT --resume to start fresh, or restore the workflow file that wrote it.",
                self.entries.get(idx).map(|e| format!("`{}`", e.atom)).unwrap_or_else(|| "nothing".into())
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(step: &str, until: Option<&str>, max: Option<u32>) -> WalkEntry {
        WalkEntry { atom: step.into(), until: until.map(String::from), max }
    }

    /// The dispatch order, with no condition to evaluate.
    fn plain(w: &mut Walk, n: usize) -> Vec<String> {
        (0..n).map(|_| w.next_atom(&mut |_| Ok(false)).unwrap()).collect()
    }

    /// TODAY'S ORDER, REPRODUCED: a bare list dispatches each entry once per lap and wraps forever
    /// — what a bare `NAME` line did under the retired parser.
    #[test]
    fn a_plain_list_laps_forever_in_order() {
        let mut w = Walk::new(vec![entry("plan", None, None), entry("build", None, None)]);
        assert_eq!(plain(&mut w, 5), vec!["plan", "build", "plan", "build", "plan"]);
    }

    /// `until` + `max`: repeat until the condition holds …
    #[test]
    fn until_stops_repeating_as_soon_as_the_condition_holds() {
        let mut w = Walk::new(vec![entry("fix", Some("green"), Some(8)), entry("ship", None, None)]);
        // one dispatch happens before the condition is ever consulted (`repeat … until`), so a
        // condition true from the start still buys exactly one session.
        assert_eq!(w.next_atom(&mut |_| Ok(true)).unwrap(), "fix");
        assert_eq!(w.next_atom(&mut |_| Ok(true)).unwrap(), "ship");
    }

    /// … and blowing through `max` without ever converging is an ERROR, not a silent advance to the
    /// next entry. The bound is a CONTRACT: a run that spends it and still has not met the condition
    /// has failed the entry, and must say so rather than lap on looking identical to a success.
    #[test]
    fn exhausting_max_without_converging_aborts() {
        let mut w = Walk::new(vec![entry("fix", Some("green"), Some(3)), entry("ship", None, None)]);
        assert_eq!(plain(&mut w, 3), vec!["fix", "fix", "fix"], "it still gets its full `max`");
        let err = w.next_atom(&mut |_| Ok(false)).unwrap_err().to_string();
        assert!(err.contains("exhausted `max: 3`"), "the bound is named: {err}");
        assert!(err.contains("green"), "…and so is the condition that never held: {err}");
    }

    /// The condition is re-evaluated between dispatches, not sampled once.
    #[test]
    fn until_is_evaluated_after_every_dispatch() {
        let mut w = Walk::new(vec![entry("fix", Some("green"), Some(8)), entry("ship", None, None)]);
        let mut answers = [false, true].into_iter();
        let got: Vec<String> = (0..3)
            .map(|_| w.next_atom(&mut |_| Ok(answers.next().unwrap_or(false))).unwrap())
            .collect();
        assert_eq!(got, vec!["fix", "fix", "ship"]);
    }

    /// An `until` that errors (a broken expression) surfaces to the caller rather than being read
    /// as "not converged" — the loop turns it into an abort with the message attached.
    #[test]
    fn an_eval_error_propagates() {
        let mut w = Walk::new(vec![entry("fix", Some("boom"), Some(2))]);
        w.next_atom(&mut |_| Ok(false)).unwrap();
        let err = w.next_atom(&mut |_| anyhow::bail!("bad expression")).unwrap_err().to_string();
        assert!(err.contains("bad expression"), "got: {err}");
    }

    /// `seek` restores the exact position a previous process recorded — the repetition count
    /// included, which decides when `max` runs out — and refuses one the sequence cannot have made.
    #[test]
    fn seek_restores_a_recorded_position_and_refuses_a_changed_sequence() {
        let entries = vec![entry("fix", Some("green"), Some(3)), entry("ship", None, None)];
        let mut first = Walk::new(entries.clone());
        plain(&mut first, 2);
        let (idx, reps) = first.position();
        assert_eq!((idx, reps), (0, 2));

        let mut resumed = Walk::new(entries.clone());
        resumed.seek(idx, reps, "fix").unwrap();
        assert_eq!(plain(&mut resumed, 1), vec!["fix"], "the third and last `fix`");
        assert!(resumed.next_atom(&mut |_| Ok(false)).is_err(), "…after which `max: 3` is spent, as in the original");

        let err = Walk::new(entries.clone()).seek(0, 2, "ship").unwrap_err().to_string();
        assert!(err.contains("DIVERGED") && err.contains("`fix`"), "{err}");
        assert!(Walk::new(entries).seek(7, 1, "fix").is_err(), "an entry that no longer exists");
    }

    /// A driver project never reaches the walk; if it somehow does, it must bail, not panic.
    #[test]
    fn an_empty_walk_bails_instead_of_indexing_nothing() {
        let err = Walk::new(vec![]).next_atom(&mut |_| Ok(false)).unwrap_err().to_string();
        assert!(err.contains("at least one atom"), "got: {err}");
    }
}

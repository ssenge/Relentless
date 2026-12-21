//! An agent atom's run (A-26, A-29): refresh or not, a script first, the brief, the session, then the checks and
//! the critic, and repair rounds until they are met, the worker can't fix it, or the critic's round is spent.
//! Every session starts fresh: what an atom knows is in its brief and the project's files, never in an earlier
//! session.

use super::brief::{stopped_section, with_lead, with_section};
use super::flow::{Flow, When};
use super::git::changes_since;
use super::refresh::Refresh;
use super::review::{cannot_fix, focused, self_checked, stuck, with_rubric, with_task, Earlier};
use super::assignment::{Outcome, Assignment};
use crate::core::model::{Evaluator, Evaluation};
use crate::driver::{Fatal, AttemptOutcome, Landing, Atom};

/// Repair rounds a critic's points get: what it still sees after that is for the humans at the next approval.
const CRITIC_ROUNDS: usize = 1;
/// How much of the changes since its result a refreshing atom gets in its brief.
const DIFF_LIMIT: usize = 12_000;
/// The kinds of an agent atom's met result a refresh stands on.
const RESULTS: &[&str] = &["done", "unchanged"];

/// The evaluators of one atom: the after-hooks and checks in order, then the critic.
struct Evaluators<'a> {
    flow: &'a Flow,
    name: &'a str,
    checks: &'a [Evaluator],
    critic: Option<&'a Evaluator>,
}

impl Evaluators<'_> {
    /// The atom's evaluation, and whether it is the critic's; `earlier` narrows the critic to its last points.
    fn review(&self, earlier: Option<&Earlier>) -> Result<(Evaluation, bool), Fatal> {
        if let Err(why) = self.flow.check(self.name, When::After) {
            return Ok((Evaluation::binary(false).with_rationale(why), false));
        }
        let mut last = None;
        for check in self.checks {
            let evaluation = self.flow.evaluate(check);
            if !evaluation.met() {
                return Ok((evaluation, false));
            }
            last = Some(evaluation);
        }
        let Some(critic) = self.critic else {
            let taken = || Evaluation::binary(true).with_rationale("no critic: the checks evaluator it alone");
            return Ok((last.unwrap_or_else(taken), false));
        };
        let critic = match earlier.filter(|e| e.by_critic) {
            Some(e) => focused(self.flow, critic, e)?,
            None => critic.clone(),
        };
        let evaluation = self.flow.evaluate(&critic);
        // a critic that failed to run has no point to keep for the next approval: the result is not graded
        let by_critic = evaluation.error().is_none();
        Ok((evaluation, by_critic))
    }
}

/// Why an evaluation grades nothing, if it doesn't: its evaluator failed to run (rlt asked it twice). Never met: an atom
/// nobody graded goes to the repair, not on.
fn not_graded(evaluation: &Evaluation) -> Option<String> {
    evaluation.error().map(|e| format!("not graded, its evaluator failed to run: {e}"))
}

/// Whether an atom that may refresh runs again.
enum Rerun {
    /// refreshed: it doesn't run
    Not,
    /// it runs, on the commit of its result when it adjusts that result (what it reads changed), or none: its task whole
    On(Option<String>),
}

/// What an atom's `first` script left for its worker.
enum First {
    None,
    Done,
    Rest(String),
}

impl Flow {
    /// Runs an agent atom (A-26) and says what it came to; a failed atom goes to the repair or ends the run.
    /// A result it gives keeps what the atom was told, so a later call can say how its instructions changed.
    pub fn assign(&self, t: &Assignment) -> Result<Outcome, Fatal> {
        let told = super::brief::prompt_of(&self.absolute(&t.step)).ok();
        let changed = told.as_deref().filter(|_| !self.run.reset)
            .and_then(|now| super::instructions::changed(self.project(), &self.key_of(&t.name()), now));
        let outcome = self.carried(t, changed.as_deref())?;
        if let (Outcome::Done | Outcome::Unchanged | Outcome::Refreshed, Some(now)) = (&outcome, &told) {
            super::instructions::keep(self.project(), &self.key_of(&t.name()), now);
        }
        Ok(outcome)
    }

    /// [`Flow::assign`] with `changed`, how the atom's instructions changed since its result in place.
    fn carried(&self, t: &Assignment, changed: Option<&str>) -> Result<Outcome, Fatal> {
        let name = t.name();
        if !self.runs(&name)? {
            return Ok(Outcome::NotReached);
        }
        // only an atom that names what it reads can tell a refresh from a new task: one without inputs runs it whole
        let since = match t.inputs.as_ref().and_then(|_| self.refreshing(&name, RESULTS)) {
            Some(commit) => match self.refresh_or_rerun(t, &name, commit, changed.is_some()) {
                Rerun::Not => return Ok(Outcome::Refreshed),
                Rerun::On(since) => since,
            },
            None => None,
        };
        // re-entered here with a decision: the atom adjusts its result to it like a refresh, unchanged where it doesn't concern it
        let adjusts = since.is_some() || self.decided_here(&name);
        if let Err(why) = self.check(&name, When::Before) {
            self.recover(&name, &why, &|| Ok(self.check(&name, When::Before).err()))?;
        }
        let step = self.absolute(&t.step);
        let critic = t.critic.as_ref().map(|c| with_task(self, &self.absolute_evaluator(c), &t.critic_context, &step))
            .transpose()?;
        let evaluators = Evaluators { flow: self, name: &name, checks: &t.checks, critic: critic.as_ref() };
        let watched: Vec<String> = t.inputs.iter().chain(&t.outputs).flatten().cloned().collect();
        let base = self.lead(&name, &step, since.as_deref(), &watched, changed)?;
        let base = match self.first(&name, t, &evaluators)? {
            First::Done => return Ok(Outcome::Done),
            First::Rest(rest) => with_section(&base, &rest)?,
            First::None => base,
        };
        // a refresh adjusts a result the discussion already shaped
        let base = if adjusts { base } else { self.discussed(&name, &base, t)? };
        let cannot = self.scratch(&format!("{}-cannot-fix.md", self.key_of(&name)))?;
        let rubric = t.critic.as_ref().map(|c| self.absolute_evaluator(c));
        let step = self.briefed(&name, &base, t, rubric.as_ref(), &cannot)?;
        // the checks marked `inline` also run at the worker's own stop (the attempt still holds them)
        let step = t.checks.iter().filter(|c| c.inline.is_some()).fold(step, |s, c| s.inline(&self.absolute_evaluator(c)));
        let landed = self.run(&step)?.landed;
        // nothing changed, and its checks still met: its result stands as it was
        if landed == Landing::Nothing && adjusts && self.postcondition(&t.checks).is_none() {
            self.attempt()?;
            self.record(&name, "unchanged", true, "ran again over its result and changed nothing: what changed didn't concern it");
            return Ok(Outcome::Unchanged);
        }
        // a fault a later atom found must change the result; a decision may not concern it (then it refreshes)
        if landed == Landing::Nothing && self.run.from.as_deref() == Some(self.key_of(&name).as_str()) && self.run.note.is_some()
            && !self.run.decided {
            return self.unmet(&name, t.climbs, "the re-entered atom changed nothing, so its note wasn't carried out (a note that only \
                              informs, asking for no change, goes with `--decided`)",
                              Some(&evaluators));
        }
        self.repaired(&name, &step, (t.repairs, t.climbs), &evaluators, &cannot)
    }

    /// The refresh check of atom `name`, which may refresh over its result at `commit` ([`Flow::refreshing`]). An atom
    /// whose instructions `changed` runs again on its result.
    fn refresh_or_rerun(&self, t: &Assignment, name: &str, commit: String, changed: bool) -> Rerun {
        if changed {
            self.record(name, "stale", false, "its instructions changed since its result: it runs again");
            return Rerun::On(Some(commit));
        }
        // a resume replays the session the atom ran then, on the files of then
        if self.replays_run(t.step.name.as_deref().unwrap_or(name)) {
            return Rerun::On(Some(commit));
        }
        match self.refresh_check(name, &commit, t.read_set(), &|| self.postcondition(&t.checks)) {
            Refresh::Refreshed => Rerun::Not,
            Refresh::Changed => Rerun::On(Some(commit)),
            Refresh::Unmet => Rerun::On(None),
        }
    }

    /// Whether the run re-entered at atom `name` with a decision (`--decided`), and this is its first call.
    fn decided_here(&self, name: &str) -> bool {
        self.run.decided && self.run.from.as_deref() == Some(self.key_of(name).as_str()) && !self.again(name)
    }

    /// Whether this run already gave a result of atom `name`: a call after it is for something new, unlike a
    /// choice's next try, which continues an attempt that ended unmet.
    fn again(&self, name: &str) -> bool {
        self.log().gave(name)
    }

    /// The atom with what is new leading its brief: how its instructions changed since its result (`changed`),
    /// then the changes to what it reads and writes (`inputs`) since its result, or the note at `--from`.
    fn lead(&self, name: &str, step: &Atom, since: Option<&str>, inputs: &[String], changed: Option<&str>)
            -> Result<Atom, Fatal> {
        let news: Vec<String> = changed.map(super::instructions::section).into_iter()
            .chain(self.news(name, since, inputs)).collect();
        if news.is_empty() { Ok(step.clone()) } else { with_lead(step, &news.join("\n\n")) }
    }

    /// What is new for atom `name` besides its instructions: the changes to its `inputs` since its result, or the
    /// note at `--from`.
    fn news(&self, name: &str, since: Option<&str>, inputs: &[String]) -> Option<String> {
        if let Some(commit) = since {
            let mut skip = vec!["rlt".to_string()];
            skip.extend(self.own.iter().cloned());
            let (stat, diff) = changes_since(self.project(), commit, inputs, &skip, DIFF_LIMIT);
            return Some(format!(
                "## Since your last result\n\nYou did this task before, and your result is in place. Since then, \
                 these changes were made to what it reads or writes:\n\n```\n{stat}\n```\n\n```diff\n{diff}\n```\n\nAdjust your \
                 result only where these changes require it, and change nothing else. If they don't concern your \
                 result, change nothing at all and finish."));
        }
        let at = self.run.from.as_deref() == Some(self.key_of(name).as_str()) && !self.again(name);   // the note is the first call's
        match &self.run.note {
            Some(note) if at && self.run.decided => Some(format!(
                "## Decided since your result\n\nYou did this task before, and your result is in place. Since then, \
                 humans decided what follows. Adjust your result only where it requires, and change nothing else. \
                 If it doesn't concern your result, change nothing at all and finish.\n\n{note}")),
            Some(note) if at => Some(format!(
                "## Note from a later atom\n\nYou already did this task; a later atom found the problem below in \
                 your result. Fix it, and change nothing else.\n\n{note}")),
            _ => None,
        }
    }

    /// Runs the atom's `first` script: what it wrote is committed; when it leaves nothing and the evaluators are
    /// met, the atom is done without a session; otherwise the worker gets what is left.
    fn first(&self, name: &str, t: &Assignment, evaluators: &Evaluators) -> Result<First, Fatal> {
        let Some(script) = &t.first else { return Ok(First::None) };
        let evaluation = self.evaluate(script);
        super::git::commit(self.project(), &["."], &format!("{name}: its script"))?;
        let rest = |said: &str| First::Rest(format!(
            "## What a script did\n\nA script did what it could and wrote it into this atom's results: keep it, \
             and do only what is left. It says: {said}"));
        if let Some(error) = evaluation.error() {
            return Ok(rest(&format!("it failed, so all of it is yours: {error}")));
        }
        if !evaluation.met() {
            return Ok(rest(evaluation.rationale()));
        }
        let (verified, _) = evaluators.review(None)?;
        if !verified.met() {
            return Ok(rest(&format!("{}; but the check says: {}", evaluation.rationale(), verified.rationale())));
        }
        self.record(name, "done", true, &format!("without a session: {}; {}", evaluation.rationale(), verified.rationale()));
        self.flush()?;
        Ok(First::Done)
    }

    /// The worker's brief: the task and what leads it, the driver's sections, the critic's rubric (`critic` as
    /// written: the task it would repeat is already above), the checks to run, and the way out when it can't
    /// fix a failure.
    fn briefed(&self, name: &str, base: &Atom, t: &Assignment, critic: Option<&Evaluator>, cannot: &std::path::Path)
               -> Result<Atom, Fatal> {
        let mut step = base.clone();
        for section in &t.sections {
            step = with_section(&step, section)?;
        }
        if let Some(critic) = critic {
            step = with_rubric(&step, critic)?;
        }
        step = with_section(&step, &stopped_section(self.project(), base.name.as_deref().unwrap_or(name)))?;
        let checks: Vec<Evaluator> = self.hook_evaluators(name, When::After).into_iter().chain(t.checks.iter().cloned()).collect();
        with_section(&self_checked(&step, &checks)?, &cannot_fix(cannot))
    }

    /// Evaluator, repair, evaluator again: up to `repairs` rounds, one of them the critic's.
    fn repaired(&self, name: &str, step: &Atom, (repairs, climbs): (usize, bool), evaluators: &Evaluators,
                cannot: &std::path::Path)
                -> Result<Outcome, Fatal> {
        let (mut evaluation, mut by_critic) = evaluators.review(None)?;
        let (mut previous, mut critic_rounds): (Option<String>, usize) = (None, 0);
        for round in 1..=repairs {
            if evaluation.met() || (by_critic && critic_rounds == CRITIC_ROUNDS) {
                break;
            }
            // a repair round can't fix an evaluator that doesn't run
            if let Some(why) = not_graded(&evaluation) {
                return self.unmet(name, climbs, &why, Some(evaluators));
            }
            // what blocks the check lies in another atom's result: no repair round of this worker's can move it
            if let Some(blocker) = &evaluation.blocked_by {
                return self.unmet(name, climbs, &format!("blocked by {blocker}: {}", evaluation.rationale()),
                                  Some(evaluators));
            }
            critic_rounds += usize::from(by_critic);
            if let Some(why) = stuck(cannot, evaluation.rationale(), by_critic, previous.as_deref()) {
                return self.unmet(name, climbs, &why, Some(evaluators));
            }
            previous = Some(evaluation.rationale().to_string());
            (evaluation, by_critic) = self.repair(name, step, round, (&evaluation, by_critic), evaluators)?;
        }
        // a worker given no repair round can't answer the critic: its point lies in an earlier atom's result,
        // which the repair finds; after a worker tried, what the critic still sees is for the next approval
        if !evaluation.met() && by_critic && repairs > 0 {
            return self.accepted(name, evaluation.rationale());
        }
        if !evaluation.met() {
            let why = not_graded(&evaluation).unwrap_or_else(|| evaluation.rationale().to_string());
            return self.unmet(name, climbs, &why, Some(evaluators));
        }
        self.keep(name)?;
        self.record(name, "done", true, evaluation.rationale());
        Ok(Outcome::Done)
    }

    /// One repair round: a fresh session fixes the points (or disputes one), then the review.
    fn repair(&self, name: &str, step: &Atom, round: usize, (evaluation, by_critic): (&Evaluation, bool), evaluators: &Evaluators)
              -> Result<(Evaluation, bool), Fatal> {
        self.info(&format!("{name}: not met yet, round {}: {}", round + 1, evaluation.rationale()));
        self.record(name, "round", false, evaluation.rationale());
        let disputed = self.scratch(&format!("{}-disputes-{round}.md", self.key_of(name)))?;
        self.run(&with_lead(step, &format!(
            "## Review to address\n\nYou already did this task; a reviewer checked your result and found the \
             points below. Fix each point that is right, and change nothing else. If you are sure a point is \
             wrong, leave it unchanged and write the point with your reason, in one sentence, to {}. A point \
             the reviewer repeats after reading your reason must be fixed: the reviewer has weighed your \
             reason and still sees the issue.\n\n{}", disputed.display(), evaluation.rationale()))?)?;
        let disputes = std::fs::read_to_string(&disputed).unwrap_or_default();
        evaluators.review(Some(&Earlier { round, points: evaluation.rationale().to_string(), disputes, by_critic }))
    }

    /// The critic still sees a point after its round: the work is kept, the point recorded and returned.
    fn accepted(&self, name: &str, point: &str) -> Result<Outcome, Fatal> {
        self.info(&format!("{name}: kept; the reviewer's open point is for the next approval: {point}"));
        self.keep(name)?;
        self.record(name, "accepted", false, point);
        self.record(name, "done", true, point);
        Ok(Outcome::Accepted(point.to_string()))
    }

    /// Lands the atom's work on the base branch.
    fn keep(&self, name: &str) -> Result<(), Fatal> {
        // inside a `choice` or an `attempt`, the combinator decides what is kept
        if self.spans.get() > 0 {
            return Ok(());
        }
        match self.attempt()? {
            AttemptOutcome::Kept | AttemptOutcome::Nothing => Ok(()),
            other => self.fail(name, &format!("the attempt did not keep the work ({other:?})")),
        }
    }

    /// An unmet end: returned to a caller that climbs, the work kept for its next attempt; else a failure,
    /// which `evaluators` evaluator again after a repair in place.
    fn unmet(&self, name: &str, climbs: bool, why: &str, evaluators: Option<&Evaluators>) -> Result<Outcome, Fatal> {
        self.info(&format!("{name}: not met: {why}"));
        if !climbs {
            return self.failed(name, why, evaluators);
        }
        self.keep(name)?;
        self.record(name, "unmet", false, why);
        Ok(Outcome::Unmet(why.to_string()))
    }

    /// Fails the atom (the repair, or the run's end); repaired in place and met when `evaluators` evaluator it again, the
    /// atom is done.
    fn failed(&self, name: &str, why: &str, evaluators: Option<&Evaluators>) -> Result<Outcome, Fatal> {
        let Some(evaluators) = evaluators else {
            self.fail(name, why)?;
            return Ok(Outcome::NotReached);
        };
        let again = || evaluators.review(None)
            .map(|(v, _)| (!v.met()).then(|| not_graded(&v).unwrap_or_else(|| v.rationale().to_string())));
        self.recover(name, why, &again)?;
        self.keep(name)?;
        self.record(name, "done", true, "met after the repair in place");
        Ok(Outcome::Done)
    }
}

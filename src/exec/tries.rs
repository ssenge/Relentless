//! Running an atom's choice (A-37): its tries, first to last, each working on what the one
//! before left and verified by the atom's own checks and critic. The first try that meets them ends it; an unmet one
//! hands over to the next; the last one goes to the repair as an atom always did. A re-entry with a note starts one
//! try above the one the atom reached.

use anyhow::anyhow;

use super::commands::Ctx;
use super::choice::{AgentTry, Mode, TrySpec};
use super::context::Exec;
use super::settings::AtomSettings;
use crate::core::model::{Evaluator, Evaluation};
use crate::driver::Fatal;
use crate::workflow::{commit, Outcome, Assignment, When};

/// The start of an unmet try's reason when its tool applied to nothing.
const NOT_APPLICABLE: &str = "n/a: ";
/// Repair rounds of a `converge` try that sets no `max`: it ends sooner when it stalls.
const CONVERGE_MAX: usize = 8;
/// The decider's picks at most, before the atom goes to the repair.
pub const DECIDE_MAX: usize = 3;

/// An atom that runs as a choice: its worker's task (`base`: the atom, its sections and checks), its critic, its
/// settings and its repair rounds where a try sets none.
pub struct Tries<'a> {
    pub ctx: &'a Ctx<'a>,
    pub base: Assignment,
    pub critic: Option<Evaluator>,
    pub settings: &'a AtomSettings,
    pub repairs: usize,
}

impl Exec {
    /// Runs the atom's tries from the one it starts on; what the try that ended it came to.
    pub fn climb(&self, l: &Tries) -> Result<Outcome, Fatal> {
        let tries = tries(l);
        let mut last: Option<String> = None;
        for (i, one) in tries.iter().enumerate().skip(self.start(l, tries.len())) {
            if let TrySpec::Decide(word) = one {
                super::decider::word(&l.ctx.label, word)?;
                return self.decide(l, last.unwrap_or_else(|| "no attempt yet".into()), (i, tries.len()));
            }
            let climbs = i + 1 < tries.len();
            let outcome = self.attempt(l, one, last.as_deref(), climbs)?;
            if outcome == Outcome::NotReached {
                return Ok(outcome);
            }
            if tries.len() > 1 {
                self.record_try(l, (i, tries.len()), &outcome, one);
            }
            match outcome {
                // an agent try that doesn't climb goes to the repair itself; a tool try last in the choice fails here
                Outcome::Unmet(why) if !climbs => return self.choice_failed(l, &why),
                // a tool that doesn't apply is no attempt the next try should build on
                Outcome::Unmet(why) if why.starts_with(NOT_APPLICABLE) => {}
                Outcome::Unmet(why) => last = Some(why),
                other => return Ok(other),
            }
        }
        // the last try doesn't climb: it goes to the repair itself, so a choice never ends here
        Ok(Outcome::NotReached)
    }

    /// A tool try that applied no tool is recorded as `n/a`, not as a failed attempt.
    fn record_try(&self, l: &Tries, (i, of): (usize, usize), outcome: &Outcome, one: &TrySpec) {
        let (kind, met, how) = match outcome {
            Outcome::Unmet(why) if why.starts_with(NOT_APPLICABLE) => ("n/a", true, why.clone()),
            Outcome::Unmet(why) => ("try", false, format!("ended unmet: {why}")),
            _ => ("try", true, self.met_how(l, one)),
        };
        self.record(&l.ctx.label, kind, met, &format!("try {} of {of} {how}", i + 1));
    }

    /// How a try met: a tool try says whether the tools did it alone or the worker's sessions finished it.
    fn met_how(&self, l: &Tries, one: &TrySpec) -> String {
        let TrySpec::Tool { .. } = one else { return "met".into() };
        let entries = self.log().entries();
        let done = entries.iter().rev().find(|e| e["step"] == l.ctx.label.as_str() && e["kind"] == "done");
        met_by(done.and_then(|e| e["rationale"].as_str()).unwrap_or(""))
    }

    /// One attempt on an agent or a tool try.
    fn attempt(&self, l: &Tries, one: &TrySpec, last: Option<&str>, climbs: bool) -> Result<Outcome, Fatal> {
        match one {
            TrySpec::Agent(r) => self.assign(&self.agent_assignment(l, r, last, climbs)?),
            TrySpec::Tool { tool } => self.tool_try(l, tool),
            TrySpec::Decide(word) => Err(anyhow!("{}: `{word}` can't be an attempt itself", l.ctx.label).into()),
        }
    }

    /// The `agent` try (try `at` of `of`): the decider picks each further attempt, at most `DECIDE_MAX`; after its last
    /// pick, or when it stops, the atom goes to the repair.
    fn decide(&self, l: &Tries, mut last: String, (at, of): (usize, usize)) -> Result<Outcome, Fatal> {
        let ok = super::decider::allowed(self, l);
        for k in 1..=DECIDE_MAX {
            let Some((one, why)) = super::decider::pick(self, l, &ok, &last)? else { break };
            self.record(&l.ctx.label, "try", true, &format!("try {} of {of}, the decider's pick {k}: {one:?}; {why}", at + 1));
            match self.attempt(l, &one, Some(&last), true)? {
                Outcome::Unmet(why) => last = why,
                other => return Ok(other),
            }
        }
        self.choice_failed(l, &last)
    }

    /// The atom failed after its last try: the repair may repair its cause in place, and when the atom's checks are
    /// met then, it is done.
    fn choice_failed(&self, l: &Tries, why: &str) -> Result<Outcome, Fatal> {
        self.recover(&l.ctx.label, why, &|| {
            let evaluation = self.verified(l);
            Ok((!evaluation.met()).then(|| evaluation.rationale().to_string()))
        })?;
        self.record(&l.ctx.label, "done", true, "met after the repair in place");
        self.flush()?;
        Ok(Outcome::Done)
    }

    /// A tool try: the tool changes the atom's work (`choice.tool_run`), the change is committed, and the atom's
    /// after-hooks and checks evaluator it; met, the atom is done without an agent session.
    fn tool_try(&self, l: &Tries, tool: &str) -> Result<Outcome, Fatal> {
        let (ctx, label) = (l.ctx, l.ctx.label.as_str());
        let (Some(item), Some(spec)) = (&ctx.item, &self.shared.spec.choice) else {
            return Err(anyhow!("{label}: a tool try runs on an item of an `each`, with the workflow's `choice`").into());
        };
        if !self.runs(label)? {
            return Ok(Outcome::NotReached);
        }
        if let Err(why) = self.check(label, When::Before) {
            self.recover(label, &why, &|| Ok(self.check(label, When::Before).err()))?;
        }
        let slug: String = tool.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let command = self.render(ctx, &spec.tool_run)?.replace("{tool}", tool);
        // the item in the name: rlt memoizes an evaluation by its evaluator's name, and one item's run isn't another's
        let evaluator = self.evaluator(ctx, Some(&format!("tool-try-{}-{slug}", item.key)), &command)?;
        let ran = self.evaluator_now(&evaluator);
        let commits = spec.tool_commits.iter().map(|p| self.render(ctx, p)).collect::<Result<Vec<_>, _>>()?;
        commit_existing(&self.project, &commits, &format!("{label}: {tool}"))?;
        if ran.met() && ran.value == Some(0.0) {
            return Ok(Outcome::Unmet(format!("{NOT_APPLICABLE}{tool}: {}", ran.rationale())));
        }
        if !ran.met() {
            return Ok(Outcome::Unmet(format!("{tool}: {}", ran.rationale())));
        }
        let evaluation = self.verified(l);
        if !evaluation.met() {
            return Ok(Outcome::Unmet(format!("after {tool} ({}): {}", ran.rationale(), evaluation.rationale())));
        }
        if let Some(critic) = &l.critic {
            return self.reviewed(l, critic, &item.key);
        }
        self.record(label, "done", true, &format!("{tool} alone: {}", evaluation.rationale()));
        self.flush()?;
        Ok(Outcome::Done)
    }

    /// rlt's evaluator call on an evaluator (the flow derefs to it; named apart from an atom's own `evaluator` here).
    pub(super) fn evaluator_now(&self, j: &Evaluator) -> Evaluation {
        crate::driver::Relentless::evaluate(self, j)
    }

    /// The tools' result, its checks met, before the atom's critic too: a task with a script first that leaves nothing
    /// to do, so the evaluators decide without a session when the critic agrees; a point it raises gets the worker's repair
    /// round, and an unmet end climbs on.
    fn reviewed(&self, l: &Tries, critic: &Evaluator, unit: &str) -> Result<Outcome, Fatal> {
        let done = self.wrapper(&format!("tool-try-{unit}-done.sh"),
                                r#"echo '{"met": true, "rationale": "the tools did it, and its checks hold"}'"#)?;
        let task = l.base.clone().first(Evaluator::script(format!("tool-try-{unit}-done"), done.as_str()))
            .critic(critic.clone()).repairs(0).climbs();
        self.assign(&task)
    }

    /// The atom's after-hooks, then its checks in order: the first unmet one, or the last met.
    fn verified(&self, l: &Tries) -> Evaluation {
        if let Err(why) = self.check(&l.ctx.label, When::After) {
            return Evaluation::binary(false).with_rationale(why);
        }
        let mut last = Evaluation::binary(true).with_rationale("no check");
        for check in &l.base.checks {
            last = self.evaluator_now(check);
            if !last.met() {
                break;
            }
        }
        last
    }

    /// The try this attempt starts on: one above the one the atom reached when the run re-enters it with a note; else
    /// the first.
    fn start(&self, l: &Tries, len: usize) -> usize {
        // a decision isn't a failed attempt: the atom refreshes against it on the try it reached
        let reentered = self.run.from.as_deref() == Some(l.ctx.key.as_str()) && self.run.note.is_some() && !self.run.decided;
        if !reentered || len < 2 {
            return 0;
        }
        let entries = self.log().entries();
        let mut reached = entries.iter()
            .filter(|e| e["step"] == l.ctx.label.as_str() && e["kind"] == "try")
            .filter_map(|e| reached_try(&e["rationale"]));
        reached.next_back().map_or(0, |n| n.min(len - 1))
    }

    /// The worker's task on agent try `r`: its model, effort and agent over the atom's; its repair rounds; the critic
    /// unless it runs `once`; the earlier attempt's evaluation when there was one.
    fn agent_assignment(&self, l: &Tries, r: &AgentTry, last: Option<&str>, climbs: bool) -> Result<Assignment, Fatal> {
        let mut t = l.base.clone();
        let label = &l.ctx.label;
        if let Some(m) = &r.model {
            t.step = t.step.model(self.settings.model(m).as_str());
        }
        if let Some(e) = &r.effort {
            t.step = t.step.effort(e.parse().map_err(|e: String| anyhow!("{label}: try effort: {e}"))?);
        }
        if let Some(a) = &r.agent {
            t.step = t.step.agent(a.parse().map_err(|e: String| anyhow!("{label}: try agent: {e}"))?);
        }
        t.repairs = if r.mode == Mode::Converge { r.max.unwrap_or(CONVERGE_MAX) } else { r.repairs.unwrap_or(l.repairs) };
        t.critic = if r.mode == Mode::Once { None } else { l.critic.clone() };
        if let Some(why) = last {
            t = t.section(format!("## An earlier attempt\n\nAn earlier attempt at this step ended unmet; its work is in \
                place: continue from it, and change nothing that already holds. Its last evaluation:\n\n{why}"));
        }
        Ok(if climbs { t.climbs() } else { t })
    }
}

/// The try's credit by its `done` record: rlt's "without a session", or the tool try's own "… alone".
fn met_by(done: &str) -> String {
    if done.starts_with("without a session") || done.split(':').next().is_some_and(|s| s.ends_with(" alone")) {
        "met by the tools alone".into()
    } else {
        "met by the worker's sessions on what the tools left".into()
    }
}

/// The atom's tries: its choice, or one agent try as the atom ran before choices (with its critic: dccr).
fn tries(l: &Tries) -> Vec<TrySpec> {
    l.settings.choice.clone().unwrap_or_else(|| {
        vec![TrySpec::Agent(AgentTry { mode: if l.critic.is_some() { Mode::Dccr } else { Mode::Once }, ..Default::default() })]
    })
}

/// Commits what changed under those of `paths` that exist: git refuses a pathspec that matches nothing, and a try on
/// which no tool applies writes no report. None existing, nothing is committed.
fn commit_existing(project: &std::path::Path, paths: &[String], message: &str) -> anyhow::Result<bool> {
    let there: Vec<&str> = paths.iter().map(String::as_str).filter(|p| project.join(p).exists()).collect();
    if there.is_empty() {
        return Ok(false);
    }
    commit(project, &there, message)
}

/// The try number (1-based: the index of the next try) a `try` record names, `try 2 of 3 …`.
fn reached_try(rationale: &serde_json::Value) -> Option<usize> {
    rationale.as_str()?.strip_prefix("try ")?.split(' ').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only existing paths are committed: git refuses a pathspec that matches nothing.
    #[test]
    fn only_existing_paths_are_committed() {
        let dir = tempfile::tempdir().unwrap();
        for args in [&["init", "-q", "-b", "main"][..], &["config", "user.name", "t"], &["config", "user.email", "t@t"]] {
            std::process::Command::new("git").arg("-C").arg(dir.path()).args(args).status().unwrap();
        }
        std::fs::create_dir_all(dir.path().join("code")).unwrap();
        std::fs::write(dir.path().join("code/a"), "a").unwrap();
        assert!(commit_existing(dir.path(), &["code".into(), "reports/recipes".into()], "m").unwrap());
        assert!(!commit_existing(dir.path(), &["reports/recipes".into()], "m").unwrap(), "none of them there");
    }

    /// A tool try is credited alone only without a session; the try reached is read from its record.
    #[test]
    fn a_tool_try_is_credited_alone_only_without_a_session() {
        assert_eq!(met_by("without a session: x"), "met by the tools alone");
        assert_eq!(met_by("recipes alone: ok"), "met by the tools alone");
        assert!(met_by("the checks hold").starts_with("met by the worker's sessions"));
        assert_eq!(reached_try(&serde_json::json!("try 2 of 3 met")), Some(2));
        assert_eq!(reached_try(&serde_json::json!("done")), None);
    }
}

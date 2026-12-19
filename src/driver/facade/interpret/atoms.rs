//! The atoms of a term on the facade: an agent's work (`rlt.run`, repeated up to its `max` until its postcondition holds),
//! a script (a command, met by its exit code, what it wrote committed), a gate (`rlt.gate_bool`), a condition (its
//! postcondition read now), an exam (an examinee, a grader, a repairer), a skip, and a Rust function. Each checks its
//! precondition first: one that does not hold ends the run with the reason. After its work, the rest of its contract
//! ([`crate::core::contract`]): its postcondition, its write check (what it changed is inside its `writes`) and its
//! invariant; a broken one makes it unmet, as an unmet postcondition does.

use super::{Ask, Relentless};
use crate::core::model::{CommandEvaluator, Evaluator};
use crate::driver::{Atom, Fatal};
use crate::workflow::process::format::Check;
use crate::core::contract;
use crate::workflow::term::{AgentAtom, Condition, Contract, ExamAtom, GateAtom, Invariant, ScriptAtom, Workflow};

/// Where an atom's contract started: HEAD and the files already changed then (when it declares `writes`), and its
/// invariant's evaluations at its start.
#[derive(Default)]
struct Start {
    since: Option<(String, Vec<String>)>,
    before: std::collections::BTreeMap<String, crate::core::model::Evaluation>,
}

/// The keys set (`on`) that this interpreter has no meaning for, as the `Err` that names them; none: `Ok`.
fn refuse(name: &str, keys: &[(&str, bool)]) -> Result<(), Fatal> {
    let set: Vec<String> = keys.iter().filter(|(_, on)| *on).map(|(k, _)| format!("`{k}`")).collect();
    if set.is_empty() {
        return Ok(());
    }
    Err(Fatal::from_message(format!("`{name}`: the Rust interpreter takes no {} (a workflow file runs it with `rlt run`)", set.join(", "))))
}

/// An atom's name: its id, else its name, else what it is.
fn name_of(id: &Option<String>, name: &Option<String>, kind: &str) -> String {
    id.clone().or_else(|| name.clone()).unwrap_or_else(|| kind.to_string())
}

impl Relentless {
    /// One atom of a term (the combinators are [`Relentless::run_workflow`]'s).
    pub(super) fn term_atom(&mut self, w: &Workflow) -> Result<bool, Fatal> {
        match w {
            Workflow::Agent(a) => {
                let name = name_of(&a.id, &a.name, "agent");
                self.term_precondition(&name, &a.precondition)?;
                self.term_agent(&name, a)
            }
            Workflow::Script(s) => {
                let name = name_of(&s.id, &s.name, "script");
                self.term_contracted(&name, &s.contract(), |r| r.term_script(&name, s))
            }
            Workflow::Gate(g) => {
                let name = name_of(&g.id, &g.name, "gate");
                self.term_contracted(&name, &g.contract(), |r| r.term_gate(&name, g))
            }
            Workflow::Condition(c) => {
                let name = name_of(&c.id, &c.name, "condition");
                self.term_contracted(&name, &c.contract(), |r| r.term_around(&name, &c.pre, &c.post, |_| Ok(true)))
            }
            Workflow::Exam(e) => {
                let name = name_of(&e.id, &e.name, "exam");
                self.term_contracted(&name, &e.contract(), |r| r.term_exam(&name, e))
            }
            Workflow::Skip(s) => {
                self.info(&format!("{}: skipped", name_of(&s.id, &s.name, "skip")));
                Ok(true)
            }
            Workflow::Func(f) => self.term_contracted(&f.name, &f.contract, |r| (f.body)(r)),
            _ => unreachable!("run_workflow runs the combinators"),
        }
    }

    /// The precondition checked, the work done, the rest of the contract read: met when the work is and the contract kept.
    fn term_contracted(&mut self, name: &str, c: &Contract, work: impl FnOnce(&mut Self) -> Result<bool, Fatal>) -> Result<bool, Fatal> {
        self.term_precondition(name, &c.precondition)?;
        let start = self.term_start(c)?;
        Ok(work(self)? && self.term_kept(name, c, &start)?)
    }

    /// What atom `c`'s contract is held to after its work: HEAD before it and the files changed already (when it
    /// declares `writes`), and its invariant's evaluators as they were. An atom's own regression rule is refused: the
    /// instance has one (`Relentless::on_regression`).
    fn term_start(&self, c: &Contract) -> Result<Start, Fatal> {
        let mut start = Start::default();
        if c.writes.is_some() {
            let (ok, sha, err) = crate::git::git(&self.dir, &["rev-parse", "HEAD"]);
            if !ok {
                return Err(Fatal::from_message(format!("an atom's `writes` needs the project in git: {err}")));
            }
            let sha = sha.trim().to_string();
            let dirty = contract::changed(&self.dir, &sha, None).map_err(Fatal::Other)?;
            start.since = Some((sha, dirty));
        }
        if let Some(inv) = &c.invariant {
            refuse("invariant", &[("no_regression", inv.no_regression.is_some())])?;
            for n in inv.conditions.iter().chain(inv.ratchet.keys()) {
                start.before.insert(n.clone(), self.ask_afresh(&self.named_evaluator(n)?, Ask::Condition));
            }
        }
        Ok(start)
    }

    /// Whether atom `name` kept its contract after its work: its postcondition is met, what it changed since its start
    /// is inside its `writes`, and its invariant holds. What broke it is said.
    fn term_kept(&self, name: &str, c: &Contract, start: &Start) -> Result<bool, Fatal> {
        if !self.term_postcondition(&c.postcondition)? {
            return Ok(false);
        }
        let mut why = None;
        if let (Some((since, dirty)), Some(writes)) = (&start.since, &c.writes) {
            // shortcut: a file already changed when the atom started is not its write, even when it changes it again
            let check = contract::write_check(&self.dir, (since, None), writes, dirty);
            why = (!check.met()).then(|| check.error().unwrap_or(check.rationale()).to_string());
        }
        if let (None, Some(inv)) = (&why, &c.invariant) {
            why = self.term_invariant(inv, start)?;
        }
        if let Some(why) = &why {
            self.info(&format!("{name}: {why}"));
        }
        Ok(why.is_none())
    }

    /// Why the invariant `inv` broke in the atom: a condition met at its start is not now, a ratcheted number got worse
    /// than it was; none when it holds.
    fn term_invariant(&self, inv: &Invariant, start: &Start) -> Result<Option<String>, Fatal> {
        for c in &inv.conditions {
            let now = self.ask_afresh(&self.named_evaluator(c)?, Ask::Evaluate);
            if let Some(why) = contract::broken_condition(c, start.before.get(c), &now) {
                return Ok(Some(why));
            }
        }
        for (n, cfg) in &inv.ratchet {
            let now = self.ask_afresh(&self.named_evaluator(n)?, Ask::Evaluate).value;
            if let Some(why) = contract::broken_ratchet(n, cfg, start.before.get(n).and_then(|e| e.value), now) {
                return Ok(Some(why));
            }
        }
        Ok(None)
    }

    /// Every condition of `pre` holds, or the `Err` that halts the run before atom `name` runs.
    fn term_precondition(&self, name: &str, pre: &[Condition]) -> Result<(), Fatal> {
        for c in pre {
            if !self.holds(c.as_str(), Ask::Condition)? {
                return Err(Fatal::from_message(contract::unmet_precondition(name, c.as_str())));
            }
        }
        Ok(())
    }

    /// Whether every check of `post` is met, asked in order (the first unmet decides, so cheap checks go first).
    pub(super) fn term_postcondition(&self, post: &[Check]) -> Result<bool, Fatal> {
        for c in post {
            let evaluator = match (c.evaluator(), c.command(), c.name()) {
                (Some(n), _, _) => self.named_evaluator(n)?,
                (None, Some(cmd), None) => self.named_evaluator(cmd).unwrap_or_else(|_| Evaluator::command(cmd, CommandEvaluator::new(cmd))),
                (None, cmd, name) => {
                    let cmd = cmd.unwrap_or_default();
                    Evaluator::command(name.unwrap_or(cmd), CommandEvaluator::new(cmd))
                }
            };
            if !self.ask_afresh(&c.marked(evaluator), Ask::Evaluate).met() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `work` between the atom's `pre` and `post` commands; a command that fails makes the atom unmet.
    fn term_around(&mut self, name: &str, pre: &[String], post: &[String], work: impl FnOnce(&mut Self) -> Result<bool, Fatal>) -> Result<bool, Fatal> {
        Ok(self.term_commands(name, "pre", pre)? && work(self)? && self.term_commands(name, "post", post)?)
    }

    /// The commands in order, each a script (`<name>-<what>-<i>`): whether all succeeded.
    pub(super) fn term_commands(&self, name: &str, what: &str, list: &[String]) -> Result<bool, Fatal> {
        for (i, c) in list.iter().enumerate() {
            if !self.term_command(&format!("{name}-{what}-{i}"), c)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `cmd` run in the project as the command evaluator `name`: met when it exits 0, and what it wrote is committed.
    fn term_command(&self, name: &str, cmd: &str) -> Result<bool, Fatal> {
        let met = self.ask_afresh(&Evaluator::command(name, CommandEvaluator::new(cmd)), Ask::Condition).met();
        if met && crate::lanes::worktree::toplevel(&self.dir).is_some() {
            crate::workflow::commit(&self.dir, &["."], name).map_err(Fatal::Other)?;
        }
        Ok(met)
    }

    /// A script atom: its `run` command, between its `pre` and `post` commands.
    fn term_script(&mut self, name: &str, s: &ScriptAtom) -> Result<bool, Fatal> {
        refuse(name, &[("deny", !s.deny.is_empty()), ("constraints", s.constraints.is_some())])?;
        let run = s.run.as_deref().ok_or_else(|| Fatal::from_message(format!("script `{name}` needs `run`")))?;
        self.term_around(name, &s.pre, &s.post, |r| r.term_command(name, run))
    }

    /// A gate: its document prepared, then the human's yes or no.
    fn term_gate(&mut self, name: &str, g: &GateAtom) -> Result<bool, Fatal> {
        refuse(name, &[("owner", g.owner.is_some()), ("go_live", g.go_live), ("deny", !g.deny.is_empty())])?;
        if let Some(p) = &g.prepare {
            if !self.term_command(&format!("{name}-prepare"), p)? {
                return Ok(false);
            }
        }
        let question = g.question.clone().unwrap_or_else(|| format!("{name}: go on?"));
        let question = match &g.doc {
            Some(doc) => format!("{question} (read {doc})"),
            None => question,
        };
        self.term_around(name, &g.pre, &g.post, |r| r.gate_bool(&question))
    }

    /// An agent's work: a fresh session, again until its postcondition holds, at most `max` sessions (default one).
    fn term_agent(&mut self, name: &str, a: &AgentAtom) -> Result<bool, Fatal> {
        let atom = to_atom(name, a)?;
        let rounds = a.max.unwrap_or(1).max(1);
        let contract = a.contract();
        let start = self.term_start(&contract)?;
        self.term_around(name, &a.pre, &a.post, |r| {
            for _ in 0..rounds {
                r.run(&atom)?;
                if r.term_kept(name, &contract, &start)? {
                    return Ok(true);
                }
            }
            Ok(false)
        })
    }

    /// An exam: the examinee works, the grader (a rubric) grades; unmet, the repairer works and the examinee goes again, up
    /// to `rounds` (or `max`) times.
    fn term_exam(&mut self, name: &str, e: &ExamAtom) -> Result<bool, Fatal> {
        refuse(name, &[("answers", e.answers.is_some()), ("fresh", !e.fresh.is_empty()), ("findings_ids", e.findings_ids.is_some()),
                       ("dispute", e.dispute.is_some()), ("worker", e.worker.is_some()), ("critic", e.critic.is_some()),
                       ("deny", !e.deny.is_empty()), ("constraints", e.constraints.is_some())])?;
        let (Some(examinee), Some(grader)) = (&e.examinee, &e.grader) else {
            return Err(Fatal::from_message(format!("exam `{name}` needs `examinee` and `grader`")));
        };
        let grader = Evaluator::rubric(format!("{name}-grader"), grader);
        let examinee = Atom::new(format!("{name}-examinee")).prompt_file(&examinee.prompt);
        let repairer = e.repairer.as_ref().map(|w| Atom::new(format!("{name}-repairer")).prompt_file(&w.prompt));
        let rounds = e.rounds.or(e.max).unwrap_or(1).max(1);
        self.term_around(name, &e.pre, &e.post, |r| {
            for round in 0..rounds {
                r.run(&examinee)?;
                if r.ask_afresh(&grader, Ask::Evaluate).met() {
                    return Ok(true);
                }
                match &repairer {
                    Some(fix) if round + 1 < rounds => drop(r.run(fix)?),
                    _ => {}
                }
            }
            Ok(false)
        })
    }
}

/// The driver [`Atom`] of an agent atom: its worker, prompts, tools and confinement. A key only a workflow file's runner
/// has (a role by name, a critic, a review) is refused by name.
fn to_atom(name: &str, a: &AgentAtom) -> Result<Atom, Fatal> {
    refuse(name, &[("role", a.role.is_some()), ("critic", a.critic.is_some()), ("review", a.review.is_some()),
                   ("sections", !a.sections.is_empty()), ("constraints", a.constraints.is_some()), ("note", a.note.is_some()),
                   ("first", a.first.is_some()), ("worker_args", a.worker_args.is_some()), ("stage_only", a.stage_only),
                   ("deny", !a.deny.is_empty()), ("quality", a.quality), ("on_fail", a.on_fail.is_some())])?;
    let mut atom = Atom::new(name).readonly(&a.readonly).writable(&a.writable);
    if let Some(w) = &a.worker {
        if let Some(agent) = &w.agent {
            atom = atom.agent(agent.parse().map_err(Fatal::from_message)?);
        }
        if let Some(effort) = &w.effort {
            atom = atom.effort(effort.parse().map_err(Fatal::from_message)?);
        }
        atom.model = w.model.clone();
    }
    if let Some(inv) = &a.invariant {
        atom = atom.write_deny(&inv.protected);
    }
    atom.prompt = a.prompt.clone();
    atom.prompt_file = a.prompt_file.clone();
    atom.role_prompt = a.role_prompt.clone();
    atom.role_prompt_file = a.role_prompt_file.clone();
    atom.tools = a.tools.clone();
    atom.state = a.state.clone();
    atom.image = a.image.clone();
    atom.retry = a.retry.clone();
    atom.timeout = a.timeout.map(|d| d.as_duration());
    atom.isolation = a.isolation.unwrap_or(atom.isolation);
    Ok(atom)
}

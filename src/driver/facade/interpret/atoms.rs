//! The atoms of a term on the facade: a task, an agent's work (`rlt.run`, repeated up to its `max` until its postcondition
//! holds), a script (a command, met by its exit code, what it wrote committed), a gate (a human's yes; a no blocks the
//! run), a condition (its
//! postcondition read now), an exam (an examinee, a grader, a repairer) and a skip. Each checks its
//! precondition first: one that does not hold ends the run with the reason. After its work, the rest of its contract
//! ([`crate::core::contract`]): its postcondition, its write check (what it changed is inside its `writes`) and its
//! invariant; a broken one makes it unmet, as an unmet postcondition does.

use super::{Ask, Relentless};
use crate::core::model::{CommandEvaluator, Evaluator};
use crate::driver::{Atom, Fatal};
use crate::workflow::runner::format::Check;
use crate::core::contract;
use crate::workflow::term::{TaskAtom, Condition, Contract, ExamAtom, GateAtom, Invariant, ScriptAtom, Workflow};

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
    Err(Fatal::from_message(format!("`{name}`: the Rust interpreter takes no {} (the runner's: a `seq` of phases)", set.join(", "))))
}

/// The keys of the atom `w` this interpreter has no meaning for (the runner's: a critic, a review, a gate's owner, …), each
/// with whether it is set.
pub(crate) fn foreign_keys(w: &Workflow) -> Vec<(&'static str, bool)> {
    match w {
        Workflow::Task(a) => vec![("critic", a.critic.is_some()), ("review", a.review.is_some()), ("sections", !a.sections.is_empty()),
                                   ("constraints", a.constraints.is_some()), ("note", a.note.is_some()), ("first", a.first.is_some()),
                                   ("worker_args", a.worker_args.is_some()), ("stage_only", a.stage_only), ("deny", !a.deny.is_empty()),
                                   ("quality", a.quality), ("on_fail", a.on_fail.is_some())],
        Workflow::Script(s) => vec![("deny", !s.deny.is_empty()), ("constraints", s.constraints.is_some())],
        Workflow::Gate(g) => vec![("owner", g.owner.is_some()), ("go_live", g.go_live), ("deny", !g.deny.is_empty())],
        Workflow::Exam(e) => vec![("answers", e.answers.is_some()), ("fresh", !e.fresh.is_empty()), ("findings_ids", e.findings_ids.is_some()),
                                  ("dispute", e.dispute.is_some()), ("worker", e.worker.is_some()), ("critic", e.critic.is_some()),
                                  ("deny", !e.deny.is_empty()), ("constraints", e.constraints.is_some())],
        _ => vec![],
    }
}

/// The stem of a path (`prompts/fix.md` → `fix`), or of a command's first word (`scripts/build.sh --all` → `build`).
fn stem(text: &str) -> Option<String> {
    let first = text.split_whitespace().next()?;
    std::path::Path::new(first).file_stem().and_then(|s| s.to_str()).map(String::from)
}

/// The name of an atom or a named combinator: its id, else its name, else its prompt's or script's file stem (a condition:
/// its check's); none for a combinator without an id.
pub(crate) fn atom_name(w: &Workflow) -> Option<String> {
    let given = |id: &Option<String>, name: &Option<String>| id.clone().or_else(|| name.clone());
    match w {
        Workflow::Task(a) => given(&a.id, &a.name).or_else(|| crate::core::prompts::split(&a.prompt).1.as_deref().and_then(stem)),
        Workflow::Script(a) => given(&a.id, &a.name).or_else(|| a.run.as_deref().and_then(stem)),
        Workflow::Gate(a) => given(&a.id, &a.name),
        Workflow::Condition(a) => given(&a.id, &a.name).or_else(|| a.postcondition.first().and_then(|c| c.command()).and_then(stem)),
        Workflow::Exam(a) => given(&a.id, &a.name),
        Workflow::Skip(a) => given(&a.id, &a.name),
        Workflow::Seq { head, .. } => given(&head.id, &head.name),
        Workflow::Par { id, name, .. } | Workflow::Each { id, name, .. } => given(id, name),
        Workflow::Ref(name) => Some(name.clone()),
        _ => None,
    }
}

/// An atom's name ([`atom_name`]), else what it is.
fn name_of(w: &Workflow, kind: &str) -> String {
    atom_name(w).unwrap_or_else(|| kind.to_string())
}

impl Relentless {
    /// One atom of a term (the combinators are [`Relentless::run_term`]'s), as an attempt of its own unless a `choice`
    /// or an `attempt` spans it: what it staged is kept when it is met and nothing regressed, else rolled back.
    pub(super) fn term_atom(&self, w: &Workflow) -> Result<bool, Fatal> {
        let met = self.atom_work(w)?;
        if self.spans.get() > 0 || self.unattempted_span().is_none() {
            return Ok(met);
        }
        if met {
            return Ok(super::kept(self.attempt()?));
        }
        self.rollback()?;
        Ok(false)
    }

    /// An atom's work and contract.
    fn atom_work(&self, w: &Workflow) -> Result<bool, Fatal> {
        let name = name_of(w, crate::algebra::head(w));
        refuse(&name, &foreign_keys(w))?;
        match w {
            Workflow::Task(a) => {
                self.term_precondition(&name, &a.precondition)?;
                self.term_agent(&name, a)
            }
            Workflow::Script(s) => self.term_contracted(&name, &s.contract(), |r| r.term_script(&name, s)),
            Workflow::Gate(g) => self.term_contracted(&name, &g.contract(), |r| r.term_gate(&name, g)),
            Workflow::Condition(c) => self.term_contracted(&name, &c.contract(), |r| r.term_around(&name, &c.before, &c.after, |_| Ok(true))),
            Workflow::Exam(e) => self.term_contracted(&name, &e.contract(), |r| r.term_exam(&name, e)),
            Workflow::Skip(_) => {
                self.info(&format!("{name}: skipped"));
                Ok(true)
            }
            _ => unreachable!("run_term runs the combinators"),
        }
    }

    /// The precondition checked, the work done, the rest of the contract read: met when the work is and the contract kept.
    fn term_contracted(&self, name: &str, c: &Contract, work: impl FnOnce(&Self) -> Result<bool, Fatal>) -> Result<bool, Fatal> {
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

    /// `work` between the atom's `before` and `after` commands; a command that fails makes the atom unmet.
    fn term_around(&self, name: &str, before: &[String], after: &[String], work: impl FnOnce(&Self) -> Result<bool, Fatal>) -> Result<bool, Fatal> {
        Ok(self.term_commands(name, "before", before)? && work(self)? && self.term_commands(name, "after", after)?)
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

    /// A script atom: its `run` command, between its `before` and `after` commands.
    fn term_script(&self, name: &str, s: &ScriptAtom) -> Result<bool, Fatal> {
        let run = s.run.as_deref().ok_or_else(|| Fatal::from_message(format!("script `{name}` needs `run`")))?;
        self.term_around(name, &s.before, &s.after, |r| r.term_command(name, run))
    }

    /// A gate: its document prepared, then the human's yes, or a no, which ends the run blocked.
    fn term_gate(&self, name: &str, g: &GateAtom) -> Result<bool, Fatal> {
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
        self.term_around(name, &g.before, &g.after, |r| match r.gate_bool(&question)? {
            true => Ok(true),
            false => Err(Fatal::Blocked(format!("`{name}`: the answer to \"{question}\" was no"))),
        })
    }

    /// An agent's work: a fresh session, again until its postcondition holds, at most `max` sessions (default one).
    fn term_agent(&self, name: &str, a: &TaskAtom) -> Result<bool, Fatal> {
        let atom = to_atom(name, a, &self.base(), || self.run_roles())?;
        let rounds = a.max.unwrap_or(1).max(1);
        let contract = a.contract();
        let start = self.term_start(&contract)?;
        self.term_around(name, &a.before, &a.after, |r| {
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
    fn term_exam(&self, name: &str, e: &ExamAtom) -> Result<bool, Fatal> {
        let (Some(examinee), Some(grader)) = (&e.examinee, &e.grader) else {
            return Err(Fatal::from_message(format!("exam `{name}` needs `examinee` and `grader`")));
        };
        let grader = Evaluator::rubric(format!("{name}-grader"), self.base().join(grader));
        let in_folder = |p: &str| self.base().join(p).to_string_lossy().into_owned();
        let examinee = Atom::new(format!("{name}-examinee")).prompt_file(in_folder(&examinee.prompt));
        let repairer = e.repairer.as_ref().map(|w| Atom::new(format!("{name}-repairer")).prompt_file(in_folder(&w.prompt)));
        let rounds = e.rounds.or(e.max).unwrap_or(1).max(1);
        self.term_around(name, &e.before, &e.after, |r| {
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

/// The session an agent atom runs ([`Atom`]): its worker, prompts (their files in the workflow's folder `base`), tools and
/// confinement; its `role` (default: none, the default agent) one of the run's roles, its own `worker` over it.
fn to_atom(name: &str, a: &TaskAtom, base: &std::path::Path, roles: impl FnOnce() -> anyhow::Result<crate::workflow::Roles>) -> Result<Atom, Fatal> {
    let mut atom = Atom::new(name).readonly(&a.readonly).writable(&a.writable);
    if let Some(role) = &a.role {
        let roles = roles().map_err(Fatal::Other)?;
        let r = roles.find(role).ok_or_else(|| Fatal::from_message(format!("`{name}`: no role `{role}` (the run's: {})", roles.names().join(", "))))?;
        atom = atom.agent(r.agent.clone()).effort(r.effort);
        atom.model = r.model.clone();
    }
    if let Some(w) = &a.worker {
        if let Some(agent) = &w.agent {
            atom = atom.agent(agent.parse().map_err(Fatal::from_message)?);
        }
        if let Some(effort) = &w.effort {
            atom = atom.effort(effort.parse().map_err(Fatal::from_message)?);
        }
        if w.model.is_some() { atom.model = w.model.clone(); }
    }
    if let Some(inv) = &a.invariant {
        atom = atom.write_deny(&inv.protected);
    }
    let in_folder = |p: Option<String>| p.map(|p| base.join(p).to_string_lossy().into_owned());
    let ((prompt, prompt_file), (role_prompt, role_prompt_file)) =
        (crate::core::prompts::split(&a.prompt), crate::core::prompts::split(&a.role_prompt));
    (atom.prompt, atom.prompt_file) = (prompt, in_folder(prompt_file));
    (atom.role_prompt, atom.role_prompt_file) = (role_prompt, in_folder(role_prompt_file));
    atom.tools = a.tools.clone();
    atom.state = a.state.clone();
    atom.image = a.image.clone();
    atom.retry = a.retry.clone();
    atom.timeout = a.timeout.map(|d| d.as_duration());
    atom.isolation = a.isolation.unwrap_or(atom.isolation);
    Ok(atom)
}

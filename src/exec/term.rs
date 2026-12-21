//! The executor: a term of the algebra run on an [`Exec`], every shape of it, whether Rust built it or a workflow file
//! said it. `seq` runs its items in order; `until` runs its body again while its condition does not hold; `when` is an
//! `if`/`otherwise`; `choice` tries its items in order, each an attempt (a try that is not met is rolled back); `attempt`
//! keeps or rolls back its body; `par` and an `each` with `lanes` run their items as lanes, each in a worktree of its own,
//! joined in order ([`super::lanes`]); `each` runs its body once per item; `import` runs an export of a module. An atom runs
//! by its kind ([`Exec::atom`]): the library's blocks ([`crate::workflow::Flow`]) with the run's history, re-entry, refresh
//! and repair.
//!
//! A term is MET or not (`Ok(true)` / `Ok(false)`). An atom that ends unmet where a `choice`, an `until` or an `attempt`
//! takes an unmet ("handled") is `Ok(false)`; elsewhere it is a failure: the repair looks for its cause, or the run ends.
//! Any other ending (a ceiling, `rlt stop`, a block, a no at a gate) is an `Err` that ends the whole term.

use std::collections::BTreeMap;

use super::commands::Item;
use super::context::Exec;
use super::format::{Kind, Node, OneOrMany};
use super::listing;
use crate::driver::{AttemptOutcome, Fatal, Relentless};
use crate::workflow::term::node::Direct;
use crate::workflow::term::{Condition, Conditions, Import, Workflow};

/// Whether an attempt landed what it decided on: kept, or nothing to keep.
fn kept(o: AttemptOutcome) -> bool {
    matches!(o, AttemptOutcome::Kept | AttemptOutcome::Nothing)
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

/// Whether a condition is a command run in the project (`scripts/has.sh ui`, `has.sh lint`), rather than an expression
/// over evaluators (`tests AND lint`, `evaluators/readability.md >= 80`): its first word is a script's path.
pub(crate) fn is_command(condition: &str) -> bool {
    let first = condition.split_whitespace().next().unwrap_or_default();
    let script = [".sh", ".py", ".rb", ".js", ".pl"].iter().any(|e| first.ends_with(e));
    !first.ends_with(".md") && (script || first.contains('/'))
}

impl Exec {
    /// Run the term `w` (for the item of an enclosing `each`, if any): whether it is met, or the `Err` that ended it.
    pub fn term(&self, w: &Workflow, item: Option<&Item>) -> Result<bool, Fatal> {
        match w {
            Workflow::Seq { items, .. } => self.seq(items, item),
            Workflow::Until { condition, body, max } => self.handling(|| self.until(condition, body, *max, item)),
            Workflow::When { condition, body, otherwise } => self.when(condition, body, otherwise.as_deref(), item),
            Workflow::Choice { items } if !listing::is_tries(w) => self.handling(|| self.spanning(|| self.choice(items, item))),
            Workflow::Attempt { body, keep_if } => self.handling(|| self.spanning(|| self.attempt_of(body, keep_if.as_ref(), item))),
            Workflow::Par { .. } | Workflow::Each { lanes: Some(_), .. } => self.unmet_or(super::lanes::run(self, w, item)),
            Workflow::Each { .. } => self.each(w, item),
            Workflow::Import(imp) => self.import(imp, item),
            Workflow::Block(reason) => Err(Fatal::Blocked(reason.clone())),
            Workflow::Direct(f) => {
                self.ran.set(self.ran.get() + 1);
                direct(f)
            }
            atom => self.atom(atom, item),
        }
    }

    /// `work` where an unmet atom is `Ok(false)` for the combinator to take, not a failure of the run.
    fn handling(&self, work: impl FnOnce() -> Result<bool, Fatal>) -> Result<bool, Fatal> {
        self.handled.set(self.handled.get() + 1);
        let met = work();
        self.handled.set(self.handled.get() - 1);
        met
    }

    /// `work` as the span of one attempt it decides itself: the atoms inside it are not attempts of their own.
    fn spanning(&self, work: impl FnOnce() -> Result<bool, Fatal>) -> Result<bool, Fatal> {
        self.spans.set(self.spans.get() + 1);
        let met = work();
        self.spans.set(self.spans.get() - 1);
        met
    }

    /// `done` with an unmet ending (`Fatal::Unmet`) as `Ok(false)` where a combinator takes it.
    fn unmet_or(&self, done: Result<bool, Fatal>) -> Result<bool, Fatal> {
        match done {
            Err(Fatal::Unmet(why)) if self.handled.get() > 0 => {
                self.unmet.replace(Some(why));
                Ok(false)
            }
            other => other,
        }
    }

    /// A try's ending: one that gave up (`Fatal::Unmet`, an `until` past its `max`) is a try that was not met.
    fn tried(&self, done: Result<bool, Fatal>) -> Result<bool, Fatal> {
        match done {
            Err(Fatal::Unmet(why)) => {
                self.unmet.replace(Some(why));
                Ok(false)
            }
            other => other,
        }
    }

    /// The items in order: the first unmet ends it.
    fn seq(&self, items: &[Workflow], item: Option<&Item>) -> Result<bool, Fatal> {
        for t in items {
            if !self.term(t, item)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `until(c, A) = (¬c·A)*·c`: `c` is asked first; while it does not hold, the body runs and `c` is asked again. `max`
    /// bounds the body's runs: past `max` runs with `c` still not holding the `until` fails (`Fatal::Unmet`), which a
    /// `choice` or an `attempt` takes as a failed try and anything else passes on. A body that ends unmet goes round
    /// again. (The run's goal is asked at launch with the run's other evaluators: a run whose goal holds does not start.)
    fn until(&self, c: &Condition, body: &Workflow, max: Option<u32>, item: Option<&Item>) -> Result<bool, Fatal> {
        let mut done = 0;
        // the run's goal is asked after every session with the run's other evaluators: a pass that ran one reads that
        let goal = self.goal() == Some(c.as_str());
        let mut sessions = None;
        // the run's launch evaluation comes first: a goal that holds already ends the run before its body
        self.relentless().start()?;
        loop {
            // before the run's `--from` nothing is asked: the body runs (skipping) until the run comes to it
            if self.began() {
                let read = (goal && sessions.is_none_or(|n| self.sessions() > n)).then(|| self.goal_holds()).flatten();
                if read.map_or_else(|| self.holds(c.as_str(), true), Ok)? {
                    return Ok(true);
                }
                if let Some(m) = max.filter(|m| done >= *m) {
                    return Err(Fatal::Unmet(format!("`until: {}` exhausted `max: {m}` without holding", c.as_str())));
                }
            }
            self.check_limits()?;
            sessions = Some(self.sessions());
            let ran = self.ran.get();
            // an inner `until` past its `max` gave up, and ends this one too
            self.term(body, item)?;
            done += 1;
            // a body that ran no atom changed nothing: asking again would ask forever
            if self.ran.get() == ran && self.began() && !self.holds(c.as_str(), true)? {
                return Err(Fatal::Unmet(format!("`until: {}` cannot come to hold: its body ran nothing", c.as_str())));
            }
            // the repetition before the run's `--from` is the earlier run's, which stands
            if !self.began() {
                return Ok(true);
            }
        }
    }

    /// The body when every condition holds, else `otherwise` (none: nothing to do, which is met). An atom alone with no
    /// `otherwise` is the atom with its condition: skipped and recorded so when it does not apply.
    fn when(&self, c: &Conditions, body: &Workflow, otherwise: Option<&Workflow>, item: Option<&Item>) -> Result<bool, Fatal> {
        if let (None, Some(mut n)) = (otherwise, listing::node(&self.shared.spec, body)) {
            let all = c.all();
            n.when = Some(if all.len() == 1 { OneOrMany::One(all[0].clone()) } else { OneOrMany::Many(all) });
            return self.run_node(&n, item);
        }
        let mut holds = true;
        for expr in c.all() {
            if !self.condition_holds(&expr, item)? {
                holds = false;
                break;
            }
        }
        match (holds, otherwise) {
            (true, _) => self.term(body, item),
            (false, Some(o)) => self.term(o, item),
            (false, None) => Ok(true),
        }
    }

    /// Whether condition `expr` holds now, asked as a condition (its flip is no regression): a command is met on exit 0;
    /// an expression is read over its evaluators, each asked afresh.
    fn condition_holds(&self, expr: &str, item: Option<&Item>) -> Result<bool, Fatal> {
        if !is_command(expr) {
            return self.holds(expr, false);
        }
        let mut vars = self.shared.vars.clone();
        vars.extend(self.scoped.borrow().clone());
        if let Some(i) = item {
            vars.extend(i.vars.clone());
        }
        let command = super::template::render(expr, &vars).map_err(Fatal::from_message)?;
        let command = super::commands::absolutize_in(&self.home, &command);
        let name = format!("when-{}", crate::util::truncate(&command, 40));
        let e = self.condition(&crate::core::model::Evaluator::command(name, crate::core::model::CommandEvaluator::new(&command)));
        if let Some(error) = e.error() {
            return Err(Fatal::from_message(format!("whether `{expr}` holds can't be told: {error}")));
        }
        Ok(e.met())
    }

    /// The items in order, each an attempt of its own: the first that is met and is kept ends it; a try that is not met is
    /// rolled back and the next one starts from what the run kept.
    fn choice(&self, items: &[Workflow], item: Option<&Item>) -> Result<bool, Fatal> {
        self.settle()?;
        for t in items {
            let met = self.tried(self.term(t, item))?;
            if !met {
                Relentless::rollback(self)?;
            } else if kept(Relentless::attempt(self)?) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The body as one attempt: kept when `keep_if` holds (none: when the body is met), else rolled back.
    fn attempt_of(&self, body: &Workflow, keep_if: Option<&Condition>, item: Option<&Item>) -> Result<bool, Fatal> {
        self.settle()?;
        let met = self.tried(self.term(body, item))?;
        let keep = match keep_if {
            Some(c) => self.holds(c.as_str(), true)?,
            None => met,
        };
        if keep {
            return Ok(kept(Relentless::attempt(self)?));
        }
        Relentless::rollback(self)?;
        Ok(false)
    }

    /// Attempt what the run staged, so the next work starts a span of its own (a choice's try, an attempt).
    fn settle(&self) -> Result<(), Fatal> {
        if self.unattempted_span().is_some() {
            Relentless::attempt(self)?;
        }
        Ok(())
    }

    /// The body once per item of the `each` `w`, in order, the item's variables set for it: the first unmet ends it.
    fn each(&self, w: &Workflow, outer: Option<&Item>) -> Result<bool, Fatal> {
        let Workflow::Each { items_source, body, .. } = w else { unreachable!("an each") };
        let Some(items) = self.items(&listing::id_of(w), items_source, outer)? else { return Ok(true) };
        for one in items {
            if !self.bound(one.vars.clone(), || self.term(body, Some(&one)))? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The term an import stands for (resolved now if it was not), with its `with:` variables set for it; then the slots'
    /// postcondition its export left for after it.
    fn import(&self, imp: &Import, item: Option<&Item>) -> Result<bool, Fatal> {
        let now;
        let imp = if imp.resolved.is_some() {
            imp
        } else {
            now = self.resolve_import(imp.clone())?;
            let Workflow::Import(i) = &now else { unreachable!("an import resolves to an import") };
            i.as_ref()
        };
        let term = imp.resolved.as_deref().expect("resolved");
        let mut all = self.shared.vars.clone();
        all.extend(self.scoped.borrow().clone());
        let mut with = BTreeMap::new();
        for (k, v) in &imp.with {
            with.insert(k.clone(), crate::core::vars::render(v, &all).map_err(Fatal::from_message)?);
        }
        let met = self.bound(with, || self.term(term, item));
        Ok(met? && self.slots_met(&imp.slots.postcondition)?)
    }

    /// `work` with `vars` bound over the workflow's variables (its strings' and its prompts'), unbound after it.
    fn bound(&self, vars: BTreeMap<String, String>, work: impl FnOnce() -> Result<bool, Fatal>) -> Result<bool, Fatal> {
        let (scoped, run) = (self.scoped.borrow().clone(), self.vars_now());
        self.scoped.borrow_mut().extend(vars.clone());
        self.extend_vars(vars);
        let met = work();
        *self.scoped.borrow_mut() = scoped;
        self.replace_vars(run);
        met
    }

    /// Whether every check of an import's postcondition slot is met.
    fn slots_met(&self, post: &[super::format::Check]) -> Result<bool, Fatal> {
        for c in post {
            let e = match (c.evaluator(), c.command()) {
                (Some(n), _) => self.named_evaluator(n)?,
                (None, Some(cmd)) => self.named_evaluator(cmd).unwrap_or_else(|_| crate::core::model::Evaluator::command(cmd,
                    crate::core::model::CommandEvaluator::new(cmd))),
                _ => continue,
            };
            if !self.ask_afresh(&c.marked(e), true).met() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// One atom (or one task's tries): its node from the listing, run by its kind.
    fn atom(&self, w: &Workflow, item: Option<&Item>) -> Result<bool, Fatal> {
        match listing::node(&self.shared.spec, w) {
            Some(n) => self.run_node(&n, item),
            None => match w {
                Workflow::Ref(name) => Err(Fatal::from_message(format!("no atom named `{name}` under `atoms:`"))),
                other => Err(Fatal::from_message(format!("`{}` is no atom", crate::algebra::head(other)))),
            },
        }
    }

    /// The atom `n` run, an unmet ending taken by the combinator above it (`Ok(false)`, its staged work rolled back unless a
    /// span decides it), else a failure.
    pub(super) fn run_node(&self, n: &Node, item: Option<&Item>) -> Result<bool, Fatal> {
        self.number_in(n);
        self.ran.set(self.ran.get() + 1);
        // the run's ceilings (`limits:`, an operator's stop) before every atom
        self.check_limits()?;
        let (before, sessions) = (crate::workflow::uncommitted(&self.project), self.sessions());
        let met = self.unmet_or(self.node(n, item).map(|()| true))?;
        if !met && self.spans.get() == 0 {
            if self.unattempted_span().is_some() {
                Relentless::rollback(self)?;
            }
            // what an unmet script left in the tree is no one's: the next atom starts from what the run kept
            crate::workflow::take_back_since(&self.project, &before);
        }
        // the run's goal holds after the atom's sessions, its work kept: the run is done
        if met && self.spans.get() == 0 && self.sessions() > sessions && self.goal_holds() == Some(true) {
            return Err(self.end_goal_met());
        }
        Ok(met)
    }

    /// The listing knows `n` (a Rust term's atom first run here gets its number now).
    fn number_in(&self, n: &Node) {
        if self.list.borrow().iter().any(|s| s.id == n.id) {
            return;
        }
        self.settings.learn(&n.id, n.settings.as_ref());
        self.shared.settings.learn(&n.id, n.settings.as_ref());
        let phase = super::format::Phase { id: listing::WORKFLOW.into(), name: listing::WORKFLOW.into(), before: vec![], after: vec![],
                                           meta: None, nodes: vec![n.clone()] };
        let program = super::format::WorkflowSpec { phases: vec![phase], ..self.shared.spec.clone() };
        self.list.borrow_mut().extend(super::number::number(&program));
    }

    /// One atom of the workflow (for an item of its `each`, if any), by its kind: its contract registered, switched off or
    /// not applying (skipped), its precondition, its commands around its work.
    fn node(&self, step: &Node, item: Option<&Item>) -> Result<(), Fatal> {
        if matches!(step.kind, Kind::Skip) || (step.kind == Kind::Condition && step.checks.is_empty()) {
            return Ok(());
        }
        let num = self.list.borrow().iter().find(|n| n.id == step.id).cloned().expect("numbered");
        let ctx = self.ctx(step, &num, item.cloned());
        self.register_constraints(&ctx)?;
        self.register_contract(&ctx)?;
        if self.off(&ctx)? || !self.applies_to(&ctx)? {
            return Ok(());
        }
        let reached = self.reaches(&ctx);
        if reached {
            self.precondition(&ctx)?;
            self.commands(&ctx, &step.before)?;
        }
        let done = match step.kind {
            Kind::Script => self.script(&ctx, step.run.as_deref().unwrap_or_default()),
            Kind::Agent => self.agent(&ctx),
            Kind::Gate => self.gate(&ctx),
            Kind::Exam => self.exam(&ctx),
            Kind::Condition => self.condition_atom(&ctx),
            Kind::Each | Kind::Par | Kind::Skip => Ok(()),
        };
        if let (Err(_), Some(command)) = (&done, &step.on_fail) {
            // the atom ends the run unmet: what it left up (a deployment) is taken down before the error goes on
            let said = self.run_command(&ctx, command).map_or_else(|e| e.to_string(), |o| o.lines().last().unwrap_or_default().to_string());
            eprintln!("{}: on_fail: {said}", ctx.label);
        }
        done?;
        if reached {
            self.commands(&ctx, &step.after)?;
        }
        Ok(())
    }

    /// A condition atom with a postcondition: met when its checks are now, else it fails like an unmet atom.
    fn condition_atom(&self, ctx: &super::commands::Ctx) -> Result<(), Fatal> {
        if !self.runs(&ctx.label)? {
            return Ok(());
        }
        for check in &ctx.step.checks {
            let e = self.check_to_evaluator(ctx, check)?;
            let evaluation = self.ask_afresh(&e, false);
            if !evaluation.met() {
                self.record(&ctx.label, "condition", false, evaluation.rationale());
                return self.fail(&ctx.label, &format!("{}: {}", e.name, evaluation.rationale()));
            }
        }
        self.record(&ctx.label, "condition", true, "its postcondition holds");
        self.flush()
    }

    /// The items of the `each` `id` (its file's names filled in), in order; none when the run starts after it (`--from`)
    /// and its items file is not there yet.
    pub(super) fn items(&self, id: &str, src: &super::format::Items, outer: Option<&Item>) -> Result<Option<Vec<Item>>, Fatal> {
        let mut vars = self.shared.vars.clone();
        vars.extend(self.scoped.borrow().clone());
        if let Some(i) = outer {
            vars.extend(i.vars.clone());
        }
        let file = super::template::render(&src.file, &vars).map_err(|e| anyhow::anyhow!("atom `{id}`: {e}"))?;
        // a run that starts after the loop (`--from`) may have no items file yet (a project that never got that far)
        let before_from = self.run.from.as_deref().is_some_and(|f| !self.seen().iter().any(|s| s == f));
        if before_from && !self.project.join(&file).is_file() {
            return Ok(None);
        }
        super::run::items_in(&self.project, &file, src).map(Some).map_err(|e| anyhow::anyhow!("atom `{id}`: {e}").into())
    }
}

/// A direct-style function in a term's place, run as it is on this thread's current run: met when it returns `Ok`, not
/// met when it was not met; any other ending ends the term.
fn direct(f: &Direct) -> Result<bool, Fatal> {
    match (f.0)() {
        Ok(()) => Ok(true),
        Err(Fatal::Unmet(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

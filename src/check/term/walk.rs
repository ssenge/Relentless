//! The walk over a term in the order it runs: what is available before each node (the inputs and what ran before it
//! writes), each atom's `reads` held to it, each `par`'s branches held apart, and each condition handed to
//! [`super::conditions`].

use super::{Engine, Finding, Scope, Severity};
use crate::problem::Problem;
use crate::protect::overlap::{relate, Relation};
use crate::workflow::term::{Contract, Workflow};

/// What an atom without `writes` may write: anything.
const EVERYTHING: &str = "**";

/// The walk's state: the scope, the findings so far and the names of the atoms being expanded (a cycle stops there).
pub(super) struct Walk<'a> {
    pub(super) scope: &'a Scope,
    pub(super) out: Vec<Finding>,
    expanding: Vec<String>,
}

impl<'a> Walk<'a> {
    pub(super) fn new(scope: &'a Scope) -> Walk<'a> {
        Walk { scope, out: vec![], expanding: vec![] }
    }

    /// A finding of `severity` at `at`, once (an atom named twice is checked where each use runs).
    pub(super) fn find(&mut self, severity: Severity, at: &str, message: String) {
        let f = Finding { severity, problem: Problem::new(at, message) };
        if !self.out.contains(&f) {
            self.out.push(f);
        }
    }

    /// Checks the term `w` at `at` with `avail` available before it; what is available after it when it is met.
    pub(super) fn term(&mut self, at: &str, w: &Workflow, avail: Vec<String>) -> Vec<String> {
        match w {
            Workflow::Ref(name) => self.named(at, name, avail),
            Workflow::Seq { items, .. } => {
                items.iter().enumerate().fold(avail, |now, (i, t)| self.term(&format!("{at}.seq[{i}]"), t, now))
            }
            // an `until` is a key of its node: inside an atom's mapping, beside a combinator's head
            Workflow::Until { condition, body, .. } => {
                let key = contract_of(body).map_or(String::new(), |(k, _)| format!(".{k}"));
                self.combinator_condition(&format!("{at}{key}.until"), condition.as_str());
                self.term(at, body, avail)
            }
            Workflow::When { condition, body, otherwise } => {
                let all = condition.all();
                for (i, c) in all.iter().enumerate() {
                    let here = if all.len() == 1 { format!("{at}.when") } else { format!("{at}.when[{i}]") };
                    self.combinator_condition(&here, c);
                }
                let then = self.term(&format!("{at}.do"), body, avail.clone());
                let other = match otherwise {
                    Some(o) => self.term(&format!("{at}.else"), o, avail),
                    None => avail,
                };
                meet(&then, &other)
            }
            Workflow::Choice { items } => {
                let afters: Vec<Vec<String>> =
                    items.iter().enumerate().map(|(i, t)| self.term(&format!("{at}.choice[{i}]"), t, avail.clone())).collect();
                afters.into_iter().reduce(|a, b| meet(&a, &b)).unwrap_or(avail)
            }
            Workflow::Attempt { body, keep_if } => {
                if let Some(c) = keep_if {
                    self.combinator_condition(&format!("{at}.keep_if"), c.as_str());
                }
                self.term(&format!("{at}.attempt"), body, avail)
            }
            Workflow::Par { items, .. } => self.par(at, items, avail),
            // an import is checked as the term it stands for: what its atoms read and write counts here
            Workflow::Import(imp) => match imp.resolved.as_deref() {
                Some(t) => self.term(&format!("{at}.import"), t, avail),
                None => avail,
            },
            Workflow::Each { lanes, body, .. } => {
                if lanes.is_some() {
                    self.lanes(at, body);
                }
                self.term(&format!("{at}.do"), body, avail)
            }
            atom => self.atom(at, atom, avail),
        }
    }

    /// The atom named `name`: its findings at `atoms.<name>`. One nothing names is the lowering's problem in a file and
    /// an error of a term built in Rust.
    fn named(&mut self, at: &str, name: &str, avail: Vec<String>) -> Vec<String> {
        let Some(target) = self.scope.atoms.get(name) else {
            if self.scope.engine == Engine::Interpreter {
                self.find(Severity::Error, at, format!("no atom named `{name}` (give it with `Relentless::atoms`)"));
            }
            return avail;
        };
        if self.expanding.iter().any(|n| n == name) {
            return avail;
        }
        self.expanding.push(name.to_string());
        let here = format!("atoms.{name}");
        // a named atom's keys sit right under its name (`atoms.<name>.reads`)
        let after = match contract_of(target) {
            Some((_, c)) => self.contracted(&here, &c, avail),
            None => self.term(&here, target, avail),
        };
        self.expanding.pop();
        after
    }

    /// An atom in a term's place `at` (its keys under its head key: `<at>.agent.reads`).
    fn atom(&mut self, at: &str, w: &Workflow, avail: Vec<String>) -> Vec<String> {
        let Some((key, c)) = contract_of(w) else { return avail };
        let at = if key.is_empty() { at.to_string() } else { format!("{at}.{key}") };
        self.contracted(&at, &c, avail)
    }

    /// The atom whose keys are at `at`, of contract `c`: its reads held to `avail`, its conditions checked; `avail` with
    /// what it writes.
    fn contracted(&mut self, at: &str, c: &Contract, mut avail: Vec<String>) -> Vec<String> {
        self.contract_conditions(at, c);
        let scope = self.scope;
        match (&c.reads, &scope.default_reads) {
            (Some(own), _) => own.iter().enumerate().for_each(|(i, r)| self.read(&format!("{at}.reads[{i}]"), "it", r, &avail)),
            // a read inherited from `defaults:` is reported where the atom is
            (None, Some(inherited)) => inherited.iter().for_each(|r| self.read(at, "it (by `defaults.reads`)", r, &avail)),
            (None, None) => {}
        }
        avail.extend(self.writes_of(c).unwrap_or_else(|| vec![EVERYTHING.to_string()]));
        avail
    }

    /// The read `r` at `at` (of the atom `who`) held to what is available.
    fn read(&mut self, at: &str, who: &str, r: &str, avail: &[String]) {
        let relations: Vec<Relation> = avail.iter().map(|g| relate(r, g)).collect();
        if relations.contains(&Relation::Subset) {
            return;
        }
        match avail.iter().zip(&relations).find(|(_, rel)| **rel == Relation::Overlap) {
            Some((g, _)) => self.find(Severity::Warning, at, format!("{who} reads `{r}`, which may or may not be written \
                before it: it overlaps `{g}` (an input, or written earlier) without lying inside it")),
            None => self.find(Severity::Error, at, format!("{who} reads `{r}`, but no atom before it writes it on every \
                path and it is not among what the workflow `reads` from outside")),
        }
    }

    /// The writes of an atom's contract: its own, else the defaults'; none: anything.
    fn writes_of(&self, c: &Contract) -> Option<Vec<String>> {
        c.writes.clone().or_else(|| self.scope.default_writes.clone())
    }

    /// The branches of a `par`, each from what was available before it (never a sibling's writes), held apart; after
    /// it, what every branch writes.
    fn par(&mut self, at: &str, items: &[Workflow], avail: Vec<String>) -> Vec<String> {
        let mut writes: Vec<(String, Option<Vec<String>>)> = vec![];
        for (i, t) in items.iter().enumerate() {
            let here = format!("{at}.par[{i}]");
            let w = self.may_write(t);
            match &w {
                None => self.no_writes(&here, "this branch"),
                Some(w) => self.apart(&here, w, &writes),
            }
            writes.push((here, w));
        }
        let mut after = avail.clone();
        for (i, t) in items.iter().enumerate() {
            let branch = self.term(&format!("{at}.par[{i}]"), t, avail.clone());
            after.extend(branch.into_iter().filter(|g| !avail.contains(g)));
        }
        after
    }

    /// An error at `at` for each earlier branch whose writes may share a path with `w`.
    fn apart(&mut self, at: &str, w: &[String], earlier: &[(String, Option<Vec<String>>)]) {
        for (there, theirs) in earlier {
            let clash = theirs.iter().flatten().flat_map(|b| w.iter().map(move |a| (a, b))).find(|(a, b)| relate(a, b) != Relation::Disjoint);
            if let Some((a, b)) = clash {
                self.find(Severity::Error, at, format!("this branch writes `{a}`, which may share paths with `{b}` written by \
                    the parallel branch at {there}: parallel branches write disjoint paths"));
            }
        }
    }

    /// The lanes of an `each` run its body at once, once per item: what the body writes must differ per item.
    fn lanes(&mut self, at: &str, body: &Workflow) {
        let here = format!("{at}.do");
        match self.may_write(body) {
            None => self.no_writes(&here, "the body of an `each` with `lanes`"),
            Some(ws) => {
                for w in ws.iter().filter(|w| !w.contains("{{ item") && !w.contains("{{item")) {
                    self.find(Severity::Error, &here, format!("every lane of this `each` writes `{w}`: its lanes run at once, \
                        so what each writes must differ per item (name `{{{{ item }}}}` in it)"));
                }
            }
        }
    }

    /// The warning of a parallel branch that declares no `writes`.
    fn no_writes(&mut self, at: &str, what: &str) {
        self.find(Severity::Warning, at, format!("{what} has an atom without `writes` (it may write anything), so the \
            check can't tell it apart from the work beside it"));
    }

    /// Everything any atom of `w` may write; none when one of them may write anything.
    fn may_write(&mut self, w: &Workflow) -> Option<Vec<String>> {
        if let Some((_, c)) = contract_of(w) {
            return self.writes_of(&c);
        }
        let children: Vec<&Workflow> = match w {
            Workflow::Ref(name) => {
                if self.expanding.iter().any(|n| n == name) {
                    return Some(vec![]);
                }
                let Some(target) = self.scope.atoms.get(name) else { return Some(vec![]) };
                self.expanding.push(name.clone());
                let out = self.may_write(target);
                self.expanding.pop();
                return out;
            }
            Workflow::Seq { items, .. } | Workflow::Choice { items, .. } | Workflow::Par { items, .. } => items.iter().collect(),
            Workflow::When { body, otherwise, .. } => std::iter::once(body.as_ref()).chain(otherwise.as_deref()).collect(),
            Workflow::Until { body, .. } | Workflow::Each { body, .. } | Workflow::Attempt { body, .. } => vec![body.as_ref()],
            Workflow::Import(imp) => vec![imp.resolved.as_deref()?],
            // a Rust function may write anything
            Workflow::Direct(_) => return None,
            _ => vec![],
        };
        let mut all = vec![];
        for c in children {
            all.extend(self.may_write(c)?);
        }
        Some(all)
    }
}

/// An atom's key in its node (`task`, …) and its contract; none for a skip, a block, a Rust function or a combinator.
pub(super) fn contract_of(w: &Workflow) -> Option<(&'static str, Contract)> {
    Some(match w {
        Workflow::Task(a) => ("task", a.contract()),
        Workflow::Script(a) => ("script", a.contract()),
        Workflow::Gate(a) => ("gate", a.contract()),
        Workflow::Condition(a) => ("condition", a.contract()),
        Workflow::Exam(a) => ("exam", a.contract()),
        _ => return None,
    })
}

/// What is surely available after both `a` and `b`: each glob of one that lies inside a glob of the other.
fn meet(a: &[String], b: &[String]) -> Vec<String> {
    let inside = |g: &String, other: &[String]| other.iter().any(|o| relate(g, o) == Relation::Subset);
    let mut out: Vec<String> = a.iter().filter(|g| inside(g, b)).cloned().collect();
    let more: Vec<String> = b.iter().filter(|g| inside(g, a) && !out.contains(g)).cloned().collect();
    out.extend(more);
    out
}

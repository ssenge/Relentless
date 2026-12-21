//! The conditions of a term: each parses, and every evaluator it names resolves, as the executor resolves one: an evaluator given by name (`evaluators:`, `Relentless::evaluators`), else a file the project's evaluator
//! folders hold (`rlt/evaluators/<name>.sh|.md`, then `~/.rlt/evaluators/`).

use super::walk::Walk;
use super::Severity;
use crate::core::model::{Evaluation, Evaluator};
use crate::workflow::term::{Contract, Invariant};

impl Walk<'_> {
    /// The condition of a combinator (`until`, `when`, `keep_if`): an expression over evaluators (a command, a `when`
    /// can be, is its own check's: `rlt check` of the file reads it).
    pub(super) fn combinator_condition(&mut self, at: &str, expr: &str) {
        if !crate::exec::term::is_command(expr) {
            self.condition(at, expr);
        }
    }

    /// An atom's precondition, postcondition (the evaluators it names) and invariant.
    pub(super) fn contract_conditions(&mut self, at: &str, c: &Contract) {
        for (i, p) in c.precondition.iter().enumerate() {
            self.condition(&format!("{at}.precondition[{i}]"), p.as_str());
        }
        for (i, check) in c.postcondition.iter().enumerate() {
            if let Some(name) = check.evaluator() {
                self.evaluator(&format!("{at}.postcondition[{i}]"), name);
            }
        }
        if let Some(inv) = &c.invariant {
            self.invariant(&format!("{at}.invariant"), inv);
        }
    }

    /// An invariant's conditions and ratchets: each an evaluator's name.
    pub(super) fn invariant(&mut self, at: &str, inv: &Invariant) {
        for (i, name) in inv.conditions.iter().enumerate() {
            self.evaluator(&format!("{at}.conditions[{i}]"), name);
        }
        for name in inv.ratchet.keys() {
            self.evaluator(&format!("{at}.ratchet.{name}"), name);
        }
    }

    /// The condition `expr` at `at`: it parses (over stand-ins for the evaluators it names) and each name resolves.
    fn condition(&mut self, at: &str, expr: &str) {
        let names = match crate::core::stop::evaluator_names(expr) {
            Ok(n) => n,
            Err(e) => return self.find(Severity::Error, at, format!("the condition `{expr}` does not parse: {e:#}")),
        };
        let stand_ins: Vec<Evaluator> = names.iter().map(|n| Evaluator::native(n, |_| Evaluation::binary(true))).collect();
        if let Err(e) = crate::core::stop::validate(expr, &stand_ins) {
            return self.find(Severity::Error, at, format!("{e:#}"));
        }
        for n in &names {
            self.evaluator(at, n);
        }
    }

    /// The evaluator `name` at `at` resolves.
    fn evaluator(&mut self, at: &str, name: &str) {
        if self.scope.evaluators.contains(name) {
            return;
        }
        let project = &self.scope.project;
        let folder = self.scope.folder.clone().unwrap_or_else(|| crate::paths::config_base(project));
        if let Err(e) = crate::core::evaluators::resolve_any(name, &folder, project) {
            self.find(Severity::Error, at, format!("{e:#}"));
        }
    }
}

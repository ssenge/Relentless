//! What a term's names resolve to on a run: its declared evaluators, its modules and roles, and the conditions over evaluators ([`Relentless::holds`]). The executor that runs a term is
//! [`crate::exec`]; these are the library calls it makes, and direct Rust makes them too.

use std::collections::BTreeMap;

use super::{Fatal, Relentless};
use crate::core::model::Evaluator;
use crate::workflow::modules::{Module, Modules};
use crate::workflow::term::{Import, Workflow};

/// What the names of a term resolve to beside the files: the evaluators the run declares (in a condition or a postcondition). An evaluator not here is its file.
#[derive(Clone, Default)]
pub(in crate::driver) struct Named {
    evaluators: BTreeMap<String, Evaluator>,
    /// the modules an [`Workflow::Import`] names, and what was wrong with them when they were given
    modules: Modules,
    module_problems: Vec<crate::problem::Problem>,
    /// the roles an agent atom names (`roles:`); none: the defaults
    roles: Option<crate::workflow::RolesSpec>,
}

impl Relentless {
    /// The evaluators a workflow file's `evaluators:` declares (a command, a metric, a score: what has no file), by their
    /// names (the last of a name wins). Any other name is its evaluator's file ([`Self::named_evaluator`]).
    pub fn evaluators(mut self, evaluators: impl IntoIterator<Item = Evaluator>) -> Relentless {
        self.named.evaluators.extend(evaluators.into_iter().map(|e| (e.name.clone(), e)));
        self
    }

    /// The roles an agent atom names with `role` (a workflow file's `roles:`); none given: [`Roles::defaults`] from the
    /// agents installed here.
    ///
    /// [`Roles::defaults`]: crate::workflow::Roles::defaults
    pub fn roles(mut self, roles: crate::workflow::RolesSpec) -> Relentless {
        self.named.roles = Some(roles);
        self
    }

    /// The run's roles: the ones given ([`Self::roles`], read from the project), else the defaults.
    pub(crate) fn run_roles(&self) -> anyhow::Result<crate::workflow::Roles> {
        match &self.named.roles {
            Some(spec) => crate::workflow::Roles::of(spec, &self.dir),
            None => crate::workflow::Roles::defaults(),
        }
    }

    /// The modules the workflow imports from (a workflow file's `modules:`): their exports are what an import names
    /// (`<module>.<export>`); a dependency none of them is named after is loaded from its path.
    pub fn modules(mut self, modules: impl IntoIterator<Item = Module>) -> Relentless {
        (self.named.modules, self.named.module_problems) = Modules::of(modules);
        self
    }

    /// The export `name` of one of [`Self::modules`]: the import with the term it stands for; the `Err` says why there is none.
    pub(crate) fn resolve_import(&self, name: impl Into<Import>) -> Result<Workflow, Fatal> {
        let problems = if self.named.module_problems.is_empty() {
            match self.named.modules.import(&name.into()) {
                Ok(w) => return Ok(w),
                Err(p) => p,
            }
        } else {
            self.named.module_problems.clone()
        };
        Err(Fatal::from_message(problems.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))
    }

    /// The static check of `w` before running it ([`crate::check::term::workflow`]): its names resolved as
    /// [`Self::run_term`] resolves them, what its outermost term `reads` as what it takes from outside. Nothing runs.
    pub(crate) fn check(&self, w: &Workflow) -> Vec<crate::check::term::Finding> {
        let scope = crate::check::term::Scope {
            inputs: crate::check::term::inputs_of(w),
            evaluators: self.named.evaluators.keys().cloned().collect(),
            project: self.dir.clone(),
            folder: Some(self.base()),
            modules: self.named.modules.clone(),
            ..Default::default()
        };
        let given = self.named.module_problems.iter().cloned();
        let mut findings: Vec<_> = given.map(|problem| crate::check::term::Finding { severity: crate::check::term::Severity::Error, problem }).collect();
        findings.extend(crate::check::term::workflow(w, &scope));
        findings
    }

    /// Whether the condition `expr` holds now: each evaluator it names asked afresh (the world may have changed since it
    /// was last asked), then the expression read over their evaluations. An evaluator that cannot tell is an `Err`.
    pub(crate) fn holds(&self, expr: &str, evaluate: bool) -> Result<bool, Fatal> {
        crate::core::contract::holds(expr, |name| {
            let mut evaluator = self.named_evaluator(name).map_err(|e| e.to_string())?;
            let evaluation = self.ask_afresh(&evaluator, evaluate);
            if let Some(error) = evaluation.error() {
                return Err(format!("`{name}` can't tell: {error}"));
            }
            evaluator.apply(evaluation);
            Ok(evaluator)
        })
        .map_err(|e| Fatal::from_message(format!("condition `{expr}`: {e}")))
    }

    /// `j`'s evaluation, run again even when this window asked it already.
    pub(crate) fn ask_afresh(&self, j: &Evaluator, evaluate: bool) -> crate::core::model::Evaluation {
        self.evaluations.borrow_mut().remove(&j.name);
        if evaluate { self.evaluate(j) } else { self.condition(j) }
    }

    /// The evaluators the run declares, by name.
    pub(crate) fn declared_evaluators(&self) -> BTreeMap<String, Evaluator> {
        self.named.evaluators.clone()
    }

    /// The evaluator named `name`: one the run declares ([`Relentless::evaluators`]), else its file ([`file_evaluator`]).
    pub(crate) fn named_evaluator(&self, name: &str) -> Result<Evaluator, Fatal> {
        if let Some(e) = self.named.evaluators.get(name) {
            return Ok(e.clone());
        }
        file_evaluator(name, &self.base(), &self.dir)
    }
}

/// The evaluator `name` from its file: a path in the workflow's folder `base` (one with a `/` or an extension, or an
/// absolute one: a module's, rebased to its folder, named after its stem), else `evaluators/<name>.sh` or `.md` in `base`,
/// else in the `project`'s `rlt/evaluators/`.
pub(crate) fn file_evaluator(name: &str, base: &std::path::Path, project: &std::path::Path) -> Result<Evaluator, Fatal> {
    let path = std::path::Path::new(name);
    let shown = if path.is_absolute() { path.file_stem().and_then(|s| s.to_str()).unwrap_or(name) } else { name };
    match crate::core::evaluators::resolve_any(name, base, project).map_err(Fatal::Other)? {
        crate::core::model::EvaluatorKind::Llm { path, .. } => Ok(Evaluator::rubric(shown, path)),
        crate::core::model::EvaluatorKind::Script { path } => Ok(Evaluator::script(shown, path)),
        _ => Err(Fatal::from_message(format!("evaluator `{name}`: a file is a script or a rubric"))),
    }
}


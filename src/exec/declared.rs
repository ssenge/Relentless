//! The evaluators a workflow file declares under `evaluators:` (A-38): each made into an evaluator, and the problems of its
//! shape. An atom's `evaluators` name them as `{ evaluator: <name> }`, the hooks files too.

use std::collections::BTreeMap;
use std::path::Path;

use super::format::WorkflowSpec;
use super::context::Shared;
use super::{form, template};
use crate::core::config::TemplateSel;
use crate::core::model::{CommandEvaluator, Evaluator};
use crate::metrics::spec::{self, Declared};

/// The marker a hooks entry `{ evaluator: <name> }` becomes in the command lists the hooks pass around.
pub const HOOK: &str = "@evaluator:";

/// The declared evaluator `name` of the workflow, or why there is none. The project is where a score evaluator's definition file
/// is looked for and a template evaluator's document; the workflow's folder and names fill in a template evaluator's paths.
pub fn evaluator(shared: &Shared, name: &str) -> Result<Evaluator, String> {
    evaluator_of(&shared.spec, (&shared.project, &shared.home), &shared.vars, name)
}

/// [`evaluator`] from its parts: the workflow, the project and the workflow's folder, and the names for a template's paths.
pub fn evaluator_of(workflow: &WorkflowSpec, (project, home): (&Path, &Path), vars: &BTreeMap<String, String>, name: &str) -> Result<Evaluator, String> {
    let o = workflow.evaluators.get(name).ok_or_else(|| format!("no evaluator `{name}` is declared under `evaluators:`"))?;
    let evaluator = match (&o.metric, &o.score, &o.command, &o.template) {
        (_, _, Some(c), _) => Evaluator::command(name, CommandEvaluator::new(c.as_str()).path(o.path.iter().cloned())),
        (Some(m), _, _, _) => Evaluator::metric(name, spec::metric_evaluator(m, o.max, o.min)),
        (_, Some(s), _, _) => Evaluator::score(name, spec::score_evaluator(s, o.max, o.min, project)),
        (_, _, _, Some(t)) => template(home, vars, name, t)?,
        _ => return Err(format!("evaluator `{name}` declares none of `metric`, `score`, `command` or `template`")),
    };
    let evaluator = match o.timeout {
        Some(secs) => evaluator.timeout(secs),
        None => evaluator,
    };
    Ok(o.marked(evaluator))
}

/// A template evaluator: the document against the template, as [`super::form`] says.
fn template(home: &Path, vars: &BTreeMap<String, String>, name: &str, t: &TemplateSel) -> Result<Evaluator, String> {
    let fill = |what: &str, text: &str| template::render(text, vars).map_err(|e| format!("evaluators.{name}.{what}: {e}"));
    let (doc, from) = (fill("doc", &t.doc)?, fill("from", &t.from)?);
    let placeholder = t.placeholder.clone().unwrap_or_else(|| form::PLACEHOLDER.to_string());
    let template_file = home.join(&from);
    Ok(Evaluator::native(name, move |ctx| form::evaluation(ctx.dir(), &doc, &template_file, &placeholder)))
}

/// Every problem with the shape of the workflow file's `evaluators:`, each at its own key.
pub fn problems(workflow: &WorkflowSpec, home: &Path) -> Vec<String> {
    let mut out = vec![];
    for (name, o) in &workflow.evaluators {
        let shape = Declared {
            name,
            metric: o.metric.as_ref(),
            score: o.score.as_ref(),
            max: o.max,
            min: o.min,
            command: o.command.as_deref(),
            path: &o.path,
        };
        out.extend(spec::problems(&shape, home).iter().map(ToString::to_string));
        let others = [o.metric.is_some(), o.score.is_some(), o.command.is_some()];
        match (&o.template, others.iter().any(|x| *x)) {
            (Some(_), true) => out.push(format!("evaluators.{name}: a `template:` evaluator is that and nothing else")),
            (Some(t), false) => out.extend(form::problems("", "", t.placeholder.as_deref().unwrap_or(form::PLACEHOLDER)).err().map(|e| format!("evaluators.{name}: {e}"))),
            // settings alone (observe, inline, timeout, yield_after) are a file evaluator's, which the run resolves by name
            (None, false) if !settings_only(o) => out.push(format!("evaluators.{name}: declares none of `metric`, `score`, `command` or `template`")),
            (None, false) => {}
            (None, true) => {}
        }
    }
    out
}

/// Whether the declaration only sets a file evaluator's settings.
fn settings_only(o: &crate::core::config::EvaluatorOverride) -> bool {
    o.observe || o.inline.is_some() || o.timeout.is_some() || o.yield_after.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::EvaluatorKind;

    fn workflow(evaluators: &str) -> WorkflowSpec {
        WorkflowSpec::parse(&format!("evaluators:\n{evaluators}workflow: {{ seq: [] }}\n")).unwrap()
    }

    /// Each kind of declaration becomes its evaluator, with its timeout.
    #[test]
    fn a_declared_evaluator_is_made_of_its_declaration() {
        let p = workflow(
            "  tests: { command: pytest -q, path: [.venv/bin], timeout: 90 }\n  parse: { metric: { id: syntax.parse_errors }, max: 0 }\n  q: { score: { definition: swe-default, version: \"0.4\" }, min: 90 }\n",
        );
        let tests = evaluator_of(&p, (Path::new("/p"), Path::new("/h")), &BTreeMap::new(), "tests").unwrap();
        assert!(matches!(&tests.kind, EvaluatorKind::Command(c) if c.command == "pytest -q" && c.path == [".venv/bin"]));
        assert_eq!(tests.timeout, Some(90));
        assert!(matches!(evaluator_of(&p, (Path::new("/p"), Path::new("/h")), &BTreeMap::new(), "parse").unwrap().kind, EvaluatorKind::Metric(_)));
        assert!(matches!(evaluator_of(&p, (Path::new("/p"), Path::new("/h")), &BTreeMap::new(), "q").unwrap().kind, EvaluatorKind::Score(_)));
        assert!(evaluator_of(&p, (Path::new("/p"), Path::new("/h")), &BTreeMap::new(), "nope").unwrap_err().contains("no evaluator `nope`"));
    }

    /// A template evaluator is a native evaluator over its paths with the workflow's names filled in (what it says is tested in
    /// `form`); it is that and nothing else.
    #[test]
    fn a_template_evaluator_is_declared_with_its_paths() {
        let p = workflow("  form: { template: { doc: \"{{ out }}.md\", from: form.md } }\n");
        let vars = BTreeMap::from([("out".to_string(), "report".to_string())]);
        let j = evaluator_of(&p, (Path::new("/p"), Path::new("/h")), &vars, "form").unwrap();
        assert!(matches!(j.kind, EvaluatorKind::Native { .. }));
        assert!(evaluator_of(&p, (Path::new("/p"), Path::new("/h")), &BTreeMap::new(), "form").unwrap_err().contains("evaluators.form.doc"));
        let both = workflow("  x: { template: { doc: a, from: b }, command: true }\n");
        assert!(problems(&both, Path::new("/p"))[0].contains("is that and nothing else"));
    }

    /// The shape problems of a workflow file's declarations hold here too, and an empty declaration is one.
    #[test]
    fn a_declarations_shape_problems_are_listed_at_their_keys() {
        let p = workflow("  a: { command: x, max: 1 }\n  b: {}\n  c: { metric: { id: a.b } }\n");
        let found = problems(&p, Path::new("/p"));
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found[0].starts_with("evaluators.a: ") && found[1].starts_with("evaluators.b: ") && found[2].starts_with("evaluators.c: "));
        assert!(problems(&workflow("  ok: { command: true }\n"), Path::new("/p")).is_empty());
    }
}

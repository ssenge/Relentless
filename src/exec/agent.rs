//! An agent atom (A-37): its worker, its prompt and the sections of its brief, its checks and its
//! critic, run as a choice (one try unless the settings say more), the critic's open point kept for the next
//! gate.

use std::path::PathBuf;

use anyhow::anyhow;

use super::commands::Ctx;
use super::format::{Check, Review, Section};
use super::context::Exec;
use super::settings::AtomSettings;
use super::tries::Tries;
use super::{bases, inputs, rerun, standing};
use crate::core::model::Evaluator;
use crate::driver::{Fatal, Atom};
use crate::metrics::{Scope, ScoreEvaluator};
use crate::workflow::{Outcome, Assignment};

/// Repair rounds of an atom that sets none.
const REPAIRS: usize = 2;

impl Exec {
    /// Runs the agent atom of `ctx`: the worker's task through its choice, verified by the checks and the critic.
    pub fn agent(&self, ctx: &Ctx) -> Result<(), Fatal> {
        let s = self.rendered(ctx, self.settings.for_atom(&ctx.key, ctx.id()))?;
        s.second_opinion(&ctx.key)?;
        let mut step = self.worker(ctx)?;
        step = step.write_deny(self.deny_globs(ctx, &[&ctx.step.deny[..], &ctx.step.invariant.protected[..]].concat())?);
        if ctx.step.task.as_ref().is_some_and(|t| t.stage_only) {
            return self.staged(ctx, &s.worker_of(step)?);
        }
        let roles = self.roles.as_ref().ok_or_else(|| anyhow!("{}: an agent atom needs the workflow's `roles`", ctx.label))?;
        let (mut checks, mut extras) = (vec![], vec![]);
        for section in &ctx.step.sections {
            extras.push(self.section_text(ctx, section)?);
        }
        if let Some((score, guide)) = self.quality(ctx)? {
            checks.push(score);
            extras.push(guide);
        }
        if !extras.is_empty() {
            let text = crate::workflow::prompt_of(&step)?;
            step = step.prompt(format!("{text}\n\n{}", extras.join("\n\n")));
        }
        for check in &ctx.step.checks {
            if let Some(j) = self.check_evaluator(ctx, check)? {
                checks.push(j);
            }
        }
        let rubric = self.rubric(ctx);
        let critic = match (&rubric, s.no_critic()) {
            (Some(path), false) => Some(s.critic_of(roles.evaluator("critic", &format!("{}-review", ctx.key), path.clone()))?),
            _ => None,
        };
        let mut base = self.build_assignment(ctx, &s.worker_of(step)?, &s)?.critic_context(self.critic_brief(ctx, &s)?);
        for check in &checks {
            base = base.check(self.cached(check)?);
        }
        let repairs = s.repairs.or(ctx.step.repairs).unwrap_or(REPAIRS);
        let reviewed = critic.is_some();
        let outcome = self.climb(&Tries { ctx, base, critic, settings: &s, repairs })?;
        self.yielded_points(ctx, &checks)?;
        match outcome {
            Outcome::Accepted(point) if reviewed => self.open_point(&ctx.label, Some(&point)),
            Outcome::Done if reviewed => self.open_point(&ctx.label, None),
            _ => Ok(()),   // a refresh, or a run again that changed nothing, wasn't reviewed again: its points stand
        }
    }

    /// What a check that yielded left unmet goes to the next gate's humans, under its own label; a check that is met again
    /// (or never yielded) leaves none.
    fn yielded_points(&self, ctx: &Ctx, checks: &[Evaluator]) -> Result<(), Fatal> {
        for check in checks {
            let Some(y) = &check.yield_after else { continue };
            self.open_point(&format!("{} ({})", ctx.label, check.name), y.pending().as_deref())?;
        }
        Ok(())
    }

    /// The atom's settings with the names in its paths and commands filled in.
    pub fn rendered(&self, ctx: &Ctx, mut s: AtomSettings) -> Result<AtomSettings, Fatal> {
        let all = |v: Option<Vec<String>>| v.map(|v| v.iter().map(|x| self.render(ctx, x)).collect::<Result<Vec<_>, _>>()).transpose();
        s.inputs = all(s.inputs.take())?;
        s.outputs = all(s.outputs.take())?;
        s.note = s.note.take().map(|n| self.render(ctx, &n)).transpose()?;
        Ok(s)
    }

    /// The worker's prompt file: the atom's own, or `<dirs.prompts>/<id>.md`, in the workflow's folder.
    fn prompt_path(&self, ctx: &Ctx) -> PathBuf {
        let rel = ctx.step.prompt.clone().unwrap_or_else(|| format!("{}/{}.md", self.shared.spec.dirs.prompts, ctx.id()));
        self.home.join(rel)
    }

    /// The worker's session: its role's agent (the task's `role`, else `worker`; with no roles, the default agent), its
    /// prompt (a file in the workflow's folder, or the text itself), and what the task says of its session (the role's
    /// framing, its forward state, its confinement, the agent's extra arguments).
    fn worker(&self, ctx: &Ctx) -> Result<Atom, Fatal> {
        let task = ctx.step.task.as_deref();
        let (text, _) = crate::core::prompts::split(&ctx.step.prompt);
        let file = self.prompt_path(ctx).display().to_string();
        let role = task.and_then(|t| t.role.clone());
        let mut step = match (&self.roles, role.as_deref()) {
            (Some(r), Some(name)) if r.find(name).is_none() => {
                return Err(anyhow!("{}: no role `{name}` (the run's: {})", ctx.label, r.names().join(", ")).into());
            }
            (Some(r), name) if r.find(name.unwrap_or("worker")).is_some() => r.atom(name.unwrap_or("worker"), &ctx.key, file),
            (None, Some(name)) => return Err(anyhow!("{}: no role `{name}`: the run has no roles", ctx.label).into()),
            _ => Atom::new(ctx.key.clone()).prompt_file(file),
        };
        if let Some(text) = text {
            step.prompt_file = None;
            step = step.prompt(self.render(ctx, &text)?);
        } else if ctx.step.prompt.is_none() && !self.prompt_path(ctx).is_file() {
            // no prompt and none by convention: the session's brief is the run's own (its instructions, its state)
            step.prompt_file = None;
        }
        // the workflow's `defaults:` confine every task that names no tier of its own
        step.isolation = task.and_then(|t| t.isolation).or(self.shared.spec.atom_defaults.isolation).unwrap_or(step.isolation);
        let Some(t) = task else { return Ok(step) };
        let in_folder = |p: String| self.home.join(p).display().to_string();
        let (role_text, role_file) = crate::core::prompts::split(&t.role_prompt);
        (step.role_prompt, step.role_prompt_file) = (role_text, role_file.map(in_folder));
        step.state = t.state.clone().or(step.state);
        step.image = t.image.clone().or(step.image);
        step.worker_args = t.worker_args.clone();
        Ok(step.readonly(&t.readonly).writable(&t.writable))
    }

    /// A task whose work only stages (`stage_only`): its session runs, and nothing is evaluated or kept after it; what
    /// comes after it decides.
    fn staged(&self, ctx: &Ctx, step: &Atom) -> Result<(), Fatal> {
        if !self.runs(&ctx.label)? {
            return Ok(());
        }
        let ran = crate::driver::Relentless::run(self, step)?;
        self.record(&ctx.label, "staged", true, &format!("session {} staged its work; nothing is evaluated or kept after it", ran.session));
        // no attempt follows it to hold the run's `abort_if`: it is held here
        self.check_abort()?;
        self.flush()
    }

    /// The critic's rubric file: the atom's `review`, or `<dirs.reviews>/<id>-review.md`; none without one.
    pub fn rubric(&self, ctx: &Ctx) -> Option<PathBuf> {
        match &ctx.step.review {
            Some(Review::File(f)) => Some(self.home.join(f)),
            Some(Review::On(true)) => Some(self.home.join(format!("{}/{}-review.md", self.shared.spec.dirs.reviews, ctx.id()))),
            _ => None,
        }
    }

    /// The globs a `deny` list stands for: a name of the workflow's `deny:` lists is its entries, anything else a glob.
    pub fn deny_globs(&self, ctx: &Ctx, entries: &[String]) -> Result<Vec<String>, Fatal> {
        let mut out = vec![];
        for e in entries {
            match self.shared.spec.deny.get(e) {
                Some(list) => {
                    for g in list {
                        out.push(self.render(ctx, g)?);
                    }
                }
                None => out.push(self.render(ctx, e)?),
            }
        }
        Ok(out)
    }

    /// A check as an evaluator, through the atom's names; none for one that only the last item of an `each` has.
    fn check_evaluator(&self, ctx: &Ctx, check: &Check) -> Result<Option<Evaluator>, Fatal> {
        if check.last_only() && !ctx.item.as_ref().is_some_and(|i| i.last) {
            return Ok(None);
        }
        self.check_to_evaluator(ctx, check).map(Some)
    }

    /// A check as an evaluator: a declared evaluator of the workflow file, or a command through the atom's names.
    pub fn check_to_evaluator(&self, ctx: &Ctx, check: &Check) -> Result<Evaluator, Fatal> {
        self.unmarked_evaluator(ctx, check).map(|v| check.marked(v))
    }

    /// [`Self::check_to_evaluator`] before the check's own marks (observe, inline).
    fn unmarked_evaluator(&self, ctx: &Ctx, check: &Check) -> Result<Evaluator, Fatal> {
        // a bare name is an evaluator the run knows (declared, or its file), as in a condition
        if let (Check::Command(name), None) = (check, check.name()) {
            if is_name(name) {
                if let Ok(e) = self.named_evaluator(name) {
                    return Ok(e);
                }
            }
        }
        match (check.evaluator(), check.command()) {
            (Some(name), _) => super::declared::evaluator(&self.shared, name)
                .map_err(|e| anyhow!("{}: {e}", ctx.label).into()),
            (_, Some(command)) => self.evaluator(ctx, check.name(), command),
            _ => Err(anyhow!("{}: a check runs a command or names an evaluator", ctx.label).into()),
        }
    }

    /// A section of a brief as text: its own, a file's (rendered) or a command's output.
    pub fn section_text(&self, ctx: &Ctx, s: &Section) -> Result<String, Fatal> {
        if let Some(t) = &s.text {
            return self.render(ctx, t);
        }
        if let Some(f) = &s.file {
            let text = std::fs::read_to_string(self.home.join(f)).map_err(|e| anyhow!("{f}: {e}"))?;
            return self.render(ctx, &text);
        }
        match &s.run {
            Some(c) => self.run_command(ctx, c),
            None => Ok(String::new()),
        }
    }

    /// The atom as rlt runs it: its brief's standing sections, its script first, and what it reads.
    fn build_assignment(&self, ctx: &Ctx, step: &Atom, s: &AtomSettings) -> Result<Assignment, Fatal> {
        let brief = &self.shared.spec.run.brief;
        let mut task = Assignment::new(step.clone()).named(&ctx.label);
        if let Some(spec) = &brief.inputs {
            task = task.section(inputs::section(&self.project, spec, &s.inputs.clone().unwrap_or_default()));
        }
        for section in &brief.sections {
            task = task.section(self.section_text(ctx, section)?);
        }
        if brief.shared_machine {
            task = task.section(standing::SHARED_MACHINE.to_string());
        }
        if let Some(notes) = &self.shared.spec.run.notes {
            task = task.section(self.render(ctx, &standing::notes_section(notes))?);
        }
        if let Some(note) = s.note.as_deref().filter(|n| !n.trim().is_empty()) {
            task = task.section(note_section(note));
            if self.reaches(ctx) {
                self.record(&ctx.label, "note", true, &format!("the project's settings, step {}: {note}", ctx.id()));
            }
        }
        if let Some(command) = &s.first {
            let evaluator = self.evaluator(ctx, Some(&format!("{}-first", ctx.key)), command)?;
            task = task.first(self.cached(&evaluator)?);
        }
        if let Some(inputs) = &s.inputs {
            task = task.inputs(inputs.clone());
        }
        if let Some(outputs) = &s.outputs {
            task = task.outputs(outputs.clone());
        }
        Ok(task)
    }

    /// What atom `ctx`'s critic reviews: its scope, and when the atom runs again over an accepted result (a note, a
    /// decision, a refresh), only what this run changes in it.
    fn critic_brief(&self, ctx: &Ctx, s: &AtomSettings) -> Result<String, Fatal> {
        let outputs = s.outputs.clone().unwrap_or_default();
        let scope = self.scope_text(ctx, &outputs)?;
        let last = self.log().last_commit(&ctx.label, &["done", "unchanged", "refreshed"]);
        Ok(match rerun::reason(&self.run, &ctx.key, last) {
            Some(why) => format!("{scope}\n\n{}", rerun::context(&why, &ctx.key, &outputs, &s.inputs.clone().unwrap_or_default())),
            None => scope,
        })
    }

    /// What a critic reviews and what it never raises (`run.critic_scope`, with `{{ outputs }}` filled in).
    fn scope_text(&self, ctx: &Ctx, outputs: &[String]) -> Result<String, Fatal> {
        let text = standing::text(self.shared.spec.run.critic_scope.as_ref(), standing::CRITIC_SCOPE, &self.home)
            .map_err(|e| anyhow!("run.critic_scope: {e}"))?;
        let what = if outputs.is_empty() { "the files this atom wrote".to_string() }
                   else { outputs.iter().map(|o| format!("`{o}`")).collect::<Vec<_>>().join(", ") };
        self.render(ctx, &text.replace("{{ outputs }}", &what))
    }

    /// The code-quality floor of what atom `ctx` changes (`quality: true`, with the floor set in the settings): the
    /// score of the files changed since the atom's base, with the build's reports, through rlt's score evaluator, and the
    /// worker's guideline to it; none when no floor is set.
    fn quality(&self, ctx: &Ctx) -> Result<Option<(Evaluator, String)>, Fatal> {
        let q = self.settings.quality();
        let spec = &self.shared.spec.settings.quality;
        let (true, Some(definition), Some(version), Some(min)) = (ctx.step.quality, q.definition, q.version, q.min) else {
            return Ok(None);
        };
        let since = bases::base(&ctx.key);
        let reports = spec.reports.as_ref().map(|r| self.home.join(r).display().to_string()).unwrap_or_default();
        let guide = match &spec.guide {
            Some(f) => std::fs::read_to_string(self.home.join(f)).map_err(|e| anyhow!("{f}: {e}"))?
                .replace("{min}", &min.to_string()).replace("{definition}", &definition).replace("{version}", &version)
                .replace("{since}", &since).replace("{reports}", &reports),
            None => String::new(),
        };
        let guide = super::guide::fill(&guide, &definition, &version);
        let scope = self.render(ctx, spec.scope.as_deref().unwrap_or("."))?;
        let mut score = ScoreEvaluator::new(&definition, &version).min(min).scope(Scope::ChangedIn { path: scope, since });
        if !reports.is_empty() {
            score = score.reports(reports);
        }
        Ok(Some((Evaluator::score(format!("quality-{}", ctx.key), score), guide)))
    }
}

/// Whether a check is a bare name (`tests`), not a command (`evaluators/unit.sh {{ item }}`).
fn is_name(check: &str) -> bool {
    !check.is_empty() && check.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The section of an atom's brief with the project's note for it: it holds for every run of the atom, and is no goal:
/// it bounds how the atom works, not what the app must do.
fn note_section(note: &str) -> String {
    format!("## The project's note for this step\n\nThe project sets this for every run of this step. It bounds how \
             you do the step; it is no goal of the app, so don't write it into a result as one.\n\n{note}")
}

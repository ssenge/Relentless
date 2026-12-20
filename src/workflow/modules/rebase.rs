//! An exported term's paths rebased to its module's folder, so it runs from any caller: prompt, rubric and section files
//! made absolute, every command's script made absolute (as the runner makes a command's script absolute against
//! the workflow file's folder), and an evaluator named bare (`greeted`) that the module holds (`evaluators/greeted.sh`)
//! named by its absolute path. Project paths (`reads`, `writes`, a gate's `doc`, an `each`'s list) stay the project's.
//! An import's slots written in the module are the module's too; its resolved term is its own module's, never touched.

use std::path::Path;

use crate::workflow::runner::exec::absolutize_in;
use crate::workflow::runner::format::{Check, Review, Section};
use crate::workflow::term::{Condition, Workflow};

/// `w` with every path of the module in `dir` made absolute.
pub(super) fn rebase(w: &mut Workflow, dir: &Path) {
    let r = Rebase(dir);
    match w {
        Workflow::Agent(a) => {
            for f in [&mut a.prompt, &mut a.role_prompt] {
                if f.as_deref().is_some_and(crate::core::prompts::is_file) {
                    r.file_opt(f);
                }
            }
            if let Some(Review::File(f)) = &mut a.review {
                *f = r.file(f);
            }
            r.sections(&mut a.sections);
            r.checks(&mut a.postcondition);
            r.command_opt(&mut a.first);
            r.command_opt(&mut a.on_fail);
            r.commands(&mut a.before, &mut a.after);
        }
        Workflow::Script(s) => {
            r.command_opt(&mut s.run);
            r.checks(&mut s.postcondition);
            r.commands(&mut s.before, &mut s.after);
        }
        Workflow::Gate(g) => {
            r.command_opt(&mut g.prepare);
            r.checks(&mut g.postcondition);
            r.commands(&mut g.before, &mut g.after);
        }
        Workflow::Condition(c) => {
            r.checks(&mut c.postcondition);
            r.commands(&mut c.before, &mut c.after);
        }
        Workflow::Exam(e) => {
            for worker in [&mut e.examinee, &mut e.repairer].into_iter().flatten() {
                worker.prompt = r.file(&worker.prompt);
                r.sections(&mut worker.sections);
            }
            r.file_opt(&mut e.grader);
            r.checks(&mut e.postcondition);
            r.commands(&mut e.before, &mut e.after);
        }
        Workflow::Seq { head, .. } => r.commands(&mut head.before, &mut head.after),
        // on the runner a `when` is a command; a condition's words are left as they are
        Workflow::When { condition, .. } => {
            let one = |c: &mut Condition| c.0 = absolutize_in(dir, &c.0);
            match condition {
                crate::workflow::term::Conditions::One(c) => one(c),
                crate::workflow::term::Conditions::All(cs) => cs.iter_mut().for_each(one),
            }
        }
        Workflow::Import(i) => r.checks(&mut i.slots.postcondition),
        _ => {}
    }
    for (_, child) in w.children_mut() {
        rebase(child, dir);
    }
}

/// The module's folder.
struct Rebase<'a>(&'a Path);

impl Rebase<'_> {
    /// A file of the module: absolute.
    fn file(&self, f: &str) -> String {
        self.0.join(f).display().to_string()
    }

    fn file_opt(&self, f: &mut Option<String>) {
        if let Some(x) = f {
            *x = self.file(x);
        }
    }

    /// A command: its script absolute.
    fn command_opt(&self, c: &mut Option<String>) {
        if let Some(x) = c {
            *x = absolutize_in(self.0, x);
        }
    }

    fn commands(&self, before: &mut [String], after: &mut [String]) {
        for c in before.iter_mut().chain(after.iter_mut()) {
            *c = absolutize_in(self.0, c);
        }
    }

    fn sections(&self, sections: &mut [Section]) {
        for s in sections {
            self.file_opt(&mut s.file);
            self.command_opt(&mut s.run);
        }
    }

    /// A postcondition: a bare name of an evaluator the module holds is its file; any other command its script absolute.
    fn checks(&self, checks: &mut [Check]) {
        for c in checks {
            match c {
                Check::Command(x) => *x = self.check(x),
                Check::Full(f) => f.run = absolutize_in(self.0, &f.run),
                Check::Declared(_) => {}
            }
        }
    }

    /// `x` as a check of the module: `evaluators/<x>.sh` (or `.md`) of the module when `x` is a bare name it holds.
    fn check(&self, x: &str) -> String {
        if !x.contains(['/', ' ']) {
            let held = ["sh", "md"].map(|e| self.0.join("evaluators").join(format!("{x}.{e}"))).into_iter().find(|p| p.is_file());
            if let Some(p) = held {
                return p.display().to_string();
            }
        }
        absolutize_in(self.0, x)
    }
}

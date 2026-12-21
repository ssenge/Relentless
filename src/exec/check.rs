//! `rlt check <workflow file>` (A-37 §3): everything about a workflow file that can be told without running it,
//! listed at once, each with where it is: unknown ids, keys an atom's kind doesn't take, files that aren't there,
//! `{{ names }}` nobody fills in, atoms the file refers to that it doesn't have. `rlt run` refuses to run on
//! any finding.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::format::{Check, Kind, Phase, Program, Review, Section, Node};
use super::number::{number, Numbered};
use super::template;

/// Every problem of the workflow file at `file` that refuses a run ([`check`]); what the term's own check finds (what
/// it reads, its lanes' writes, its conditions' names: [`crate::check::term`]) is printed as a warning, `rlt check`'s
/// to refuse.
pub fn all(file: &Path, project: &Path) -> Vec<String> {
    let problems = check(file);
    if problems.is_empty() {
        for f in crate::check::term::file(file, project) {
            eprintln!("⚠ {}", f.problem);
        }
    }
    problems
}

/// Every problem of the workflow file at `file`, none when it is sound.
pub fn check(file: &Path) -> Vec<String> {
    let home = crate::paths::inputs_base(file);
    if !file.exists() {
        return vec![format!("no workflow file {} — `rlt init` scaffolds `rlt/loop.yaml`, `/rlt:new` writes one from your plans", file.display())];
    }
    if let Err(e) = std::fs::read_to_string(file) {
        return vec![format!("{}: {e}", file.display())];
    }
    let process = match Program::load(file) {
        Ok(p) => p,
        Err(e) => return vec![format!("{}: {e}", file.display())],
    };
    let list = number(&process);
    for (name, spec) in &process.agents {
        if let Err(e) = crate::backend::register_command(name, spec.clone()) {
            return vec![format!("{}: {e}", file.display())];
        }
    }
    let vars = match template::variables(&process, &list, &home, "<project>") {
        Ok(v) => v,
        Err(e) => return vec![e],
    };
    let mut ctx = Ctx { process: &process, home, vars, ids: BTreeSet::new(), steps: BTreeSet::new(), out: vec![] };
    ctx.run(&list);
    if let Ok(f) = crate::workflow::term::load(file) {
        ctx.out.extend(unknown_atoms(&f));
    }
    ctx.out
}

/// Each atom's name the term uses that `atoms:` doesn't define, at its path.
fn unknown_atoms(f: &crate::workflow::term::WorkflowFile) -> Vec<String> {
    fn walk(w: &mut crate::workflow::term::Workflow, at: &str, known: &[&String], out: &mut Vec<String>) {
        if let crate::workflow::term::Workflow::Ref(name) = w {
            if !known.contains(&&*name) {
                let defined: Vec<&str> = known.iter().map(|s| s.as_str()).collect();
                out.push(format!("{at}: the workflow names unknown atom `{name}` — defined atoms: {}", defined.join(", ")));
            }
            return;
        }
        for (key, child) in w.children_mut() {
            walk(child, &crate::workflow::term::node::path(at, &key), known, out);
        }
    }
    let known: Vec<&String> = f.atoms.keys().collect();
    let mut out = vec![];
    if let Some(w) = &f.workflow {
        walk(&mut w.clone(), "workflow", &known, &mut out);
    }
    out
}

struct Ctx<'a> {
    process: &'a Program,
    home: PathBuf,
    vars: BTreeMap<String, String>,
    /// every phase and atom id
    ids: BTreeSet<String>,
    /// the ids of atoms that run (not `each`)
    steps: BTreeSet<String>,
    out: Vec<String>,
}

impl Ctx<'_> {
    fn run(&mut self, list: &[Numbered]) {
        if self.process.phases.is_empty() {
            self.out.push("workflow: no phases".into());
        }
        for phase in &self.process.phases {
            self.id(&phase.id, "phase");
            collect(&phase.nodes, &mut |s| {
                if !s.kind.is_container() {
                    self.steps.insert(s.id.clone());
                }
            });
        }
        let phases: Vec<&Phase> = self.process.phases.iter().collect();
        for phase in phases {
            self.phase(phase);
        }
        self.top_level(list);
        if let Some(ui) = &self.process.ui {
            self.out.extend(ui_problems(ui, &self.home));
        }
    }

    fn id(&mut self, id: &str, what: &str) {
        let ok = id.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !ok {
            self.out.push(format!("{what} id `{id}`: an id is lower-case letters, digits and `-`, starting with a letter"));
        }
        if !self.ids.insert(id.to_string()) {
            self.out.push(format!("{what} id `{id}`: used twice (ids are unique over phases and atoms)"));
        }
    }

    fn phase(&mut self, phase: &Phase) {
        if phase.nodes.is_empty() {
            self.out.push(format!("phase `{}`: no atoms", phase.id));
        }
        for c in phase.before.iter().chain(&phase.after) {
            self.command(&format!("phase `{}`", phase.id), c, false);
        }
        for step in &phase.nodes {
            self.node(step, false);
        }
    }

    fn node(&mut self, s: &Node, in_each: bool) {
        let at = format!("atom `{}`", s.id);
        self.id(&s.id, "atom");
        if s.name.trim().is_empty() {
            self.out.push(format!("{at}: no name"));
        }
        self.keys(s, &at);
        for c in s.before.iter().chain(&s.after) {
            self.command(&at, c, in_each);
        }
        for w in s.when.iter().flat_map(|w| w.all()) {
            self.command(&at, w, in_each);
        }
        for d in &s.deny {
            self.deny(&at, d);
        }
        if let Some(t) = &s.constraints {
            self.text(&at, t, in_each);
        }
        if let Some(settings) = &s.settings {
            self.settings(&at, settings, in_each);
        }
        match s.kind {
            Kind::Script => self.opt_command(&at, s.run.as_deref(), in_each),
            Kind::Agent => self.agent(s, &at, in_each),
            Kind::Gate => self.gate(s, &at, in_each),
            Kind::Each => self.each(s, &at),
            Kind::Par => self.block(s, &at, in_each),
            Kind::Exam => self.exam(s, &at, in_each),
            Kind::Condition | Kind::Skip => {}
        }
    }

    /// The keys an atom's kind takes: the others are a mistake, not an ignored setting.
    fn keys(&mut self, s: &Node, at: &str) {
        let set = |names: &[(&str, bool)]| -> Vec<String> {
            names.iter().filter(|(_, on)| *on).map(|(n, _)| (*n).to_string()).collect()
        };
        let mine = set(&[("run", s.run.is_some()), ("prompt", s.prompt.is_some()), ("postcondition", !s.checks.is_empty()),
                         ("review", s.review.is_some()), ("max", s.repairs.is_some()), ("sections", !s.sections.is_empty()),
                         ("quality", s.quality), ("on_fail", s.on_fail.is_some()), ("prepare", s.prepare.is_some()),
                         ("doc", s.doc.is_some()), ("question", s.question.is_some()), ("owner", s.owner.is_some()),
                         ("go_live", s.go_live), ("each", s.items.is_some()), ("lanes", s.parallel.is_some()),
                         ("do", !s.nodes.is_empty()),
                         ("examinee", s.examinee.is_some()), ("answers", s.answers.is_some()), ("grader", s.grader.is_some()),
                         ("repairer", s.repairer.is_some()), ("rounds", s.rounds.is_some()), ("fresh", !s.fresh.is_empty()),
                         ("findings_ids", s.findings_ids.is_some()), ("dispute", s.dispute.is_some())]);
        let takes: &[&str] = match s.kind {
            Kind::Script => &["run"],
            Kind::Agent => &["prompt", "postcondition", "review", "max", "sections", "quality", "on_fail"],
            Kind::Gate => &["prepare", "doc", "question", "owner", "go_live"],
            Kind::Each => &["each", "lanes", "do"],
            Kind::Par => &["lanes", "do"],
            Kind::Exam => &["postcondition", "examinee", "answers", "grader", "repairer", "rounds", "fresh", "findings_ids", "dispute", "max"],
            Kind::Condition => &["postcondition"],
            Kind::Skip => &[],
        };
        for key in mine.iter().filter(|k| !takes.contains(&k.as_str())) {
            self.out.push(format!("{at}: `{key}` doesn't go with `{}`", s.kind.key()));
        }
        let needs: &[&str] = match s.kind {
            Kind::Script => &["run"],
            Kind::Gate => &["question"],
            Kind::Each => &["each", "do"],
            Kind::Par => &["do"],
            Kind::Exam => &["examinee", "answers", "grader", "repairer"],
            _ => &[],
        };
        for key in needs.iter().filter(|k| !mine.iter().any(|m| m == *k)) {
            self.out.push(format!("{at}: `{}` needs `{key}`", s.kind.key()));
        }
    }

    fn agent(&mut self, s: &Node, at: &str, in_each: bool) {
        // a prompt's text is no file; an atom without one may have none by convention (its brief is the run's own)
        match crate::core::prompts::split(&s.prompt) {
            (None, Some(file)) => self.file(at, "prompt", &file, &[]),
            (None, None) => {
                let conventional = format!("{}/{}.md", self.process.dirs.prompts, s.id);
                if self.home.join(&conventional).is_file() {
                    self.file(at, "prompt", &conventional, &[]);
                }
            }
            _ => {}
        }
        match &s.review {
            Some(Review::File(f)) => self.file(at, "review", f, &[]),
            Some(Review::On(true)) => self.file(at, "review", &format!("{}/{}-review.md", self.process.dirs.reviews, s.id), &[]),
            _ => {}
        }
        self.checks(at, &s.checks, in_each);
        for section in &s.sections {
            self.section(at, section, in_each);
        }
        self.opt_command(at, s.on_fail.as_deref(), in_each);
    }

    fn gate(&mut self, s: &Node, at: &str, in_each: bool) {
        self.opt_command(at, s.prepare.as_deref(), in_each);
        if let Some(q) = &s.question {
            self.text(at, q, in_each);
        }
        if let Some(owner) = &s.owner {
            self.atom_ref(at, "owner", owner);
        }
    }

    fn each(&mut self, s: &Node, at: &str) {
        if let Some(items) = &s.items {
            self.text(at, &items.file, false);
        }
        if s.parallel.is_some() {
            self.parallel(s.parallel.as_ref(), s, at);
        }
        for child in &s.nodes {
            if child.kind == Kind::Each {
                self.out.push(format!("atom `{}`: an `each` inside an `each`", child.id));
            }
            self.node(child, true);
        }
    }

    /// A `kind: parallel` atom: its children run at once as lanes.
    fn block(&mut self, s: &Node, at: &str, in_each: bool) {
        self.parallel(s.parallel.as_ref(), s, at);
        for child in &s.nodes {
            self.node(child, in_each);
        }
    }

    /// What a parallel `each` or `parallel` atom can't do: no lane without room, no human's yes inside a lane (a gate
    /// ends the run until answered, and a lane has nobody to answer it), and nothing parallel inside a lane, which runs its
    /// atoms in sequence (nesting is for a Rust driver's forks).
    fn parallel(&mut self, par: Option<&super::format::Parallel>, s: &Node, at: &str) {
        if let Some(par) = par {
            if par.max == 0 {
                self.out.push(format!("{at}: `lanes.max` must be at least 1"));
            }
            self.target(&par.target, at);
        }
        let mut inside = vec![];
        fn walk<'a>(steps: &'a [Node], out: &mut Vec<&'a Node>) {
            for st in steps {
                out.push(st);
                walk(&st.nodes, out);
            }
        }
        walk(&s.nodes, &mut inside);
        let what = if s.kind == Kind::Each { "`each`" } else { "`par`" };
        for st in inside.iter().filter(|st| st.kind == Kind::Gate) {
            self.out.push(format!("atom `{}`: a gate inside a parallel {what} (`{}`): a lane has no one to answer it", st.id, s.id));
        }
        for st in inside.iter().filter(|st| st.kind == Kind::Par || st.parallel.is_some()) {
            self.out.push(format!("atom `{}`: parallel inside the parallel {what} `{}`: a lane runs its atoms in sequence", st.id, s.id));
        }
    }

    /// What each kind of target needs of its settings, and what only another kind takes.
    fn target(&mut self, t: &super::format::Target, at: &str) {
        use super::format::TargetKind::{Command, Container, Local, Ssh};
        let has = |v: &Option<String>| v.as_deref().is_some_and(|s| !s.trim().is_empty());
        let given = [("image", has(&t.image)), ("network", has(&t.network)), ("host", has(&t.host)), ("user", has(&t.user)),
                     ("dir", has(&t.dir)), ("rlt", has(&t.rlt)), ("ssh_options", !t.ssh_options.is_empty()), ("launch", has(&t.launch)),
                     ("poll", has(&t.poll)), ("kill", has(&t.kill)), ("fetch", has(&t.fetch))];
        let (needs, takes): (&[&str], &[&str]) = match t.kind {
            Local => (&[], &[]),
            Container => (&[], &["image", "network"]),
            Ssh => (&["host", "dir"], &["host", "user", "dir", "rlt", "ssh_options"]),
            Command => (&["launch", "poll", "fetch"], &["launch", "poll", "kill", "fetch"]),
        };
        let kind = format!("{:?}", t.kind).to_lowercase();
        for key in needs.iter().filter(|k| !given.iter().any(|(g, on)| g == *k && *on)) {
            self.out.push(format!("{at}: a `{kind}` target needs `{key}`"));
        }
        for (key, _) in given.iter().filter(|(k, on)| *on && !takes.contains(k)) {
            self.out.push(format!("{at}: `target.{key}` doesn't belong to a `{kind}` target"));
        }
    }

    fn exam(&mut self, s: &Node, at: &str, in_each: bool) {
        self.checks(at, &s.checks, in_each);
        if s.checks.iter().any(|c| c.yield_after().is_some()) {
            self.out.push(format!("{at}: `yield_after` is for an agent atom's checks: an exam atom has no open points of its own"));
        }
        self.opt_command(at, s.answers.as_deref(), in_each);
        if let Some(g) = &s.grader {
            self.file(at, "grader", g, &[]);
        }
        for (what, w) in [("examinee", &s.examinee), ("repairer", &s.repairer)] {
            let Some(w) = w else { continue };
            self.file(at, &format!("{what}.prompt"), &w.prompt, &[]);
            for section in &w.sections {
                self.section(at, section, in_each);
            }
            for d in &w.deny {
                self.deny(at, d);
            }
        }
        if let Some(d) = &s.dispute {
            self.atom_ref(at, "dispute.reenter", &d.reenter);
        }
        if let Some(f) = &s.findings_ids {
            self.text(at, &f.file, false);
        }
    }

    fn checks(&mut self, at: &str, checks: &[Check], in_each: bool) {
        let mut names = BTreeSet::new();
        for c in checks {
            match (c.evaluator(), c.command()) {
                (Some(j), _) if !self.process.evaluators.contains_key(j) => {
                    self.out.push(format!("{at}: a check names the evaluator `{j}`, which `evaluators:` doesn't declare"))
                }
                (_, Some(command)) => self.command(at, command, in_each),
                _ => {}
            }
            let (observe, inline) = c.marks();
            if observe && inline.is_some() {
                self.out.push(format!("{at}: a check is observe-only or an inline evaluator, not both: an observe-only check never blocks"));
            }
            match c.yield_after() {
                Some(0) => self.out.push(format!("{at}: `yield_after: 0` would never decide: give it at least 1")),
                Some(_) if observe => self.out.push(format!("{at}: a check is observe-only or yields, not both: an observe-only check never decides")),
                _ => {}
            }
            let declared = c.evaluator().and_then(|j| self.process.evaluators.get(j));
            if inline.is_some() && declared.is_some_and(|o| o.template.is_some()) {
                self.out.push(format!("{at}: a `template:` evaluator cannot be an inline evaluator: it is a closure of rlt's own process"));
            }
            if c.last_only() && !in_each {
                self.out.push(format!("{at}: `when: last` only means something inside an `each`"));
            }
            if let Some(n) = c.name().filter(|n| !names.insert(n.to_string())) {
                self.out.push(format!("{at}: two checks are named `{n}`"));
            }
        }
    }

    fn section(&mut self, at: &str, s: &Section, in_each: bool) {
        let set = [s.text.is_some(), s.file.is_some(), s.run.is_some()].iter().filter(|b| **b).count();
        if set != 1 {
            self.out.push(format!("{at}: a section has exactly one of `text`, `file`, `run`"));
        }
        if let Some(t) = &s.text {
            self.text(at, t, in_each);
        }
        if let Some(f) = &s.file {
            self.file(at, "section file", f, &["this", "item", "before", "base"]);
        }
        self.opt_command(at, s.run.as_deref(), in_each);
    }

    fn settings(&mut self, at: &str, s: &super::settings::AtomSettings, in_each: bool) {
        for t in s.inputs.iter().chain(&s.outputs).flatten() {
            self.text(at, t, in_each);
        }
        if let Some(f) = &s.first {
            self.command(at, f, false);
        }
        let tool_try = s.choice.iter().flatten().any(|t| matches!(t, super::choice::TrySpec::Tool { .. }));
        if tool_try && self.process.choice.is_none() {
            self.out.push(format!("{at}: a tool try needs the workflow's `tools`"));
        }
    }

    fn top_level(&mut self, _list: &[Numbered]) {
        let p = self.process;
        for id in p.settings.skip.iter().flatten() {
            if !self.ids.contains(id) {
                self.out.push(format!("settings.skip: `{id}` names no phase or step"));
            }
        }
        for (name, list) in &p.deny {
            for d in list {
                self.text(&format!("deny `{name}`"), d, false);
            }
        }
        let found = super::declared::problems(p, &self.home);
        self.out.extend(found);
        for (name, o) in &p.evaluators {
            if let Some(template) = &o.template {
                self.file(&format!("evaluators.{name}"), "template.from", &template.from, &[]);
            }
        }
        if let Some(file) = p.run.hooks.as_ref().and_then(|h| h.process.as_ref()) {
            for name in super::hooks::evaluator_names(&self.home.join(file)) {
                if !p.evaluators.contains_key(&name) {
                    self.out.push(format!("run.hooks.process: `{file}` names the evaluator `{name}`, which `evaluators:` doesn't declare"));
                }
            }
        }
        let mut files: Vec<(&str, Option<&str>, &[&str])> = vec![("run.system_prompt", p.run.system_prompt.as_ref().map(|t| t.file()), &[]),
            ("run.critic_scope", p.run.critic_scope.as_ref().map(|t| t.file()), &["this", "outputs"]),
            ("settings.quality.guide", p.settings.quality.guide.as_deref(), &[])];
        if let Some(h) = &p.run.hooks {
            files.push(("run.hooks.process", h.process.as_deref(), &[]));
        }
        for (what, f, extra) in files {
            if let Some(f) = f {
                self.file("process", what, f, extra);
            }
        }
        for c in p.run.start.iter().chain(p.run.auto_note.iter()).chain(p.settings.quality.reports.iter()) {
            self.command("process", c, false);
        }
        for s in &p.run.brief.sections {
            self.section("run.brief", s, true);
        }
        self.repair();
    }

    fn repair(&mut self) {
        let Some(tf) = &self.process.repair else { return };
        if let Some(prompt) = &tf.prompt {
            self.file("repair", "prompt", prompt.file(), &[]);
        }
        for d in &tf.deny {
            self.deny("repair", d);
        }
        for s in &tf.sections {
            self.section("repair", s, false);
        }
        for c in &tf.checks {
            self.command("repair.checks", c, false);
        }
        for t in &tf.trust {
            if !self.ids.contains(&t.failed_in) {
                self.out.push(format!("repair.trust: `failed_in: {}` names no phase or step", t.failed_in));
            }
            self.atom_ref("repair.trust", "reenter", &t.reenter);
            for e in &t.except {
                self.atom_ref("repair.trust", "except", e);
            }
        }
    }

    fn atom_ref(&mut self, at: &str, key: &str, id: &str) {
        if !self.steps.contains(id) {
            self.out.push(format!("{at}: `{key}: {id}` names no step"));
        }
    }

    fn deny(&mut self, at: &str, entry: &str) {
        let glob = entry.contains(['/', '*', '.', '?']);
        if !glob && !self.process.deny.contains_key(entry) {
            self.out.push(format!("{at}: deny `{entry}` is no list of `deny:` and no path"));
        } else if glob {
            self.text(at, entry, false);
        }
    }

    /// A string of the file: every name in it must be known (`item` names only inside an `each`, as `{{ item }}`).
    fn text(&mut self, at: &str, text: &str, in_each: bool) {
        let mut vars = self.vars.clone();
        vars.extend(["this", "this.id", "this.key", "this.name", "this.number"].map(|n| (n.to_string(), String::new())));
        if in_each {
            for n in ["item", "item.yaml", "before", "base"] {
                vars.insert(n.into(), String::new());
            }
            vars.extend(item_fields(text));
        }
        if let Err(e) = template::render(text, &vars) {
            self.out.push(format!("{at}: {e} in `{}`", short(text)));
        }
    }

    fn opt_command(&mut self, at: &str, c: Option<&str>, in_each: bool) {
        if let Some(c) = c {
            self.command(at, c, in_each);
        }
    }

    /// A command: its names are known and, where it starts with a path, that file is there.
    fn command(&mut self, at: &str, c: &str, in_each: bool) {
        self.text(at, c, in_each);
        let mut vars = self.vars.clone();
        vars.extend(["this", "this.id", "this.key", "this.name", "this.number"].map(|n| (n.to_string(), String::new())));
        if in_each {
            vars.extend(["item", "item.yaml", "before", "base"].map(|n| (n.to_string(), String::new())));
            vars.extend(item_fields(c));
        }
        let Ok(rendered) = template::render(c, &vars) else { return };
        if let Some(first) = rendered.split_whitespace().next().filter(|t| t.contains('/')) {
            self.exists(at, "command", first);
        }
    }

    /// A file of the process home (or absolute): it exists, and its own `{{ names }}` are known.
    fn file(&mut self, at: &str, what: &str, path: &str, extra: &[&str]) {
        let Ok(rendered) = template::render(path, &self.vars) else {
            self.text(at, path, false);
            return;
        };
        let full = self.exists(at, what, &rendered);
        let mut vars = self.vars.clone();
        vars.extend(extra.iter().map(|n| (n.to_string(), String::new())));
        if let Some(text) = full.and_then(|f| std::fs::read_to_string(f).ok()) {
            for name in template::unknown_in_file(&text, &vars) {
                self.out.push(format!("{at}: {what} `{rendered}` uses `{{{{ {name} }}}}`, which the process doesn't know"));
            }
        }
    }

    fn exists(&mut self, at: &str, what: &str, path: &str) -> Option<PathBuf> {
        let full = if Path::new(path).is_absolute() { PathBuf::from(path) } else { self.home.join(path) };
        if full.is_file() {
            Some(full)
        } else {
            self.out.push(format!("{at}: {what} `{path}` is not a file (looked in {})", full.display()));
            None
        }
    }
}

/// The `{{ item.<field> }}`, `{{ before.<id> }}` and `{{ base.<id> }}` names in `text`, each as an empty value.
fn item_fields(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else { break };
        let name = after[..end].trim();
        if ["item.", "before.", "base."].iter().any(|p| name.starts_with(p)) {
            out.insert(name.to_string(), String::new());
        }
        rest = &after[end + 2..];
    }
    out
}

fn short(text: &str) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 80 { format!("{}…", one.chars().take(80).collect::<String>()) } else { one }
}

/// Calls `f` on every atom, children of an `each` included.
fn collect(steps: &[Node], f: &mut dyn FnMut(&Node)) {
    for s in steps {
        f(s);
        collect(&s.nodes, f);
    }
}

/// What's wrong with the `ui:` section: a form field whose name isn't letters, digits and `_` (it becomes an environment
/// variable), is `name` (the project's own) or used twice, an unknown kind, a `select` without options; a brand with a
/// colour that is none or a logo that is no image.
fn ui_problems(ui: &super::format::UiSpec, home: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for f in ui.new_project.iter().flat_map(|n| n.fields.iter()) {
        let at = format!("ui.new_project field `{}`", f.name);
        if f.name.is_empty() || !f.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || f.name == "name" {
            out.push(format!("{at}: a field name is letters, digits and `_`, and not `name` (the project's own)"));
        }
        if !seen.insert(f.name.clone()) {
            out.push(format!("{at}: used twice"));
        }
        match f.kind.as_deref() {
            None | Some("text" | "textarea") => {}
            Some("select") if !f.options.is_empty() => {}
            Some("select") => out.push(format!("{at}: a `select` needs `options`")),
            Some(other) => out.push(format!("{at}: kind `{other}` is none of text, textarea, select")),
        }
    }
    out.extend(ui.brand.iter().flat_map(|b| crate::ui::brand::problems(home, b)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(files: &[(&str, &str)], process: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        // the files in `process/`, the folder of the workflow file's name
        for (name, text) in files {
            let path = dir.path().join("process").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        std::fs::write(dir.path().join("process.yaml"), process).unwrap();
        dir
    }

    const GOOD: &str = "vars: { legacy: legacy }\n\
                        roles: { file: tools.yaml }\n\
                        deny: { inputs: [task.md] }\n\
                        repair: { prompt: prompts/tf.md, checks: [scripts/fix.sh], trust: [{ failed_in: verify, reenter: build }] }\n\
                        workflow: { seq: [{ id: verify, name: Verify, seq: [{ task: { id: build, name: Build, review: true, deny: [inputs, \"{{ legacy }}/**\"], postcondition: [scripts/check.sh] } }, { each: { file: plan.yaml }, id: units, name: Units, do: { script: { id: merge, name: Merge, run: \"scripts/merge.sh {{ item }} {{ item.scope }}\" } } }, { gate: { id: cp-build, name: OK, prepare: scripts/doc.sh, doc: a.md, question: \"{{ gate.cp-build }}: ok?\", owner: build } }] }] }\n";

    fn files() -> Vec<(&'static str, &'static str)> {
        vec![("prompts/build.md", "Do {{ legacy }} for {{ step.build }}. ${{ github.sha }}"), ("evaluators/build-review.md", "review"),
             ("prompts/tf.md", "tf"), ("scripts/check.sh", "x"), ("scripts/merge.sh", "x"), ("scripts/doc.sh", "x"), ("scripts/fix.sh", "x")]
    }

    /// A sound process has no problem.
    #[test]
    fn a_sound_process_has_no_problem() {
        let dir = home(&files(), GOOD);
        assert_eq!(check(&dir.path().join("process.yaml")), Vec::<String>::new());
    }

    /// Each kind of mistake is listed, with where it is.
    #[test]
    fn every_kind_of_mistake_is_listed() {
        let bad = GOOD.replace("review: true", "review: evaluators/nope.md").replace("scripts/check.sh", "scripts/gone.sh")
            .replace("reenter: build", "reenter: nobody").replace("owner: build", "owner: ghost")
            .replace("{{ item.scope }}", "{{ typo }}").replace("id: merge", "id: Merge")
            .replace("deny: [inputs,", "deny: [inputz,").replace("scripts/fix.sh", "scripts/nofix.sh");
        let dir = home(&files(), &bad);
        let problems = check(&dir.path().join("process.yaml")).join("\n");
        for expect in ["review `evaluators/nope.md` is not a file", "command `scripts/gone.sh` is not a file",
                       "`reenter: nobody` names no step", "`owner: ghost` names no step", "unknown variable `{{ typo }}`",
                       "atom id `Merge`", "deny `inputz` is no list", "repair.checks: command `scripts/nofix.sh` is not a file"] {
            assert!(problems.contains(expect), "missing {expect:?} in:\n{problems}");
        }
    }

    /// Declared evaluators (A-38): a check names one the file declares, a hooks entry too; one it doesn't declare, a
    /// badly shaped declaration and a hooks entry for an evaluator nobody declared are each listed at where they are.
    #[test]
    fn declared_evaluators_are_held_to_their_declarations() {
        let declared = GOOD.replace("vars:", "evaluators: { tests: { command: pytest -q }, parse: { metric: { id: syntax.parse_errors }, max: 0 } }\nvars:")
            .replace("postcondition: [scripts/check.sh]", "postcondition: [scripts/check.sh, { evaluator: tests }, { evaluator: parse, when: last }]")
            .replace("workflow:", "run: { hooks: { process: hooks.yaml } }\nworkflow:");
        let mut f = files();
        f.push(("hooks.yaml", "step: { after: [{ evaluator: parse }] }\n"));
        let dir = home(&f, &declared);
        let found = check(&dir.path().join("process.yaml")).join("\n");
        assert!(found.contains("`when: last` only means something inside an `each`"), "{found}");
        assert!(!found.contains("names the evaluator"), "declared evaluators are known: {found}");

        let bad = declared.replace("{ evaluator: tests }", "{ evaluator: nobody }").replace("when: last", "when: x")
            .replace("evaluators: {", "evaluators: { empty: {}, both: { command: x, metric: { id: a.b }, max: 1 }, form: { template: { doc: a.md, from: gone.md } },");
        f.last_mut().unwrap().1 = "step: { after: [{ evaluator: ghost }], before: [evaluators/x.py] }\n";
        let dir = home(&f, &bad);
        let found = check(&dir.path().join("process.yaml")).join("\n");
        for expect in ["a check names the evaluator `nobody`, which `evaluators:` doesn't declare",
                       "evaluators.empty: declares none of `metric`, `score`, `command` or `template`", "evaluators.both: ",
                       "evaluators.form",
                       "`hooks.yaml` names the evaluator `ghost`, which `evaluators:` doesn't declare"] {
            assert!(found.contains(expect), "missing {expect:?} in:\n{found}");
        }
    }

    /// Keys of another kind, missing keys, a name a prompt uses that nobody fills in, and ids used twice.
    #[test]
    fn keys_files_and_ids_are_held_to_their_kind() {
        let bad = GOOD.replace("name: Merge, run:", "name: Merge, postcondition: [scripts/check.sh], run:").replace("id: cp-build", "id: build")
            .replace(", question: \"{{ gate.cp-build }}: ok?\"", "");
        let mut f = files();
        f[0].1 = "uses {{ step.typo }} and {{ nope }}";
        let dir = home(&f, &bad);
        let problems = check(&dir.path().join("process.yaml")).join("\n");
        for expect in ["`postcondition` doesn't go with `script`", "`gate` needs `question`", "used twice",
                       "uses `{{ step.typo }}`", "uses `{{ nope }}`"] {
            assert!(problems.contains(expect), "missing {expect:?} in:\n{problems}");
        }
        let dir = home(&[], "workflow: { seq: [] }\n");
        assert_eq!(check(&dir.path().join("process.yaml")), ["workflow: no phases"]);
        // a gate's decision reaches its owner as the note leading its brief: the owner needn't read the decisions file
        let reads = GOOD.replace("name: Build, review: true,", "name: Build, reads: [task.md], review: true,");
        let dir = home(&files(), &reads);
        assert_eq!(check(&dir.path().join("process.yaml")), Vec::<String>::new());
        assert!(check(&dir.path().join("none.yaml"))[0].contains("none.yaml"));
    }

    #[test]
    fn a_ui_form_field_is_a_plain_name_of_a_known_kind() {
        let ui: super::super::format::UiSpec = serde_yaml::from_str(
            "new_project:\n  command: x.sh\n  fields:\n  - { name: task, label: T }\n  - { name: task, label: T }\n\
             \x20 - { name: name, label: N }\n  - { name: a-b, label: A }\n  - { name: s, label: S, kind: select }\n\
             \x20 - { name: k, label: K, kind: radio }\n").unwrap();
        let found = super::ui_problems(&ui, Path::new(".")).join("\n");
        for want in ["`task`: used twice", "`name`: a field name", "`a-b`: a field name", "`s`: a `select` needs", "kind `radio`"] {
            assert!(found.contains(want), "{want} not in:\n{found}");
        }
        assert!(super::ui_problems(&Default::default(), Path::new(".")).is_empty());
    }
}

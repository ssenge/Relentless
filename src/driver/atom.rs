//! [`Atom`] — what a driver hands to `rlt.run(&s)`, and the TEMPLATE mechanism that keeps a
//! family of atoms from repeating its own protections.
//!
//! # The merge rules, in one place
//!
//! | field | rule |
//! |---|---|
//! | `agent` `model` `effort` `isolation` `image` `prompt` `state` `memory` `resume` `news` | **OVERRIDE** — the derived atom wins |
//! | `prompt` / `prompt_file` | **OVERRIDE AS A PAIR** — setting one clears the other |
//! | `role_prompt` / `role_prompt_file` | **OVERRIDE AS A PAIR** — setting one clears the other; neither set = the run's defaults, as in YAML |
//! | `readonly` | **ACCUMULATES** — a derived atom cannot silently lose a deny its template set |
//! | `writable` | **SUBTRACTS** from what accumulated — re-grant exactly one deny, not the rest |
//! | `write_deny` | **ACCUMULATES**, and nothing subtracts from it — not even `writable` |
//!
//! That asymmetry is the whole reason templates are worth having. A YAML project repeats
//! `isolation: sandbox` + `readonly: [tests/, rlt/evaluators/]` on every atom that needs it, and the
//! fourth such atom, added six months later, quietly forgets the line. A template makes the
//! protection the default of the family and the re-grant the exception a reader can see.

use crate::core::model::Evaluator;
use crate::driver::{Agent, AgentSession, Effort};
use crate::isolation::{denied_paths, normalize_paths, Isolation};

/// One atom of a driver's flow: which agent, on what model, confined how, with what prompt.
///
/// Construct it named ([`Atom::new`]) or unnamed as a template ([`Atom::template`], then
/// [`Atom::create`]). Every setter CONSUMES `self`, so an atom is one `let` binding and one chain.
///
/// Fields are `pub` (this crate has no facade), but the setters are what enforce the merge rules
/// and the path normalisation — assigning `step.readonly` directly replaces the list instead of
/// accumulating, and stores whatever spelling you wrote.
#[derive(Debug, Clone, Default)]
pub struct Atom {
    /// `None` for a TEMPLATE. An unnamed atom exists only to be [`Atom::create`]d from; the name is
    /// what the banner, the dashboard's `cur_atom` and `AtomOutcome.step` all show.
    pub name: Option<String>,
    pub agent: Agent,
    /// `None` = the backend's own default model. A `String` and not an enum: new models arrive
    /// weekly and an enum would need an rlt release for each one.
    pub model: Option<String>,
    pub effort: Effort,
    /// ⚠ [`Isolation::None`] (the default) means `readonly`/`writable` bind to NOTHING — the deny
    /// list is delivered by the OS wrapper and the wrapper only runs under `sandbox`/`container`.
    /// rlt warns when it sees a list on an unconfined atom; it does not silently pretend.
    pub isolation: Isolation,
    /// the image this atom runs in under [`Isolation::Container`]. `None` = the run's
    /// ([`crate::driver::Relentless::image`], else the base image). Inert on every other tier.
    pub image: Option<String>,
    /// paths this atom may read but not write, normalised and accumulated. See [`Atom::readonly`].
    pub readonly: Vec<String>,
    /// paths subtracted from [`Self::readonly`]. See [`Atom::writable`].
    pub writable: Vec<String>,
    /// PROTECTED globs, accumulated and never subtracted. See [`Atom::write_deny`].
    pub write_deny: Vec<String>,
    /// the atom's ROLE — who the worker is — opening the composed brief. `None` (with
    /// [`Self::role_prompt_file`] also `None`) = the run's defaults. See [`Atom::role_prompt`].
    pub role_prompt: Option<String>,
    /// [`Self::role_prompt`] read from a FILE at every session start — relative to `rlt/`, or
    /// absolute. See [`Atom::role_prompt_file`].
    pub role_prompt_file: Option<String>,
    /// ADDITIVE to the composed brief, never replacing it.
    pub prompt: Option<String>,
    /// [`Self::prompt`] read from a FILE at every session start — relative to `rlt/`, or absolute.
    /// See [`Atom::prompt_file`].
    pub prompt_file: Option<String>,
    /// the file [`Self::prompt`] was read from before a section of the brief joined it (`workflow::brief`): hashed into
    /// the prompt ledger as [`Self::prompt_file`] would be.
    pub prompt_source: Option<String>,
    /// the forward-state file this atom's worker rewrites. `None` = `"state/STATE.md"` under the
    /// config base, as YAML's `defaults.state` resolves it.
    pub state: Option<String>,
    /// whether this atom's sessions keep rlt's working memory. `None` = the run's
    /// ([`crate::driver::Relentless::memory`], on by default). See [`Atom::memory`].
    pub memory: Option<bool>,
    /// the agent session this atom's session continues, and whether it branches off it (`true`)
    /// instead of appending to it. `None` = a fresh session. See [`Atom::resume`] and [`Atom::fork`].
    pub resume: Option<(AgentSession, bool)>,
    /// what is new for this attempt, said in the opening message of a session that continues the atom's own
    /// (`resume`, not a fork). See [`Atom::news`].
    pub news: Option<String>,
    /// the agent's own tools this atom's worker gets, by the agent's names; its MCP servers' tools come on
    /// top. `None` = all of them. See [`Atom::tools`].
    pub tools: Option<Vec<String>>,
    /// inline evaluators of this atom: run in the session when the agent tries to stop (Claude Code), each at most its
    /// `max_blocks` times. See [`Atom::inline`].
    pub inline: Vec<Evaluator>,
    /// how a session that failed for no fault of the work is tried again. `None` = the default policy (three tries on
    /// transient failures, crashes and timeouts); `Some(false)` = none. See [`Atom::retry`].
    pub retry: Option<crate::retry::RetrySetting>,
    /// extra arguments of the agent CLI, in place of the run's `defaults.worker_args`
    pub worker_args: Option<Vec<String>>,
    /// the longest one try may run; the session is killed after it (and retried by the policy). `None` = no limit.
    pub timeout: Option<std::time::Duration>,
}

impl Atom {
    /// A named atom, with everything else at its default (Claude, the backend's own model and
    /// effort, [`Isolation::None`], no denies, no prompt).
    pub fn new(name: impl Into<String>) -> Atom {
        Atom { name: Some(name.into()), ..Atom::default() }
    }

    /// An UNNAMED atom — a family's shared shape. This is YAML's `defaults:` block, except YAML has
    /// exactly one and a driver can have as many families as its workflow has kinds of atom.
    ///
    /// A template is never runnable: `rlt.run()` takes a named atom, and the way to name one is
    /// [`Atom::create`].
    pub fn template() -> Atom {
        Atom::default()
    }

    /// Clone this template into a real, NAMED atom. Takes `&self` so one template creates many.
    ///
    /// ⚠ It is `create`, not `named`: the template is not being renamed, it is being instantiated,
    /// and the two verbs mislead about whether the template survives (it does).
    pub fn create(&self, name: impl Into<String>) -> Atom {
        Atom { name: Some(name.into()), ..self.clone() }
    }

    // ---- scalars: OVERRIDE ----

    pub fn agent(mut self, a: Agent) -> Atom {
        self.agent = a;
        self
    }
    pub fn model(mut self, m: impl Into<String>) -> Atom {
        self.model = Some(m.into());
        self
    }
    pub fn effort(mut self, e: Effort) -> Atom {
        self.effort = e;
        self
    }
    pub fn isolation(mut self, i: Isolation) -> Atom {
        self.isolation = i;
        self
    }
    /// How a session that failed for no fault of the work is tried again: the policy's tries, backoff and failure
    /// classes ([`crate::retry`]). The twin of YAML's `retry:`.
    pub fn retry(mut self, policy: crate::retry::Retry) -> Atom {
        self.retry = Some(crate::retry::RetrySetting::Policy(policy));
        self
    }
    /// No retry: a failed session is the end of the atom's try (YAML's `retry: false`).
    pub fn no_retry(mut self) -> Atom {
        self.retry = Some(crate::retry::RetrySetting::Flag(false));
        self
    }
    /// The longest one try of this atom may run (YAML's `timeout:`); a session that passes it is killed and, by the
    /// retry policy, tried again.
    pub fn timeout(mut self, d: std::time::Duration) -> Atom {
        self.timeout = Some(d);
        self
    }
    /// The image this atom runs in under [`Isolation::Container`] — one with the atom's agent CLI
    /// in it (the image contract, `docs/WORKFLOW_FILES.md`). The twin of YAML's `image:`.
    pub fn image(mut self, image: impl Into<String>) -> Atom {
        self.image = Some(image.into());
        self
    }
    /// The atom's role text — the twin of YAML's per-atom `role_prompt:`. Replaces a
    /// [`Atom::role_prompt_file`] the template set, and the run's defaults for this atom.
    pub fn role_prompt(mut self, p: impl Into<String>) -> Atom {
        self.role_prompt = Some(p.into());
        self.role_prompt_file = None;
        self
    }

    /// The atom's role text, from a FILE (relative to `rlt/`, or absolute) — the twin of YAML's
    /// per-atom `role_prompt_file:`. Read at EVERY session start and hashed into
    /// `rlt/private/prompts.jsonl`, like [`Atom::prompt_file`]. Replaces a [`Atom::role_prompt`]
    /// the template set; `rlt.run()` refuses an atom with both, or an unreadable file.
    pub fn role_prompt_file(mut self, rel: impl Into<String>) -> Atom {
        self.role_prompt_file = Some(rel.into());
        self.role_prompt = None;
        self
    }

    /// The atom's task text. Replaces a [`Atom::prompt_file`] the template set.
    pub fn prompt(mut self, p: impl Into<String>) -> Atom {
        self.prompt = Some(p.into());
        self.prompt_file = None;
        self
    }

    /// The atom's task text, from a FILE (relative to `rlt/`, or absolute) — the twin of YAML's
    /// `prompt_file:`. Read at EVERY session start, so an edit applies from the next session, and
    /// its SHA-256 is recorded per session in `rlt/private/prompts.jsonl`. Replaces a
    /// [`Atom::prompt`] the template set; `rlt.run()` refuses an atom with both, or an unreadable file.
    pub fn prompt_file(mut self, rel: impl Into<String>) -> Atom {
        self.prompt_file = Some(rel.into());
        self.prompt = None;
        self
    }

    /// The forward-state file this atom's worker rewrites, relative to the config base
    /// (`rlt/`) — the twin of YAML's `state:` key, and a field rather than prose because four
    /// consumers a `.prompt()` cannot reach read it: the `{{STATE}}` footer, the staleness snapshot,
    /// the "worker did not update its forward state" warning, and the exit brief.
    ///
    /// ⚠ It can escape `rlt/` (`"../docs/STATE.md"`). True of the YAML key today; inherited here,
    /// not created, and deliberately not validated.
    pub fn state(mut self, rel: impl Into<String>) -> Atom {
        self.state = Some(rel.into());
        self
    }

    /// Whether this atom's sessions keep rlt's WORKING MEMORY: the forward state, the wiki, the
    /// memory log and the summary. On by default; it pays off where one atom runs session after
    /// session. Off suits an atom that runs once and hands its result on in its own files: its brief
    /// then names no state, wiki or memory, and no fold or summary runs after it. Off never deletes
    /// memory — a later atom with it on sees what earlier sessions left. Overrides [`crate::driver::Relentless::memory`].
    pub fn memory(mut self, on: bool) -> Atom {
        self.memory = Some(on);
        self
    }

    /// CONTINUE an earlier atom's agent session: this atom's worker starts with that session's
    /// context instead of a fresh one, and appends to it (A-33). Only the agent that ran the session
    /// can continue it; on another agent, a backend that can't resume, or a session the agent no
    /// longer has, the atom says so and starts fresh. The context is a cache, never the record: the
    /// atom must still pass started fresh.
    pub fn resume(mut self, session: &AgentSession) -> Atom {
        self.resume = Some((session.clone(), false));
        self
    }

    /// What is NEW for this attempt (a review to address, the changes since the last result), also in the
    /// brief. A session that continues its own ([`Atom::resume`]) gets it in its opening message too: it
    /// takes the rest of the brief for known and may skim past it. A fresh or forked session reads the brief.
    pub fn news(mut self, text: impl Into<String>) -> Atom {
        self.news = Some(text.into());
        self
    }

    /// BRANCH OFF an earlier atom's agent session: like [`Atom::resume`], but the session itself
    /// stays as it was, so several atoms can each start from it, and a rerun starts from the same
    /// context. A backend that can't fork starts fresh, as [`Atom::resume`] does.
    pub fn fork(mut self, session: &AgentSession) -> Atom {
        self.resume = Some((session.clone(), true));
        self
    }

    /// Run `evaluator` INLINE at this atom's stops: when the agent tries to stop, it runs in the session, and one that is not met sends
    /// the agent back to work, in the same session, with its reason (at most [`Inline::DEFAULT_BLOCKS`] times, or what
    /// [`Evaluator::max_blocks`] says). A script or a command evaluator, with Claude Code as the agent; any other agent runs
    /// without it, and the atom says so.
    ///
    /// An inline evaluator is a nudge, not the contract: ask the same evaluator at the attempt (`rlt.evaluate(&v)` before `rlt.attempt()`), which
    /// is where work is kept or rolled back.
    pub fn inline(mut self, evaluator: &Evaluator) -> Atom {
        self.inline.push(evaluator.clone().inline());
        self
    }

    /// LIMIT the worker to these tools of its agent, by the agent's own names (Claude's `Bash`, `Read`, …);
    /// its MCP servers' tools come on top. A session then starts with only their descriptions in its context.
    /// An agent that can't limit its tools runs with all of them, and the atom says so.
    pub fn tools<I, S>(mut self, names: I) -> Atom
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.tools = Some(names.into_iter().map(Into::into).collect());
        self
    }

    // ---- path lists: ACCUMULATE / SUBTRACT ----

    /// ADD paths this atom may read but not write. Accumulates over whatever a template already set.
    ///
    /// Every entry is normalised on the way in ([`crate::isolation::normalize_path`]), so
    /// `"rlt/evaluators/"`, `"rlt/evaluators"` and `"./rlt/evaluators"` are one path and [`Atom::writable`]'s
    /// subtraction cannot miss by a trailing slash. An entry with no canonical form (one that climbs
    /// above the project root, or names the root itself) is dropped with a warning.
    pub fn readonly<I, S>(mut self, paths: I) -> Atom
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        extend_unique(&mut self.readonly, normalize_paths(paths));
        self
    }

    /// RE-GRANT paths out of what [`Atom::readonly`] accumulated — the exception a reader can see.
    ///
    /// Subtraction is exact on the normalised spelling, so `writable(["src/foo"])` does not carve a
    /// hole in `readonly(["src"])`. It only ever removes: it cannot widen an atom's writable set
    /// beyond what the tier already grants.
    pub fn writable<I, S>(mut self, paths: I) -> Atom
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        extend_unique(&mut self.writable, normalize_paths(paths));
        self
    }

    /// ADD protected paths: globs (`*`, `?`, `**`) this atom may read but never change — the twin
    /// of YAML's `write_deny:`. Accumulates over the template's list and is NEVER reduced:
    /// [`Atom::writable`] does not reach it, so a derived atom cannot lose a protection.
    ///
    /// Unlike `readonly`, it binds on EVERY tier: the attempt rolls back a session that changed a
    /// covered path even under [`Isolation::None`]; a confining tier also denies the write itself.
    /// See [`crate::protect`].
    pub fn write_deny<I, S>(mut self, patterns: I) -> Atom
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let merged = crate::protect::union(&self.write_deny, &crate::protect::normalize(patterns));
        self.write_deny = merged;
        self
    }

    /// The paths this atom may NOT write: `readonly` minus `writable`. What the OS wrapper is
    /// handed, beside — never instead of — its derived `rlt/private/` carve-out.
    pub fn denied(&self) -> Vec<String> {
        denied_paths(&self.readonly, &self.writable)
    }
}

/// Append, skipping what is already there. A repeated path is not two denies, and an accumulating
/// template chain repeats by construction (`sandboxed.create(..).readonly([..])`).
fn extend_unique(dst: &mut Vec<String>, more: Vec<String>) {
    for p in more {
        if !dst.contains(&p) {
            dst.push(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `prompt` and `prompt_file` override AS A PAIR: a derived atom's choice replaces the
    /// template's, so an atom can never inherit both forms.
    #[test]
    fn prompt_and_prompt_file_replace_each_other() {
        let filed = Atom::template().prompt_file("steps/w.md");
        let inline = filed.create("a").prompt("do it");
        assert_eq!((inline.prompt.as_deref(), inline.prompt_file.as_deref()), (Some("do it"), None));
        let back = inline.prompt_file("steps/x.md");
        assert_eq!((back.prompt.as_deref(), back.prompt_file.as_deref()), (None, Some("steps/x.md")));
    }

    /// `role_prompt` and `role_prompt_file` override AS A PAIR too, and independently of the task
    /// prompt's pair.
    #[test]
    fn role_prompt_and_role_prompt_file_replace_each_other() {
        let filed = Atom::template().role_prompt_file("roles/tester.md").prompt("do it");
        let inline = filed.create("a").role_prompt("you are a tester");
        assert_eq!((inline.role_prompt.as_deref(), inline.role_prompt_file.as_deref()), (Some("you are a tester"), None));
        assert_eq!(inline.prompt.as_deref(), Some("do it"), "the task prompt is a separate pair");
        let back = inline.role_prompt_file("roles/x.md");
        assert_eq!((back.role_prompt.as_deref(), back.role_prompt_file.as_deref()), (None, Some("roles/x.md")));
    }

    /// A template survives being created from, and the child carries the template's shape.
    #[test]
    fn create_instantiates_a_template_without_consuming_it() {
        let sandboxed = Atom::template()
            .agent(Agent::Claude)
            .isolation(Isolation::Sandbox)
            .readonly(["tests/", "rlt/evaluators/"]);

        let a = sandboxed.create("implement");
        let b = sandboxed.create("fix");

        assert_eq!(a.name.as_deref(), Some("implement"));
        assert_eq!(b.name.as_deref(), Some("fix"));
        assert_eq!(sandboxed.name, None, "a template stays unnamed and reusable");
        assert_eq!(a.isolation, Isolation::Sandbox);
        assert_eq!(a.readonly, ["tests", "rlt/evaluators"]);
        assert_eq!(b.readonly, ["tests", "rlt/evaluators"]);
    }

    /// Scalars OVERRIDE: the derived atom wins, and the template is untouched.
    #[test]
    fn scalars_override() {
        let tmpl = Atom::template().agent(Agent::Claude).effort(Effort::Low).model("cheap");
        let derived = tmpl.create("spec").agent(Agent::Codex).effort(Effort::High).model("pricey");

        assert_eq!(derived.agent.name(), "codex");
        assert_eq!(derived.effort, Effort::High);
        assert_eq!(derived.model.as_deref(), Some("pricey"));
        assert_eq!(tmpl.agent.name(), "claude", "the template is not mutated by its child");
        assert_eq!(tmpl.effort, Effort::Low);
    }

    /// `readonly` ACCUMULATES: a derived atom cannot silently drop a deny its template set.
    #[test]
    fn readonly_accumulates_down_a_template_chain() {
        let tmpl = Atom::template().isolation(Isolation::Sandbox).readonly(["tests/", "rlt/evaluators/"]);
        let derived = tmpl.create("author_evaluator").readonly(["src/"]);

        assert_eq!(derived.readonly, ["tests", "rlt/evaluators", "src"]);
        assert_eq!(tmpl.readonly, ["tests", "rlt/evaluators"], "the template keeps its own list");
        // repeating a path the template already denies is not a second deny
        assert_eq!(tmpl.create("x").readonly(["tests"]).readonly(["tests/"]).readonly, ["tests", "rlt/evaluators"]);
    }

    /// `writable` SUBTRACTS from what accumulated — re-grant one deny, keep the rest.
    #[test]
    fn writable_subtracts_from_what_readonly_accumulated() {
        let sandboxed = Atom::template().isolation(Isolation::Sandbox).readonly(["tests/", "rlt/evaluators/"]);

        // the atom that SHOULD add tests re-grants exactly that one; `rlt/evaluators/` stays denied.
        let implement = sandboxed.create("implement").writable(["tests/"]);
        assert_eq!(implement.denied(), ["rlt/evaluators"]);

        // the only atom that may write graders — and `src/` is denied on top.
        let author = sandboxed.create("author_evaluator").readonly(["src/"]).writable(["rlt/evaluators/"]);
        assert_eq!(author.denied(), ["tests", "src"]);

        // a sibling that re-grants nothing keeps both.
        assert_eq!(sandboxed.create("fix").denied(), ["tests", "rlt/evaluators"]);
    }

    /// ⚠ THE TRAILING SLASH. Subtraction compares strings; without normalisation on input, this
    /// case subtracts NOTHING while reading to its author exactly like it worked.
    #[test]
    fn a_trailing_slash_cannot_break_the_subtraction() {
        let s = Atom::template()
            .isolation(Isolation::Sandbox)
            .readonly(["rlt/evaluators/", "src"])   // WITH the slash
            .create("author_evaluator")
            .writable(["rlt/evaluators", "./src/"]); // WITHOUT it, and with a `./`

        assert_eq!(s.writable, ["rlt/evaluators", "src"]);
        assert!(s.denied().is_empty(), "both denies were re-granted: {:?}", s.denied());
    }

    /// A path with no canonical form is dropped, not stored — storing it would put an entry in the
    /// deny list that no `writable` spelling can ever subtract.
    #[test]
    fn an_uncanonical_path_is_dropped() {
        let s = Atom::new("x").readonly(["../escape", "src/", ".", "rlt/evaluators/../evaluators"]);
        assert_eq!(s.readonly, ["src", "rlt/evaluators"]);
    }

    /// `write_deny` ACCUMULATES and `writable` cannot touch it — the one list a derived atom can
    /// never shrink.
    #[test]
    fn write_deny_accumulates_and_writable_cannot_subtract_from_it() {
        let tmpl = Atom::template().write_deny(["tests/oracles/"]);
        let s = tmpl.create("implement").write_deny(["**/*.golden", "./tests/oracles/**"]).writable(["tests/oracles"]);
        assert_eq!(s.write_deny, ["tests/oracles/**", "**/*.golden"]);
        assert_eq!(tmpl.write_deny, ["tests/oracles/**"], "the template keeps its own list");
    }

    /// `Atom::new` and `Atom::template().create(..)` differ in exactly one thing: the template's
    /// accumulated shape.
    #[test]
    fn new_is_an_empty_template_that_was_named() {
        let a = Atom::new("document").prompt("write the docs");
        let b = Atom::template().create("document").prompt("write the docs");
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
    }
}

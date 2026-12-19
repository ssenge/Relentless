//! `impl RelentlessConfig` behaviour: the ruler/worker backend resolution, the per-atom merge into a
//! [`ResolvedAtom`], the agent-name collection, `load` + its CI-friendly env overrides, plus the
//! partial-parse agent reader and the `env_u64`/`env_f64` parse helpers. Pure behaviour — the serde
//! shape and the `default_*` fns live in the parent module.

use super::*;
use anyhow::anyhow;
use std::path::Path;

impl RelentlessConfig {
    /// The **RULER**: the backend that runs the rubric evaluators and the summarizer — the role `ruler`'s agent.
    pub fn ruler_backend(&self) -> Result<&'static dyn AgentBackend> {
        for_name(&self.evaluator.agent)
    }

    /// The default WORKER backend (the role `worker`'s agent) — for the banner/dashboard and for the paths
    /// that want "the primary agent" without a specific atom. Per-atom, use [`Self::resolve_atom`].
    pub fn worker_backend(&self) -> Result<&'static dyn AgentBackend> {
        for_name(&self.defaults.agent)
    }

    /// The ruler's model (the role `ruler`'s), resolved against the ruler. Absent = the ruler's cheap default.
    pub fn evaluator_model(&self, ruler: &dyn AgentBackend) -> String {
        self.evaluator.model.clone().unwrap_or_else(|| ruler.default_summary_model().to_string())
    }

    /// Merge a named atom's body over [`Defaults`] into a [`ResolvedAtom`]. Errors (listing the
    /// palette) if the name is not a key in `atoms:` — a startup hard error, never a runtime surprise.
    pub fn resolve_atom(&self, name: &str) -> Result<ResolvedAtom> {
        let body = self.atoms.get(name).ok_or_else(|| {
            let names: Vec<&str> = self.atoms.keys().map(String::as_str).collect();
            anyhow!("unknown atom `{name}` — not a key in `atoms:`. defined: {}", names.join(", "))
        })?;
        let role = if body.role_prompt.is_some() || body.role_prompt_file.is_some() {
            (&body.role_prompt, &body.role_prompt_file)
        } else {
            (&self.defaults.role_prompt, &self.defaults.role_prompt_file)
        };
        // an atom on a role of its own (not `worker`) takes that role's agent, model and effort TOGETHER: a codex
        // reviewer must not inherit the claude worker's model.
        let (model, effort) = match &body.agent {
            Some(_) => (body.model.clone(), body.effort.clone()),
            None => (self.defaults.model.clone(), self.defaults.effort.clone()),
        };
        Ok(ResolvedAtom {
            name: name.to_string(),
            agent: body.agent.clone().unwrap_or_else(|| self.defaults.agent.clone()),
            model,
            effort,
            worker_args: body.worker_args.clone().unwrap_or_else(|| self.defaults.worker_args.clone()),
            state: body.state.clone().unwrap_or_else(|| self.defaults.state.clone()),
            retry: crate::retry::resolved(body.retry.as_ref().or(self.defaults.retry.as_ref())),
            timeout_secs: body.timeout.or(self.defaults.timeout).map(|d| d.0),
            memory: true,
            resume: None,
            news: None,
            user_settings: true,
            system_prompt: None,
            // the pair inherits AS A PAIR: an atom naming either form replaces both of the defaults'.
            role_prompt: role.0.clone(),
            role_prompt_file: role.1.clone(),
            prompt: body.prompt.clone(),
            prompt_file: body.prompt_file.clone(),
            stage_only: body.stage_only,
            inline: vec![],
            // Copy type → no clone. atom overrides defaults; both absent ⇒ Isolation::None.
            isolation: body.isolation.or(self.defaults.isolation).unwrap_or_default(),
            image: body
                .image
                .clone()
                .or_else(|| self.defaults.image.clone())
                .unwrap_or_else(|| crate::isolation::DEFAULT_IMAGE.to_string()),
            // Normalised HERE, on the way in, exactly as the driver's builder does it — `writable`
            // subtracts by string, so `writable: [rlt/evaluators]` against `readonly: [rlt/evaluators/]`
            // would otherwise subtract nothing while reading like it worked. There is no
            // `defaults.readonly`: the YAML path has one defaults block and repeating the list per
            // atom is the shape `sample_workflow.yaml` documents (the Rust path's templates are the
            // answer to that repetition).
            readonly: crate::isolation::normalize_paths(&body.readonly),
            writable: crate::isolation::normalize_paths(&body.writable),
            // UNION, never override: an atom can add protected paths, never drop the default ones.
            write_deny: crate::protect::union(&self.defaults.write_deny, &body.write_deny),
            contract: body.contract.clone(),
            // YAML cannot name a driver-supplied backend; `agent:` is a string there.
            custom: None,
        })
    }

    /// The RUN-LEVEL blast-radius tier — the STRONGEST tier the defaults or any atom names. The
    /// tier evaluators run in (§2.5, "evaluators take the run tier") and the run-level teardown hook
    /// (`on_stop`) fires in. Over-approximates deliberately: an atom that overrides the defaults'
    /// tier downward does not lower it — confining an evaluator that maybe didn't need it is harmless;
    /// leaving it unconfined when a confined worker ran is the escape.
    ///
    /// `container` counts. It used not to — evaluators and hooks were host tooling while the container
    /// tier could not run an agent, and the residual (a container worker rewrites an evaluator script
    /// that then runs on the host) was documented rather than closed. With an agent image in the
    /// container (the image contract), the image that runs the agent runs the evaluators too
    /// ([`Self::evaluator_image`]), and the residual is closed. Hooks stay host tooling
    /// ([`crate::hooks::run`]).
    pub fn run_isolation(&self) -> crate::isolation::Isolation {
        let base = self.defaults.isolation.unwrap_or_default();
        self.atoms.values().filter_map(|b| b.isolation).fold(base, |t, s| t.strongest(s))
    }

    /// The image evaluators run in when [`Self::run_isolation`] is `container`: `evaluator.image`, else
    /// `defaults.image`, else the ONE image every container atom resolves to, else the default
    /// base image. `Err` (the problem, for `evaluator.image`) when container atoms name several
    /// different images and neither key says which one the evaluators' toolchain is in.
    pub fn evaluator_image(&self) -> Result<String, String> {
        if let Some(i) = self.evaluator.image.as_ref().or(self.defaults.image.as_ref()) {
            return Ok(i.clone());
        }
        let mut images: Vec<String> = self
            .atoms
            .keys()
            .filter_map(|n| self.resolve_atom(n).ok())
            .filter(|s| s.isolation == crate::isolation::Isolation::Container)
            .map(|s| s.image)
            .collect();
        images.sort();
        images.dedup();
        match images.as_slice() {
            [] => Ok(crate::isolation::DEFAULT_IMAGE.to_string()),
            [one] => Ok(one.clone()),
            many => Err(format!(
                "the container steps run in {} different images ({}) and neither `evaluator.image` nor \
                 `defaults.image` says which one the evaluators run in — set `evaluator.image` to the image \
                 with your evaluators' toolchain",
                many.len(),
                many.join(", ")
            )),
        }
    }

    /// Every distinct agent the roles give (the worker, the ruler, each atom's role) — so `rlt doctor` and the
    /// capability check can cover EVERY agent the sequence names (§7.3), not just one.
    pub fn agent_names(&self) -> Vec<String> {
        let mut names = vec![self.defaults.agent.clone(), self.evaluator.agent.clone()];
        for body in self.atoms.values() {
            if let Some(a) = &body.agent {
                names.push(a.clone());
            }
        }
        names.sort();
        names.dedup();
        names
    }

    /// Read ONLY the worker agent (the inline role `worker`'s), tolerating a missing / unparseable /
    /// partial file — for `doctor`, which must name an agent when the workflow file may be broken.
    /// Missing → `"claude"`.
    pub fn agent_name(path: &Path) -> String {
        read_agent(path, "worker")
    }

    /// Read ONLY the ruler agent (the inline role `ruler`'s) — for `evaluate`, which runs an evaluator on
    /// the RULER off a workflow file that may not load.
    pub fn ruler_name(path: &Path) -> String {
        read_agent(path, "ruler")
    }

    /// Load the workflow file at `path` — a term of the loop shape, lowered onto the loop engine
    /// ([`crate::workflow::term`]) — for the project at `project` (which names it, and holds a roles file).
    pub fn load(path: &Path, project: &Path) -> Result<Self> {
        if !path.exists() {
            anyhow::bail!("no workflow file {} — `rlt init` scaffolds `rlt/loop.yaml`, `/rlt:new` writes one from your plans", path.display());
        }
        // BEFORE serde, because `deny_unknown_fields` would report `wall_hours` as merely unknown
        // and the reader would "fix" it by renaming — which is the one migration that silently
        // breaks. Checked on the RAW text so it catches the key AND the condition term in one pass.
        Self::reject_removed_keys(path)?;
        let text = std::fs::read_to_string(path).map_err(|e| anyhow!("reading {}: {e}", path.display()))?;
        let mut cfg = crate::workflow::term::loop_config(&text).map_err(|e| anyhow!("{}: {e:#}", path.display()))?;
        let problems = cfg.finish_load(project);
        if !problems.is_empty() {
            anyhow::bail!("{}: {}", path.display(), crate::problem::render(&problems));
        }
        Ok(cfg)
    }

    /// The project's name: its folder's (canonical, so `.` names the folder it is).
    pub fn project_name(project: &Path) -> String {
        let dir = std::fs::canonicalize(project).unwrap_or_else(|_| project.to_path_buf());
        dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "project".into())
    }

    /// Fills the agent, model and effort of the worker (`defaults`), the ruler (`evaluator`) and each atom whose
    /// `role:` is not `worker` from `roles:`; each problem located. A role left out keeps rlt's default.
    pub(crate) fn apply_roles(&mut self, project: &Path) -> Vec<crate::problem::Problem> {
        use crate::problem::Problem;
        let roles = match self.roles.as_ref().map(|r| r.resolve(project)) {
            None => None,
            Some(Ok(r)) => Some(r),
            Some(Err(e)) => return vec![Problem::new("roles", format!("{e:#}"))],
        };
        let find = |name: &str| roles.as_ref().and_then(|r| r.find(name)).cloned();
        let mut problems = vec![];
        if let Some(w) = find("worker") {
            (self.defaults.agent, self.defaults.model) = (w.agent.name().to_string(), w.model.clone());
            self.defaults.effort = w.effort.as_str().map(String::from);
        }
        if let Some(r) = find("ruler") {
            (self.evaluator.agent, self.evaluator.model) = (r.agent.name().to_string(), r.model.clone());
            if r.effort != crate::driver::Effort::Default {
                problems.push(Problem::new("roles.ruler.effort", "the ruler of a loop takes no effort: its one-shot calls run at the agent's own"));
            }
        }
        for (name, body) in &mut self.atoms {
            let role = body.role.as_deref().unwrap_or("worker");
            match find(role) {
                // the worker's role is `defaults`, which the atom inherits
                _ if role == "worker" => {}
                Some(r) => {
                    (body.agent, body.model) = (Some(r.agent.name().to_string()), r.model.clone());
                    body.effort = r.effort.as_str().map(String::from);
                }
                None => problems.push(Problem::new(format!("atoms.{name}.role"), format!("no role `{role}` under `roles:`"))),
            }
        }
        problems
    }

    /// Makes the command agents of `agents:` known by name (so a role can name one as its `agent:`).
    pub fn register_agents(&self) -> Result<()> {
        for (name, spec) in &self.agents {
            crate::backend::register_command(name, spec.clone())?;
        }
        Ok(())
    }

    /// What [`Self::load`] does after serde: the project's name, the command agents, the roles, the env
    /// overrides, then the clock-unit warning; the problems found, located. Shared with `rlt check`, which
    /// parses the text itself so it can collect every problem.
    pub(crate) fn finish_load(&mut self, project: &Path) -> Vec<crate::problem::Problem> {
        self.project = Self::project_name(project);
        let mut problems = vec![];
        if let Err(e) = self.register_agents() {
            problems.push(crate::problem::Problem::new("agents", e.to_string()));
        }
        problems.extend(self.apply_roles(project));
        self.apply_env_overrides();
        self.warn_suspicious_clock_bounds();
        problems
    }

    /// A hard error naming the replacement AND doing the arithmetic.
    ///
    /// `wall_hours` became `wall_time`, in **seconds** — a 3600x unit change. serde's
    /// `deny_unknown_fields` catches `limits.wall_hours`, but its message ("unknown field") invites
    /// exactly the wrong repair, and it cannot see `abort_if: "wall_hours >= 8"` at all because that
    /// is a string. Both surfaces are caught here, in the raw YAML, and the message converts the
    /// value for the reader. See `internal/HUMAN_LOOP.md` §7.4.1.
    pub(crate) fn reject_removed_keys(path: &Path) -> Result<()> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(_) => return Ok(()), // a missing/unreadable file is `load_yaml`'s error to report
        };
        for (n, line) in text.lines().enumerate() {
            // Comment-aware: a config that DOCUMENTS the migration must still load.
            let code = line.split('#').next().unwrap_or("");
            if !code.contains("wall_hours") {
                continue;
            }
            let hint = code
                .split(|c: char| !c.is_ascii_digit() && c != '.')
                .filter(|t| !t.is_empty())
                .find_map(|t| t.parse::<f64>().ok())
                .map(|h| format!("\n    you wrote {h} — in seconds that is {}", (h * 3600.0) as u64))
                .unwrap_or_default();
            anyhow::bail!(
                "{}:{}: `wall_hours` was REPLACED by `wall_time`, and the unit is now SECONDS.{}\n\n\
                 \x20   abort_if: \"wall_hours >= 8\"  ->  abort_if: \"work_time >= 28800\"\n\
                 \x20   limits: {{ wall_hours: 8 }}    ->  limits: {{ wall_time: 28800 }}\n\n\
                 \x20 There is no alias on purpose: renaming the key without converting the number turns \
                 an 8-hour ceiling into an 8-second one.\n\
                 \x20 `wall_time` is END-TO-END (a deadline; human waiting counts against it). \
                 `work_time` excludes time spent waiting for a human, and is usually what you want.",
                path.display(),
                n + 1,
                hint,
            );
        }
        Ok(())
    }

    /// Warn when a clock bound looks like it was written in hours.
    ///
    /// A fresh config has no old key to catch, so this is the only guard against the trap the rename
    /// creates. `work_time >= 8` is legal — a smoke test may want eight seconds — and is nearly
    /// always somebody thinking in hours. A warning, never an error: rlt does not overrule a bound
    /// its operator actually meant.
    fn warn_suspicious_clock_bounds(&self) {
        const FLOOR: f64 = 60.0;
        const TERMS: [&str; 3] = ["wall_time", "human_wait_time", "work_time"];
        let mut sus: Vec<String> = Vec::new();

        for (what, v) in [
            ("limits.wall_time", self.sequence.limits.wall_time),
            ("limits.work_time", self.sequence.limits.work_time),
        ] {
            if let Some(v) = v {
                if v > 0.0 && v < FLOOR {
                    sus.push(format!("{what}: {v}"));
                }
            }
        }

        let mut exprs: Vec<(&str, &str)> = vec![("workflow.until", self.sequence.until.as_str())];
        for (what, e) in [("abort_if", &self.sequence.abort_if), ("notify_if", &self.sequence.notify_if)] {
            if let Some(e) = e.as_deref() {
                exprs.push((what, e));
            }
        }
        for (what, expr) in exprs {
            for term in TERMS {
                for rest in expr.split(term).skip(1) {
                    let n = rest
                        .trim_start_matches(|c: char| matches!(c, '>' | '<' | '=' | '!') || c.is_whitespace())
                        .split_whitespace()
                        .next()
                        .and_then(|t| t.trim_end_matches(')').parse::<f64>().ok());
                    if let Some(n) = n {
                        if n > 0.0 && n < FLOOR {
                            sus.push(format!("{what}: `{term}` compared against {n}"));
                        }
                    }
                }
            }
        }

        for s in sus {
            eprintln!(
                "  ⚠ {s} — the clock terms are in SECONDS. If you meant hours, multiply by 3600 (8h = 28800). Proceeding as written."
            );
        }
    }

    /// CI-friendly env overrides, re-homed under the new shape (§4.1). `RLT_MODEL` → the worker's model,
    /// `RLT_COST_TOTAL` → limits.cost, `RLT_TOKEN_BUDGET` → limits.tokens.
    pub(super) fn apply_env_overrides(&mut self) {
        if let Ok(v) = std::env::var("RLT_MODEL") {
            self.defaults.model = Some(v);
        }
        if let Some(v) = env_u64("RLT_HEARTBEAT_SECS") {
            self.heartbeat_secs = v;
        }
        if let Some(v) = env_u64("RLT_WATCHDOG_IDLE_SECS") {
            self.watchdog.idle_secs = v;
        }
        if let Some(v) = env_u64("RLT_WATCHDOG_CPU_GRACE") {
            self.watchdog.cpu_grace = v;
        }
        if let Some(v) = env_u64("RLT_RATELIMIT_BACKOFF") {
            self.ratelimit_backoff_secs = v;
        }
        if let Some(v) = env_f64("RLT_COST_TOTAL") {
            self.sequence.limits.cost = Some(v);
        }
        if let Some(v) = env_u64("RLT_TOKEN_BUDGET") {
            self.sequence.limits.tokens = Some(v);
        }
        if let Some(v) = env_u64("RLT_MEMORY_MAX_KB") {
            self.memory.max_kb = if v == 0 { None } else { Some(v) };
        }
        if let Some(v) = env_u64("RLT_MEMORY_INJECT_KB") {
            self.memory.inject_kb = if v == 0 { None } else { Some(v) };
        }
    }
}

/// Partial-parse the agent of the inline role `role` from a workflow file without the deny_unknown_fields
/// full parse, so it survives a file that is missing / broken / half-written. Missing → `"claude"`.
fn read_agent(path: &Path, role: &str) -> String {
    let doc: Option<serde_yaml::Value> = std::fs::read_to_string(path).ok().and_then(|t| serde_yaml::from_str(&t).ok());
    doc.as_ref()
        .and_then(|d| d.get("roles")?.get(role)?.get("agent")?.as_str().map(String::from))
        .unwrap_or_else(default_agent)
}

fn env_u64(key: &str) -> Option<u64> {
    std::env::var(key).ok()?.parse().ok()
}

fn env_f64(key: &str) -> Option<f64> {
    std::env::var(key).ok()?.parse().ok()
}

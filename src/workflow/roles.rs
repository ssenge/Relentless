//! Roles (A-31): the few roles a workflow uses across its atoms (a worker, a reviewer on another agent, a loop's
//! ruler), each an agent, a model and an effort. A workflow file names them under `roles:`, inline or as the named
//! roles of a file in the project; a loop and a process read that key with the one parser here.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{anyhow, Context as _};
use serde::Deserialize;

use crate::core::model::Evaluator;
use crate::driver::{Agent, Effort, Atom};

/// One role as a workflow file or a roles file names it.
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoleSpec {
    /// `claude`, `codex`, `copilot`, a preset agent, or one under `agents:`
    pub agent: String,
    /// the model; none: the agent's own (codex: leave it out)
    #[serde(default)]
    pub model: Option<String>,
    /// `low`, `medium`, `high`, `xhigh` or `max`; none: the agent's own
    #[serde(default)]
    pub effort: Option<String>,
}

/// `roles:` of a workflow file: inline (`worker: { agent, model, effort }`), or `{ file, names }`, the roles `names`
/// from the top-level keys of a YAML file in the project.
#[derive(Debug, Clone)]
pub enum RolesSpec {
    Inline(BTreeMap<String, RoleSpec>),
    File { file: String, names: Vec<String> },
}

/// The file form's keys.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RolesFile {
    file: String,
    #[serde(default = "default_names")]
    names: Vec<String>,
}

/// The roles a `{ file }` without `names` must have.
fn default_names() -> Vec<String> {
    vec!["worker".into(), "critic".into()]
}

/// A `file:` with a string is the file form; anything else is the inline map. Hand-written (not `untagged`) so a typo
/// inside a role is refused by name instead of as "did not match any variant".
impl<'de> Deserialize<'de> for RolesSpec {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let v = serde_yaml::Value::deserialize(d)?;
        if v.get("file").is_some_and(serde_yaml::Value::is_string) {
            let f: RolesFile = serde_yaml::from_value(v).map_err(D::Error::custom)?;
            return Ok(RolesSpec::File { file: f.file, names: f.names });
        }
        serde_yaml::from_value(v).map(RolesSpec::Inline).map_err(D::Error::custom)
    }
}

/// The schema twin of the `Deserialize` above: one object whose `file`/`names` are the file form and whose other keys
/// are inline roles (the parser refuses a mix).
impl schemars::JsonSchema for RolesSpec {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "RolesSpec".into()
    }
    fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let role = g.subschema_for::<RoleSpec>();
        schemars::json_schema!({
            "description": "Inline: role name → `{ agent, model, effort }`. Or `{ file, names }`: the roles `names` (default \
                            worker, critic) from the top-level keys of a YAML file in the project.",
            "type": "object",
            "properties": { "file": { "type": "string" }, "names": { "type": "array", "items": { "type": "string" } } },
            "additionalProperties": role
        })
    }
}

impl RolesSpec {
    /// The names of the roles this spec gives.
    pub fn names(&self) -> Vec<String> {
        match self {
            RolesSpec::Inline(map) => map.keys().cloned().collect(),
            RolesSpec::File { names, .. } => names.clone(),
        }
    }

    /// The roles, a file read from `project`; unchecked against the machine. An unknown agent or effort is an error.
    pub fn resolve(&self, project: &Path) -> anyhow::Result<Roles> {
        match self {
            RolesSpec::Inline(map) => {
                let roles = map.iter().map(|(name, spec)| Ok((name.clone(), role(name, spec)?))).collect::<anyhow::Result<_>>()?;
                Ok(Roles(roles))
            }
            RolesSpec::File { file, names } => {
                let path = project.join(file);
                let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                Roles::parse(&text, &names).with_context(|| format!("in {}", path.display()))
            }
        }
    }
}

/// A role from its spec: the agent and the effort parsed.
fn role(name: &str, spec: &RoleSpec) -> anyhow::Result<Role> {
    let agent = spec.agent.parse().map_err(|e: String| anyhow!("role `{name}`: {e}"))?;
    let effort = match &spec.effort {
        Some(e) => e.parse().map_err(|e: String| anyhow!("role `{name}`: {e}"))?,
        None => Effort::Default,
    };
    Ok(Role { agent, model: spec.model.clone(), effort })
}

/// A role: its agent, model (none: the agent's own) and effort.
#[derive(Debug, Clone)]
pub struct Role {
    pub agent: Agent,
    pub model: Option<String>,
    pub effort: Effort,
}

/// The roles a workflow uses, by name.
#[derive(Debug, Clone)]
pub struct Roles(BTreeMap<String, Role>);

impl Roles {
    /// Reads the roles `names` from the top-level keys of the YAML `file` (other keys are left alone); a
    /// missing role, an unknown agent or effort, or an agent that isn't installed is an error.
    pub fn load(file: &Path, names: &[&str]) -> anyhow::Result<Roles> {
        let text = std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
        Roles::parse(&text, names).with_context(|| format!("in {}", file.display()))?.installed()
    }

    /// The roles a workflow file's `roles:` gives (a file read from `project`); an agent that isn't installed is
    /// an error.
    pub fn of(spec: &RolesSpec, project: &Path) -> anyhow::Result<Roles> {
        spec.resolve(project)?.installed()
    }

    /// These roles, once each one's agent is known to be installed.
    fn installed(self) -> anyhow::Result<Roles> {
        for (name, role) in &self.0 {
            crate::backend::for_name(role.agent.name())?.preflight().with_context(|| format!("role `{name}`"))?;
        }
        Ok(self)
    }

    /// The roles `names` from the top-level keys of YAML `text` (other keys are left alone), unchecked against the
    /// machine; a missing role, an unknown agent or effort is an error.
    pub fn parse(text: &str, names: &[&str]) -> anyhow::Result<Roles> {
        let all: BTreeMap<String, serde_yaml::Value> = serde_yaml::from_str(text)?;
        let mut roles = BTreeMap::new();
        for name in names {
            let value = all.get(*name).ok_or_else(|| anyhow!("no role `{name}`"))?;
            let spec: RoleSpec = serde_yaml::from_value(value.clone()).with_context(|| format!("role `{name}`"))?;
            roles.insert(name.to_string(), role(name, &spec)?);
        }
        Ok(Roles(roles))
    }

    /// The roles a workflow without `roles:` runs with, from the agents installed here: the `worker` and the `ruler` the
    /// first of claude, codex and copilot that is installed, the `critic` the next one (none when only one is: a review is
    /// a second opinion). Each with its agent's own model and effort.
    pub fn defaults() -> anyhow::Result<Roles> {
        let installed: Vec<&str> = ["claude", "codex", "copilot"].into_iter()
            .filter(|n| crate::backend::for_name(n).is_ok_and(|b| b.preflight().is_ok()))
            .collect();
        let Some(worker) = installed.first() else {
            return Err(anyhow!("no agent is installed (claude, codex or copilot): name the roles under `roles:`"));
        };
        let role = |agent: &str| Role { agent: agent.parse().expect("a known agent"), model: None, effort: Effort::Default };
        let named = [("worker", Some(worker)), ("ruler", Some(worker)), ("critic", installed.get(1))];
        Ok(Roles(named.into_iter().filter_map(|(n, a)| Some((n.to_string(), role(a?)))).collect()))
    }

    /// The names of the roles, in order.
    pub fn names(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    /// The role `name`, if there is one.
    pub fn find(&self, name: &str) -> Option<&Role> {
        self.0.get(name)
    }

    /// The role `name`; panics when it wasn't loaded (a driver names only roles it loaded).
    pub fn get(&self, name: &str) -> &Role {
        self.find(name).unwrap_or_else(|| panic!("role `{name}` was not loaded"))
    }

    /// An atom named `name` on role `role`, with its task in `prompt_file`.
    pub fn atom(&self, role: &str, name: &str, prompt_file: impl Into<String>) -> Atom {
        let r = self.get(role);
        let step = Atom::new(name).agent(r.agent.clone()).effort(r.effort).prompt_file(prompt_file);
        match &r.model {
            Some(m) => step.model(m.as_str()),
            None => step,
        }
    }

    /// A rubric evaluator named `name` on role `role`, with its criteria in `rubric`.
    pub fn evaluator(&self, role: &str, name: &str, rubric: impl Into<std::path::PathBuf>) -> Evaluator {
        let r = self.get(role);
        let evaluator = Evaluator::rubric(name, rubric).agent(r.agent.clone()).effort(r.effort);
        match &r.model {
            Some(m) => evaluator.model(m.as_str()),
            None => evaluator,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two roles set an atom's and an evaluator's agent, model and effort; other keys stay unread.
    #[test]
    fn roles_set_the_atoms_and_the_evaluators_agent_model_and_effort() {
        let text = "worker: { agent: claude, model: m1, effort: high }\ncritic: { agent: codex }\ntools: [x]\n";
        let roles = Roles::parse(text, &["worker", "critic"]).unwrap();
        let step = roles.atom("worker", "1 Do", "/x/do.md");
        assert_eq!((step.agent.name(), step.model.as_deref(), step.effort), ("claude", Some("m1"), Effort::High));
        assert_eq!(roles.get("critic").agent.name(), "codex");
        assert!(Roles::parse(text, &["planner"]).unwrap_err().to_string().contains("no role `planner`"));
        assert!(Roles::parse("worker: { agent: gpt }\n", &["worker"]).is_err());
    }

    /// `roles:` inline and from a file resolve through the same parse; a typo inside an inline role is refused by name,
    /// and a file's roles are only those `names` lists.
    #[test]
    fn roles_inline_and_from_a_file_resolve_alike() {
        let inline: RolesSpec = serde_yaml::from_str("worker: { agent: claude, effort: max }\nruler: { agent: codex }\n").unwrap();
        assert_eq!(inline.names(), ["ruler", "worker"]);
        let roles = inline.resolve(Path::new("/nowhere")).unwrap();
        assert_eq!((roles.get("worker").effort, roles.get("ruler").agent.name()), (Effort::Max, "codex"));

        let project = tempfile::tempdir().unwrap();
        std::fs::write(project.path().join("tools.yaml"), "worker: { agent: codex, model: m }\nother: 1\n").unwrap();
        let file: RolesSpec = serde_yaml::from_str("{ file: tools.yaml, names: [worker] }").unwrap();
        assert_eq!(file.names(), ["worker"]);
        let roles = file.resolve(project.path()).unwrap();
        assert_eq!((roles.get("worker").agent.name(), roles.get("worker").model.as_deref()), ("codex", Some("m")));
        assert!(roles.find("other").is_none());
        let default: RolesSpec = serde_yaml::from_str("{ file: tools.yaml }").unwrap();
        assert_eq!(default.names(), ["worker", "critic"]);
        assert!(default.resolve(project.path()).unwrap_err().to_string().contains("tools.yaml"), "no critic in the file");

        let typo = serde_yaml::from_str::<RolesSpec>("worker: { agent: claude, modle: m }\n").unwrap_err().to_string();
        assert!(typo.contains("modle"), "{typo}");
        assert!(serde_yaml::from_str::<RolesSpec>("{ file: t.yaml, nmes: [w] }").unwrap_err().to_string().contains("nmes"));
        let bad = serde_yaml::from_str::<RolesSpec>("worker: { agent: claude, effort: huge }\n").unwrap();
        assert!(bad.resolve(Path::new(".")).is_err(), "an unknown effort");
    }
}

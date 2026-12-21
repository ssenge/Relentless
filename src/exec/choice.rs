//! An atom's choice (A-37): its tries, first to last, each working on what the one
//! before left and verified by the atom's own checks and critic. The first try that meets them ends it; an unmet
//! one hands over to the next; the last one goes to the repair as an atom always did. A re-entry with a note
//! starts one try above the one the atom reached.

use serde::Deserialize;

/// One try as the config writes it.
#[derive(Deserialize, Clone, Debug, PartialEq, schemars::JsonSchema)]
#[serde(untagged)]
pub enum TrySpec {
    /// `agent`: from here, a decider picks the next tries.
    Decide(String),
    /// `{ tool: <capability or bound tool> }`: a tool changes the atom's work (`choice.tool_run`), then its checks.
    Tool { tool: String },
    /// An agent session in a mode, with its model, effort and repair rounds.
    Agent(AgentTry),
}

/// An agent try: how the atom's worker runs on it.
#[derive(Deserialize, Clone, Debug, PartialEq, Default, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentTry {
    #[serde(default)]
    pub mode: Mode,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub agent: Option<String>,
    pub repairs: Option<usize>,
    pub max: Option<usize>,
}

/// How an agent try is verified and repaired; an atom's checks run in every mode.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Default, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// the checks alone, `repairs` rounds
    Once,
    /// the checks and the critic, `repairs` rounds (an atom without checks: the critic alone)
    Dcr,
    #[default]
    Dccr,
    /// the checks and the critic, until met or stalled, at most `max` rounds
    Converge,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The config's three kinds of try, and the defaults of an agent try.
    #[test]
    fn a_choice_reads_its_three_kinds_of_try() {
        let tries: Vec<TrySpec> = serde_yaml::from_str(
            "- { tool: transform.recipes }\n- { mode: converge, model: large, max: 4 }\n- agent\n- {}\n").unwrap();
        assert_eq!(tries[0], TrySpec::Tool { tool: "transform.recipes".into() });
        assert_eq!(tries[1], TrySpec::Agent(AgentTry { mode: Mode::Converge, model: Some("large".into()),
                                                         max: Some(4), ..AgentTry::default() }));
        assert_eq!(tries[2], TrySpec::Decide("agent".into()));
        assert_eq!(tries[3], TrySpec::Agent(AgentTry::default()), "an empty try is dccr with the step's own settings");
        assert!(serde_yaml::from_str::<Vec<TrySpec>>("- { mode: once, bogus: 1 }\n").is_err());
    }
}

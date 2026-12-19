//! Refresh by read set, the algebra's `refresh(s) = u_s + ¬u_s·s`: on a re-entry (`--from`, a repair's, a gate's decision),
//! an atom after the re-entry point whose read set is unchanged since its last met result (u_s) is not run again; its
//! postcondition is asked instead, and met, the atom counts as met (`refreshed`). An atom that may refresh and doesn't
//! (what it reads or writes changed, its postcondition no longer holds, its instructions changed) runs again, recorded
//! `stale` with why. The re-entry atom itself always runs; an atom without `reads` reads everything, so it always runs.
//! One rule for every kind of atom: an agent's, a script's, an exam's and an approval's.

use super::flow::Flow;
use super::git::changed_since;
use crate::core::model::Evaluator;

/// What an atom that may refresh is held to.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReadSet<'a> {
    /// what it reads (git pathspecs, its names filled in); none: everything, so it never refreshes
    pub reads: Option<&'a [String]>,
    /// what it writes, when it declares it: changed by anyone since its result, the result is no longer the atom's own
    pub writes: Option<&'a [String]>,
}

/// What the refresh check of an atom came to.
#[derive(Debug, PartialEq)]
pub(crate) enum Refresh {
    /// u_s held and its postcondition is met: it counts as met without running
    Refreshed,
    /// what it reads or writes changed since its result: it runs again on its result
    Changed,
    /// nothing it reads changed, but its postcondition no longer holds: it runs again whole
    Unmet,
}

impl Flow {
    /// The commit atom `name`'s last met result (one of `kinds`, or `refreshed`) stands on, when the run may refresh
    /// it: the run re-entered before it (it isn't the re-entry atom), keeps the later results (no `--reset`), and gave
    /// no result of it yet (an atom called again in this run is called for something new).
    pub(crate) fn refreshing(&self, name: &str, kinds: &[&str]) -> Option<String> {
        let from = self.run.from.as_deref()?;
        if self.run.reset || from == self.key_of(name) || self.log().gave(name) {
            return None;
        }
        let kinds: Vec<&str> = kinds.iter().copied().chain(["refreshed"]).collect();
        self.log().last_commit(name, &kinds)
    }

    /// The refresh check of atom `name`, whose last met result stands on `commit`: nothing under its reads and its
    /// declared writes changed since, then `post` (its postcondition: why it is unmet, or none) asked now. Recorded:
    /// `refreshed` when both hold, else `stale` with why it runs again.
    pub(crate) fn refresh_check(&self, name: &str, commit: &str, set: ReadSet, post: &dyn Fn() -> Option<String>) -> Refresh {
        let Some(reads) = set.reads else {
            self.record(name, "stale", false, "it declares no reads, so it reads everything: it runs again");
            return Refresh::Changed;
        };
        let watched: Vec<String> = reads.iter().chain(set.writes.unwrap_or_default()).cloned().collect();
        let short = &commit[..commit.len().min(7)];
        match changed_since(self.project(), commit, &watched) {
            Ok(files) if files.is_empty() => {}
            Ok(files) => {
                self.record(name, "stale", false, &format!("changed since its result ({short}): {}: it runs again", listed(&files)));
                return Refresh::Changed;
            }
            Err(e) => {
                self.record(name, "stale", false, &format!("whether its reads changed since {short} can't be told ({e}): it runs again"));
                return Refresh::Changed;
            }
        }
        if let Some(why) = post() {
            self.record(name, "stale", false, &format!("its reads are unchanged, but its postcondition no longer holds: {why}: it runs again"));
            return Refresh::Unmet;
        }
        let what = if watched.is_empty() { "it reads nothing".to_string() } else { format!("unchanged since {short}: {}", watched.join(", ")) };
        self.record(name, "refreshed", true, &format!("{what}; its postcondition holds"));
        Refresh::Refreshed
    }

    /// Whether atom `name` (its met results of `kinds`) is refreshed instead of run: [`Self::refreshing`], then
    /// [`Self::refresh_check`]. For an atom whose postcondition is its work (a script) or a human's answer, `post` asks
    /// nothing.
    pub(crate) fn refreshed(&self, name: &str, kinds: &[&str], set: ReadSet, post: &dyn Fn() -> Option<String>) -> bool {
        let Some(commit) = set.reads.and_then(|_| self.refreshing(name, kinds)) else { return false };
        self.refresh_check(name, &commit, set, post) == Refresh::Refreshed
    }

    /// A postcondition asked now: the first of `checks` that is unmet, with why; none when all are met. Asked as
    /// conditions: whether an atom refreshes says which way the run goes, not a quality the next attempt holds.
    pub(crate) fn postcondition(&self, checks: &[Evaluator]) -> Option<String> {
        checks.iter().find_map(|c| {
            let e = self.condition(c);
            (!e.met()).then(|| format!("{}: {}", c.name, e.rationale()))
        })
    }
}

/// Changed files as a short list: the first few, and how many more.
fn listed(files: &[String]) -> String {
    const SHOWN: usize = 5;
    let head = files.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
    if files.len() > SHOWN { format!("{head} and {} more", files.len() - SHOWN) } else { head }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A few changed files are listed; more are counted.
    #[test]
    fn changed_files_are_listed_short() {
        let files: Vec<String> = (1..=7).map(|i| format!("f{i}")).collect();
        assert_eq!(listed(&files[..2]), "f1, f2");
        assert_eq!(listed(&files), "f1, f2, f3, f4, f5 and 2 more");
    }
}

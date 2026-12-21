//! Approval atoms (A-28): humans approve a document and write their own decisions into a file no atom writes,
//! so their words survive when a later re-entry regenerates the document. An approval whose inputs didn't
//! change since it was given is refreshed ([`super::refresh`]), not asked again.

use super::flow::Flow;
use super::git::{commit, git};
use super::ReadSet;
use crate::driver::Fatal;

impl Flow {
    /// Asks `question` about `document`; the humans first write any decision of theirs into `decisions` (a
    /// file the driver denies every atom's session). Yes commits what they changed with the approval; no ends
    /// the run. After a re-entry before it, an approval none of whose `inputs` (none: the document) changed since
    /// it was given is refreshed: it stands without asking. Re-entered at it, it asks again.
    pub fn approval(&self, name: &str, document: &str, question: &str, decisions: &str, inputs: &[String])
                    -> Result<(), Fatal> {
        if !self.runs(name)? {
            return Ok(());
        }
        let watched = if inputs.is_empty() { vec![document.to_string()] } else { inputs.to_vec() };
        // its postcondition is the humans' yes, which stands
        if self.refreshed(name, &["approval"], ReadSet { reads: Some(&watched), writes: None }, &|| None) {
            return self.flush();
        }
        // a gate without a document asks its question as it is
        let asked = if document.is_empty() { question.to_string() }
                    else { format!("{question} First write any decision of yours, or what to change, into {decisions}.") };
        if !self.gate_bool(&asked)? {
            self.flush()?;
            return Err(Fatal::Blocked(format!("`{name}`: not approved, the answer to \"{question}\" was no")));
        }
        let question = asked;
        let message = format!("{name} approved");
        if !commit(self.project(), &["."], &message)? {
            git(self.project(), &["commit", "-q", "--allow-empty", "-m", &message])?;
        }
        self.record(name, "approval", true, &question);
        self.flush()
    }
}

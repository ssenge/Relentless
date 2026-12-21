//! A [`Condition`] built in Rust from evaluators: `tests & readability.at_least(80)` (`&` AND, `|` OR, `!` NOT), the same
//! value a workflow file's `until: "tests AND readability >= 80"` reads into. Building one evaluates nothing; the
//! workflow it is in asks its evaluators when it runs.

use std::ops::{BitAnd, BitOr, Not};

use crate::core::model::Evaluator;
use crate::workflow::term::Condition;

/// An evaluator as a condition: it is met.
impl From<Evaluator> for Condition {
    fn from(e: Evaluator) -> Condition {
        Condition(e.name)
    }
}

impl From<&Evaluator> for Condition {
    fn from(e: &Evaluator) -> Condition {
        Condition(e.name.clone())
    }
}

impl Evaluator {
    /// The condition that this evaluator's value is at least `n` (`readability >= 80`).
    pub fn at_least(&self, n: impl Into<f64>) -> Condition {
        Condition(format!("{} >= {}", self.name, n.into()))
    }

    /// The condition that this evaluator's value is at most `n` (`complexity <= 10`).
    pub fn at_most(&self, n: impl Into<f64>) -> Condition {
        Condition(format!("{} <= {}", self.name, n.into()))
    }
}

/// `c` as an operand of AND: in parentheses when it is an OR (AND binds tighter).
fn and_operand(c: &Condition) -> String {
    if c.0.contains(" OR ") { format!("({})", c.0) } else { c.0.clone() }
}

impl<R: Into<Condition>> BitAnd<R> for Condition {
    type Output = Condition;
    fn bitand(self, rhs: R) -> Condition {
        Condition(format!("{} AND {}", and_operand(&self), and_operand(&rhs.into())))
    }
}

impl<R: Into<Condition>> BitOr<R> for Condition {
    type Output = Condition;
    fn bitor(self, rhs: R) -> Condition {
        Condition(format!("{} OR {}", self.0, rhs.into().0))
    }
}

impl Not for Condition {
    type Output = Condition;
    fn not(self) -> Condition {
        if self.0.contains(' ') { Condition(format!("NOT ({})", self.0)) } else { Condition(format!("NOT {}", self.0)) }
    }
}

impl<R: Into<Condition>> BitAnd<R> for Evaluator {
    type Output = Condition;
    fn bitand(self, rhs: R) -> Condition {
        Condition::from(self) & rhs
    }
}

impl<R: Into<Condition>> BitOr<R> for Evaluator {
    type Output = Condition;
    fn bitor(self, rhs: R) -> Condition {
        Condition::from(self) | rhs
    }
}

impl Not for Evaluator {
    type Output = Condition;
    fn not(self) -> Condition {
        !Condition::from(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::Evaluation;

    /// An evaluator by its name alone, for building conditions.
    fn e(name: &str) -> Evaluator {
        Evaluator::native(name, |_| Evaluation::binary(true))
    }

    /// The operators write the condition language, AND binding tighter than OR as in a file.
    #[test]
    fn the_operators_write_the_condition_language() {
        assert_eq!((e("tests") & e("readability").at_least(80)).as_str(), "tests AND readability >= 80");
        assert_eq!((e("a") | e("b") & e("c")).as_str(), "a OR b AND c");
        assert_eq!(((e("a") | e("b")) & e("c")).as_str(), "(a OR b) AND c");
        assert_eq!((!e("stalled")).as_str(), "NOT stalled");
        assert_eq!((!e("cc").at_most(10)).as_str(), "NOT (cc <= 10)");
        assert_eq!(Condition::from(e("evaluators/readability.md")).as_str(), "evaluators/readability.md");
    }
}

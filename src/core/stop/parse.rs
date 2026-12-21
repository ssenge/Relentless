//! Stop-condition parser + value type: consumes tokens and evaluates against the run context.

use super::lex::{accessor, Tok};
use super::{StopContext, Subset};
use anyhow::{bail, Result};

// ---------------- value ----------------

#[derive(Clone, Copy)]
pub(super) enum Val {
    Bool(bool),
    /// A EVALUATOR's `met` bool. Distinct from `Bool` for exactly one reason: it is a TYPE ERROR to
    /// compare it against a number (`coverage >= 80`), because the bool→num coercion below makes
    /// that `1.0 >= 80.0` — silently always false. The coercion itself stays: run-level bools
    /// (`over_budget == 1`) rely on it.
    GoalBool(bool),
    Num(f64),
    /// An evaluator with no usable number: `.value`/`.max` on an evaluator that hasn't run yet, errored, or
    /// emitted no number (`value: None`).
    /// Any comparison against it is **false** — see `parse_cmp`. Deliberately NOT NaN: a NaN
    /// operand hard-bails, and that `Err` is swallowed into `false` by `engine::eval_or_log`, so
    /// NaN here would mean a stop condition that can never be true and never says why.
    Missing,
}
impl Val {
    pub(super) fn as_bool(self) -> bool {
        match self {
            Val::Bool(b) | Val::GoalBool(b) => b,
            Val::Num(n) => n != 0.0,
            Val::Missing => false,
        }
    }
    pub(super) fn as_num(self) -> f64 {
        match self {
            Val::Bool(b) | Val::GoalBool(b) => {
                if b {
                    1.0
                } else {
                    0.0
                }
            }
            Val::Num(n) => n,
            Val::Missing => 0.0, // unreachable: parse_cmp short-circuits Missing to false first
        }
    }
    pub(super) fn is_goal_bool(self) -> bool {
        matches!(self, Val::GoalBool(_))
    }
    /// A boolean result that KEEPS the `GoalBool` tag if an operand carried it. NOT/AND/OR over a
    /// evaluator's `met` bool is still an evaluator bool, so the type check in `parse_cmp` must still fire:
    /// otherwise `NOT coverage >= 80` — the most natural way to write "coverage is below 80" —
    /// slips past `validate` and is silently always false, while `(coverage) >= 80` is caught.
    /// Same rule, every shape.
    pub(super) fn boolean(b: bool, from_goal: bool) -> Val {
        if from_goal {
            Val::GoalBool(b)
        } else {
            Val::Bool(b)
        }
    }
}

// ---------------- parser ----------------

pub(super) struct Parser<'a> {
    pub(super) tokens: &'a [Tok],
    pub(super) pos: usize,
    pub(super) ctx: &'a StopContext<'a>,
    /// set by the last `count_met(<group>)` / `count_regressed(<group>)` resolved: the spelling and
    /// the group's size, so `parse_cmp` can refuse a threshold the group can never reach.
    pub(super) last_count: Option<(String, f64)>,
}

impl<'a> Parser<'a> {
    pub(super) fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos)
    }
    pub(super) fn next(&mut self) -> Option<&Tok> {
        let t = self.tokens.get(self.pos);
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    pub(super) fn parse_expr(&mut self) -> Result<Val> {
        self.parse_or()
    }

    pub(super) fn parse_or(&mut self) -> Result<Val> {
        let mut left = self.parse_and()?;
        while matches!(self.peek(), Some(Tok::Or)) {
            self.pos += 1;
            let right = self.parse_and()?;
            left = Val::boolean(left.as_bool() || right.as_bool(), left.is_goal_bool() || right.is_goal_bool());
        }
        Ok(left)
    }

    pub(super) fn parse_and(&mut self) -> Result<Val> {
        let mut left = self.parse_cmp()?;
        while matches!(self.peek(), Some(Tok::And)) {
            self.pos += 1;
            let right = self.parse_cmp()?;
            left = Val::boolean(left.as_bool() && right.as_bool(), left.is_goal_bool() || right.is_goal_bool());
        }
        Ok(left)
    }

    pub(super) fn parse_cmp(&mut self) -> Result<Val> {
        let start = self.pos;
        self.last_count = None;
        let left = self.operand()?;
        let left_count = self.last_count.take();
        let left_literal = self.pos == start + 1 && matches!(self.tokens.get(start), Some(Tok::Num(_)));
        if let Some(Tok::Op(op)) = self.peek().cloned() {
            self.pos += 1;
            let right_literal = matches!(self.peek(), Some(Tok::Num(_)));
            let right = self.operand()?;
            let right_count = self.last_count.take();
            // k > n: a group threshold no outcome can reach is a typo, and a `until` built on it
            // would run to its ceiling. Only a LITERAL is checked — a run term like `budget_total`
            // reads infinity at startup and would be refused for no reason.
            match (left_count, right_count) {
                (Some((what, n)), None) if right_literal => unreachable_count(&what, n, &op, right.as_num(), false)?,
                (None, Some((what, n))) if left_literal => unreachable_count(&what, n, &op, left.as_num(), true)?,
                _ => {}
            }
            // THE TYPE CHECK. A bare evaluator name is a `met` BOOL, and a bool has no ordering against
            // a number: `coverage >= 80` coerces met→1.0 and is silently ALWAYS FALSE. `validate`
            // runs this at config load, so it is a startup error, not a run that never finishes.
            if matches!(left, Val::GoalBool(_)) || matches!(right, Val::GoalBool(_)) {
                bail!("`NOT <evaluator>` is a bool — comparing it to a number is always false: compare the evaluator itself \
                       (`readability >= 80` reads its value)");
            }
            // An evaluator with no usable number (never ran, or errored) makes the comparison FALSE.
            // `any_evaluator_error` is what surfaces the error case — this must not error, because an
            // Err is swallowed into `false` upstream and would look identical while hiding why.
            if matches!(left, Val::Missing) || matches!(right, Val::Missing) {
                return Ok(Val::Bool(false));
            }
            let (l, r) = (left.as_num(), right.as_num());
            // A NaN operand makes EVERY comparison meaningless (and `!=` would return
            // true, silently inverting a guard). Fail loud rather than mislead — a
            // evaluator that emits a NaN value should surface as an error, not flip the loop.
            if l.is_nan() || r.is_nan() {
                bail!("comparison with NaN in stop condition (an evaluator likely emitted a non-finite value)");
            }
            let res = match op.as_str() {
                "==" => l == r,
                "!=" => l != r,
                ">=" => l >= r,
                "<=" => l <= r,
                ">" => l > r,
                "<" => l < r,
                _ => bail!("unknown operator `{op}`"),
            };
            return Ok(Val::Bool(res));
        }
        Ok(left)
    }

    /// One side of a comparison: an evaluator's name there is the VALUE it gave (`readability >= 80`), anything else an
    /// atom as everywhere.
    fn operand(&mut self) -> Result<Val> {
        let compared = matches!(self.tokens.get(self.pos + 1), Some(Tok::Op(_)))
            || (self.pos > 0 && matches!(self.tokens.get(self.pos - 1), Some(Tok::Op(_))));
        if let (true, Some(Tok::Ident(name))) = (compared, self.peek().cloned()) {
            if accessor(&name).is_none() && !matches!(self.tokens.get(self.pos + 1), Some(Tok::LParen)) && self.ctx.evaluator(&name).is_some() {
                self.pos += 1;
                return Ok(self.number(&name, "value"));
            }
        }
        self.parse_atom()
    }

    pub(super) fn parse_atom(&mut self) -> Result<Val> {
        match self.next().cloned() {
            Some(Tok::Num(n)) => Ok(Val::Num(n)),
            // NOT preserves the GoalBool tag: `NOT coverage` is still an evaluator's bool, so
            // `NOT coverage >= 80` is still the always-false compare parse_cmp rejects.
            Some(Tok::Not) => {
                let v = self.parse_atom()?;
                Ok(Val::boolean(!v.as_bool(), v.is_goal_bool()))
            }
            Some(Tok::LParen) => {
                let v = self.parse_expr()?;
                match self.next() {
                    Some(Tok::RParen) => Ok(v),
                    _ => bail!("expected `)`"),
                }
            }
            Some(Tok::Ident(name)) => self.resolve_ident(&name),
            other => bail!("unexpected token in stop condition: {:?}", other),
        }
    }

    /// The optional `(subset)` after an identifier: `invariants`, or a configured group. `None` for
    /// no parentheses at all.
    fn parse_subset(&mut self, name: &str) -> Result<Option<(String, Subset<'a>)>> {
        if !matches!(self.peek(), Some(Tok::LParen)) {
            return Ok(None);
        }
        self.pos += 1;
        let groups = self.ctx.groups;
        let subset = match self.next().cloned() {
            Some(Tok::Ident(s)) if s == "invariants" => (s, Subset::Invariants),
            Some(Tok::Ident(s)) => match groups.members(&s) {
                Some(m) => (s, Subset::Group(m)),
                None => {
                    let defined = groups.names();
                    let hint = if defined.is_empty() { "none — define one under `sequence.groups`".to_string() } else { defined.join(", ") };
                    bail!("unknown group `{s}` in `{name}({s})` — a subset is `invariants` or a group; defined groups: {hint}")
                }
            },
            other => bail!("an aggregate subset is `invariants` or a group name, got {:?}", other),
        };
        match self.next() {
            Some(Tok::RParen) => Ok(Some(subset)),
            _ => bail!("expected `)` after aggregate subset"),
        }
    }

    /// Resolve an identifier to a value: a goal id, a dotted accessor on one (`coverage.value`),
    /// or an aggregate (optionally over an `(invariants)` or `(<group>)` subset).
    pub(super) fn resolve_ident(&mut self, name: &str) -> Result<Val> {
        let subset = self.parse_subset(name)?;

        // A subset is only meaningful on an aggregate. Reject it on anything else rather than
        // silently ignoring it — a silent "accepted but ignored" subset is a real footgun in a
        // user's workflow file.
        if let Some((s, sub)) = &subset {
            if !matches!(name, "all_goals" | "count_met" | "count_regressed" | "total" | "met_fraction" | "any_regressed") {
                bail!("`{name}` does not take a subset — `({s})` belongs on an aggregate (count_met, total, met_fraction, all_goals, any_regressed, count_regressed)");
            }
            if let (Subset::Group(m), "count_met" | "count_regressed") = (sub, name) {
                self.last_count = Some((format!("{name}({s})"), m.len() as f64));
            }
        }
        let scope = subset.map_or(Subset::Dod, |(_, s)| s);

        // Dotted accessor: the ONLY way to read the number an evaluator emitted. (The bare name is its
        // `met` bool — see `Val::GoalBool`.)
        if let Some((base, field)) = accessor(name) {
            return self.resolve_accessor(base, field);
        }

        let c = self.ctx;
        let v = match name {
            "all_goals" => Val::Bool(c.total(scope) > 0.0 && c.count_met(scope) == c.total(scope)),
            "count_met" => Val::Num(c.count_met(scope)),
            "count_regressed" => Val::Num(c.count_regressed(scope)),
            "total" => Val::Num(c.total(scope)),
            "met_fraction" => {
                let t = c.total(scope);
                Val::Num(if t == 0.0 { 0.0 } else { c.count_met(scope) / t })
            }
            "any_regressed" => Val::Bool(c.count_regressed(scope) > 0.0),
            // ── run-level ceiling guards ──────────────────────────────────────────────
            // Each ceiling has ONE user-facing predicate: over_budget (tokens),
            // over_cost (dollars), over_iterations (sessions). Same `over_<noun>` shape;
            // that trio is all a user needs to memorize. The raw counters below back them
            // and stay available for custom comparisons (e.g. `cost_spent > 3.5`).
            "tokens_spent" => Val::Num(c.tokens_spent as f64),
            "budget_total" => Val::Num(c.budget_total.map(|t| t as f64).unwrap_or(f64::INFINITY)),
            // THREE clock terms, all in SECONDS (`internal/HUMAN_LOOP.md` §7.4). All three exist
            // because the grammar has comparisons but NO arithmetic: `wall_time - human_wait_time
            // >= 28800` is not expressible, so the difference has to be its own term.
            //   wall_time        a DEADLINE — a sleeping human counts against it
            //   work_time        an EFFORT ceiling — a slow human costs the run nothing, and
            //                    neither does waiting out an agent's rate limit (A-18.5)
            "wall_time" => Val::Num(c.wall_secs),
            "human_wait_time" => Val::Num(c.human_wait_secs),
            "work_time" => Val::Num((c.wall_secs - c.human_wait_secs - c.rate_limit_wait_secs).max(0.0)),
            "over_budget" => Val::Bool(match c.budget_total {
                Some(t) => c.tokens_spent > t,
                None => false, // no budget set => never over
            }),
            // dollar-cost ceiling (#2). Claude prices each session; we sum total_cost_usd.
            "cost_spent" => Val::Num(c.cost_spent),
            "cost_limit" => Val::Num(c.cost_limit.unwrap_or(f64::INFINITY)),
            "over_cost" => Val::Bool(match c.cost_limit {
                Some(t) => c.cost_spent > t,
                None => false, // no cost cap set => never over
            }),
            // iteration ceiling: trips once sessions reach the max_sessions cap. `>=`
            // (not `>`) mirrors the loop's own `session >= max_sessions` stop check, so
            // `halt_when: ... OR over_iterations` and the hard cap fire on the same session.
            "iterations" => Val::Num(c.sessions_done as f64),
            "max_iterations" => Val::Num(c.max_sessions.map(|t| t as f64).unwrap_or(f64::INFINITY)),
            "over_iterations" => Val::Bool(match c.max_sessions {
                Some(t) => t > 0 && c.sessions_done >= t,
                None => false, // no cap (0/unset) => never over
            }),
            // "any evaluator that RAN this atom returned error". No evaluator ran => false: a skipped
            // atom reports no errors because there were none to have, not because it forgot.
            "any_evaluator_error" => Val::Bool(!c.evaluator_errors.is_empty()),
            // ── the attempt's own history (`core::ratchet`) ─────────────────────────────────────
            // Process-internal, like `over_iterations`: computed from what the ATTEMPT decided, in the
            // loop's memory — never read back from a file the worker can reach. So they are
            // unfakeable on every tier and may sit in `abort_if`. No attempt (a validate-only context)
            // reads as a run that has attempted nothing yet.
            "rollbacks" => Val::Num(c.attempt.map_or(0, |g| g.state.rollbacks) as f64),
            "consecutive_rollbacks" => Val::Num(c.attempt.map_or(0, |g| g.state.consecutive_rollbacks) as f64),
            "no_improvements" => Val::Num(c.attempt.map_or(0, |g| g.state.no_improvements) as f64),
            "consecutive_no_improvements" => Val::Num(c.attempt.map_or(0, |g| g.state.consecutive_no_improvements) as f64),
            "no_changes" => Val::Num(c.attempt.map_or(0, |g| g.state.no_changes) as f64),
            "consecutive_no_changes" => Val::Num(c.attempt.map_or(0, |g| g.state.consecutive_no_changes) as f64),
            "oscillating" => Val::Bool(c.attempt.is_some_and(|g| g.oscillating())),
            "ratchet_regressed" => Val::Bool(c.attempt.is_some_and(|g| g.state.ratchet_regressed())),
            // otherwise: an evaluator name -> its met bool. GoalBool, not Bool: comparing it to a number
            // is a type error (`coverage >= 80`), while `over_budget == 1` stays legal.
            other => match c.evaluator_met(other) {
                Some(b) => Val::GoalBool(b),
                None => bail!("unknown evaluator `{other}` in condition (and no aggregate of that name)"),
            },
        };
        Ok(v)
    }

    /// `evaluator.value` / `evaluator.max` — the NUMBER the evaluator emitted, not its `met` bool.
    pub(super) fn resolve_accessor(&self, base: &str, field: &str) -> Result<Val> {
        // The attempt's numbers are TERMS, not evaluators, so they have no accessor. Refused with the
        // spelling that works rather than aliased: one way to write each thing.
        if matches!(
            base,
            "rollbacks" | "consecutive_rollbacks" | "no_improvements" | "consecutive_no_improvements" | "no_changes"
                | "consecutive_no_changes"
        ) {
            bail!("`{base}` is a built-in number, not an evaluator — compare it directly: `{base} >= 2`, not `{base}.{field}`");
        }
        if self.ctx.evaluator(base).is_none() {
            bail!("unknown evaluator `{base}` in condition (in `{base}.{field}`)");
        }
        // `.ref` is the RATCHET's reference, not something the evaluator emitted — so it is answered by
        // the attempt, and only for an evaluator that has a ratchet.
        if field == "ref" {
            return match self.ctx.attempt.filter(|g| g.is_ratcheted(base)) {
                Some(g) => Ok(g.state.reference(base).map_or(Val::Missing, Val::Num)),
                None => bail!("`{base}.ref` reads a ratchet reference, but `{base}` has no ratchet — add it under `sequence.ratchet`"),
            };
        }
        // The FIELD NAME is checked before the evaluation is read, and that order is load-bearing: at
        // `validate` time no evaluator has run, so a bad accessor would otherwise short-circuit to
        // `Missing` and sail through startup.
        match field {
            "max" => {}
            "value" => bail!("`{base}.value`: an evaluator's value is its name compared to a number — `{base} >= 80`"),
            // `.target` is NOT an accessor, deliberately: an evaluator's target is presentational (it
            // draws the progress bar). A threshold has ONE owner — the condition. Two would
            // silently disagree, and the loop would obey the one you weren't reading.
            "target" => bail!(
                "`{base}.target` is not readable — an evaluator's `target` is presentational only. \
                 Put the threshold in the condition itself: `{base} >= <n>`"
            ),
            other => bail!("unknown accessor `{base}.{other}` — an evaluator exposes `.max` (and `.ref` when ratcheted); its value is its name compared to a number"),
        }

        // No evaluation yet, the evaluator ERRORED, or it emitted no number => no usable number. `Missing`
        // makes the comparison false; `any_evaluator_error` is what tells you the evaluator blew up. A real
        // `Some(0.0)` is a MEASURED zero and stays a `Num`, so `coverage.value == 0` reads true and
        // is finally distinct from an absent number — the ceiling the old ponytail note flagged is
        // lifted now that `Evaluation.value`/`max` are `Option<f64>` (§5.2).
        Ok(self.number(base, field))
    }

    /// The number `field` (`value` or `max`) the evaluator `base` gave: `Missing` when it gave none, errored or has not run.
    fn number(&self, base: &str, field: &str) -> Val {
        match self.ctx.evaluator(base).and_then(|g| g.last_evaluation.as_ref()) {
            Some(v) if v.error.is_none() => match if field == "value" { v.value } else { v.max } {
                Some(n) => Val::Num(n),
                None => Val::Missing,
            },
            _ => Val::Missing,
        }
    }
}

/// Refuse a count over a group compared to a literal it can never reach: `count_met(q) >= 3` on a
/// two-member group. `flipped` = the literal is on the LEFT (`3 <= count_met(q)`).
fn unreachable_count(what: &str, n: f64, op: &str, k: f64, flipped: bool) -> Result<()> {
    // normalise to `count OP k`.
    let op = match (flipped, op) {
        (false, o) => o,
        (true, "<=") => ">=",
        (true, "<") => ">",
        (true, ">=") => "<=",
        (true, ">") => "<",
        (true, o) => o,
    };
    let never = match op {
        ">=" | "==" => k > n,
        ">" => k >= n,
        _ => false,
    };
    if never {
        bail!("`{what} {op} {k}` can never hold — the group has only {n} member(s). Lower the threshold or add members");
    }
    Ok(())
}

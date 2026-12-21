//! SAMPLE — every human-in-the-loop feature in one program.
//!
//! ✅ **THIS COMPILES** (`cargo build --example gate`): every call below is the real one. It is not meant to be RUN
//! as-is — it names evaluator files and a project that do not exist here.
//!
//! WHAT IT DEMONSTRATES — the cases of a human in the loop, on ONE word, `gate`:
//!   decide      `gate(q).choose(&options)?`  — which store, when the agent may not pick
//!   provide     `gate(q).input()?`           — a value only a human has, checked by an evaluator
//!   secret      `gate(q).run()?`             — NEVER `input`: the human places it, an evaluator confirms
//!   act         `gate(q).run()?`             — a real-world change, verified against the WORLD in a loop
//!   take over   `gate(q).run()?`             — after the agent's rounds are spent; what it did was kept already
//!   authorize   `gate(q).run()?`             — the prod deploy: met on "yes", a "no" ends the program
//!   intervene   (nothing)                    — `rlt send inject|budget|pause|stop`
//!   + `block(reason).run()`: end the run blocked, with the reason; `rlt.ask(..)`: page a human, keep running.
//!
//! NARRATIVE: ship a billing service to production. Half the work is code; the other half is a human with a credit
//! card, a DNS console and an opinion.

use relentless::prelude::*;

#[relentless::main]
fn main() -> Outcome {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".to_string());
    // `work_time` (wall time minus the human's waiting) is the ceiling a program with gates wants: a question asked at
    // 23:00 and answered at 08:00 costs it nothing. Seconds, both.
    let rlt = Relentless::open_with(dir, Opts { resume: false })?
        .limits(Limits { tokens: Some(40_000_000), cost: None, sessions: Some(400), wall_time: Some(7.0 * 24.0 * 3600.0),
                         work_time: Some(8.0 * 3600.0) })
        .on_regression(OnRegression::Annotate)
        .enter();
    drive(&rlt)
}

/// An atom that builds: sandboxed, its tests and evaluators read-only.
fn build(name: &str, prompt: &str) -> Workflow {
    task(prompt).id(name).isolation(Isolation::Sandbox).readonly(["tests/", "rlt/evaluators/"])
}

fn drive(rlt: &Relentless) -> Outcome {
    let migrate = build("migrate", "Write and run the schema migration. Commit when green.");
    let implement = build("implement", "Implement charge + refund against the spec. Commit when green.");
    let deploy = task("Run ./deploy.sh against the configured environment. Do NOT change infra by hand.").id("deploy");
    // by name: rlt/evaluators/<name>.sh. ⚠ `progressing` is met when GOOD: a met evaluator that turns unmet is a
    // regression, so a met-when-bad detector (`stalled`) is negated before a program uses it.
    let (tests, lint, migrated, progressing) = (evaluator("tests_pass"), evaluator("lint_clean"), evaluator("migrated"),
                                                evaluator("progressing"));
    let (dsn_ok, key_ok, dns_ok) = (evaluator("dsn_reachable"), evaluator("stripe_key"), evaluator("dns_resolves"));

    rlt.info("starting the billing-service run — expect ~6 questions");

    // DECIDE: a closed answer set, the answer validated against it by `rlt answer`
    let stores = ["postgres-rds", "postgres-neon", "sqlite-litefs"];
    let store = stores[gate("Which store for billing? (it outlives this run)").choose(&stores)?];
    build("scaffold", &format!("Scaffold the billing service against rlt/state/wiki/spec.md. Target store: {store}.")).run()?;

    // PROVIDE: an open answer, so an evaluator checks it, and the question says why the last one failed
    let mut why = String::new();
    let dsn = loop {
        let answer = gate(&format!("{why}Which {store} instance is PROD? (host:port/db, reachable from this machine)")).input()?;
        std::env::set_var("BILLING_DSN", &answer);   // the evaluator reads it from the environment
        if dsn_ok.met()? {
            break answer;
        }
        why = format!("`{answer}` did not answer. ");
    };

    // SECRET: the human places it; the answer carries nothing, the evaluator confirms it is there
    while !key_ok.met()? {
        gate("Put STRIPE_KEY (live mode) in this run's environment or ~/.billing.env. Done?").run()?;
    }

    // ACT: a change in the world, checked in the world
    while !dns_ok.met()? {
        gate("Create the A record billing.prod → the LB, and open :443. Done?").run()?;
    }

    // TAKE OVER: three rounds of the agent, then a human; each round was an attempt of its own, so what it did is kept
    if let Err(Fatal::Unmet(_)) = migrate.until(evaluator("migrated")).max(3).run() {
        while !migrated.met()? {
            gate("3 rounds, migration still red. Take it over and confirm when done?").run()?;
        }
    }

    // the build, paging a human (without stopping) when it stops moving
    let cycle = rlt.pos("implement", 20);
    for c in 1..=20 {
        cycle.update(c);
        rlt.check_limits()?;
        implement.run()?;
        if tests.met()? && lint.met()? {
            break;
        }
        if !progressing.met()? {
            rlt.ask("implementation has not moved in 3 cycles — a different approach worth trying?");
        }
    }
    for ask in rlt.open_asks() {
        rlt.info(&format!("the worker is waiting on [{}] {}", ask.id, ask.question));
    }

    // AUTHORIZE: met on "yes"; a "no" ends the program, not met, with the work landed and nothing shipped
    gate(&format!("Deploy billing to PROD? store={store}, dsn={dsn}, tests green, DNS live.")).run()?;
    deploy.run()?;
    if tests.met()? && evaluator("smoke_prod").met()? {
        return gate("Prod smoke is green. Sign off on the release?").run();
    }
    block("prod smoke did not pass — the release is staged, not live").run()
}

// ─────────────────────────────────────────────────────────────────────────────────────────────
// THE HiL SURFACE, ENTIRE
//
//   gate(q).run()            -> Outcome            met on "yes"; blocks until answered
//   gate(q).choose(&opts)    -> Outcome<usize>     blocks; closed answer set, validated by `rlt answer`
//   gate(q).input()          -> Outcome<String>    blocks; open set — pair it with an evaluator
//   block(reason).run()      -> Outcome            ends the run blocked (exit 3), the reason in its report
//
//   Limits { .., wall_time, work_time }   SECONDS. `work_time` excludes human wait — the thing that makes an
//                                         indefinite block survivable.
//   rlt.ask(msg) / info(msg) / log(msg)   the non-blocking levels. STILL THE DEFAULT.
//   rlt answer <id> <value>               how a human replies, from anywhere that has a shell
//
// FOUR RULES, AND THEY ARE THE WHOLE DESIGN
//   1. A human's answer unblocks the work; an EVALUATOR still owns the EVALUATION. Every case above that claims
//      something about the world is checked, not trusted.
//   2. An answer may NAME a secret, never CONTAIN one.
//   3. Every atom is an attempt of its own: what the agent did is kept before a human touches the tree.
//   4. Only a program's author may open a gate. Not the worker. That asymmetry is the only thing standing between this
//      feature and the interactive agent rlt exists to replace.
// ─────────────────────────────────────────────────────────────────────────────────────────────

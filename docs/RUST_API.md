# The Rust driver API

Relentless is Rust. A workflow is a Rust program on the engine's calls — `rlt.run(&atom)` (an agent's session),
`rlt.evaluate(&evaluator)` (an `Evaluation`), `rlt.attempt()` (keep or roll back), `rlt.gate_bool/gate_choose/gate_input`
(a human's decision), [forks](#forks-parallel-work) — and the [`relentless::workflow`](#workflow-building-blocks-relentlessworkflow)
blocks, with any control flow: a branch that depends on an evaluator's number, the best of several tries, an escalation of tries whose
bound changes with what it learned, cycles, a loop that asks an expensive evaluator only when three cheap ones already passed.
That is the general case, and this page is its reference: written in **direct style** (`a()?; b()?;`, `if`, `while`, `?`).

The algebra of a workflow file is there in Rust too, as an option: a [term](#terms-the-algebra-in-rust) built with
`relentless::algebra` (`seq`, `until`, `when`, `choice`, `attempt`, `par`, `each`, `>>`, `|`) and run by
`rlt.run_workflow(&term)` on the same calls.

A YAML workflow file says it as data, in one form whose `workflow:` is a term of atoms and combinators
([WORKFLOW_FILES.md](WORKFLOW_FILES.md)); rlt lowers it onto this engine: the **loop shape** (one job, repeated until
verified) and the **process shape** (phases of atoms, gates, lists, choices). `rlt.run()` dispatches through the
identical primitive a loop's walk does, and every atom of a process is a call of a `relentless::workflow` block — one
execution model. A program adds `if`, `for`, `?` and the borrow checker, and is compiled
into a binary of its own.

---

## The two shapes a workflow file runs as

The **loop shape** is a top-level `until` over a `seq` of atoms, with bounded repetition:

```yaml
workflow:
  until: tests_pass AND lint_clean
  do:
    seq:
      - { until: survey_good.value >= 85, max: 3, do: survey }
      - implement
      - { until: tests_pass AND lint_clean, max: 8, do: fix }
```

That is a real loop with real convergence conditions, and it needs no program: `rlt run <file>` runs it
([The loop shape](WORKFLOW_FILES.md#the-loop-shape)). `examples/workflow.yaml` is a heavily-commented reference.

The **process shape** is a `seq` of phases of atoms, each a script, an agent's work verified by its postcondition and a
critic, a human's gate, a loop over a list or an exam: `rlt run <file> <project>` runs it
([The process shape](WORKFLOW_FILES.md#the-process-shape)). It composes the
blocks of [`relentless::workflow`](#workflow-building-blocks-relentlessworkflow); the YAML has no logic of its own.

## What takes a program

Four things the loop shape cannot express, each of which is a `for`/`if` in Rust:

| you want | the loop shape | Rust |
|---|---|---|
| skip an atom based on an evaluation | ✗ — a lap runs every entry (there is no `if:`) | `if rlt.evaluate(&x).met() { continue }` |
| **not run** an expensive evaluator unless cheap ones pass | ✗ — every run-set evaluator runs after every verified atom | `rlt.evaluate(&cheap).met() && rlt.evaluate(&slow).met()` |
| a bound that changes with what the run learned | ✗ — `max:` is a literal | any expression |
| state that changes *within* a cycle | ✗ — evaluation rows land per attempt | a local variable |

The second row is the one that costs money. A 40-minute load test in a loop's run-set executes after
**every** verified atom; in a driver, `&&` short-circuits and it runs only where it matters.

---

## The surface

`Relentless::open(dir)`, then a self-consuming builder chain, then ordinary Rust.

```rust
use relentless::driver::{Relentless, Evaluator, Limits, OnRegression, Atom, Evaluation};

fn main() -> Result<(), relentless::driver::Fatal> {
    let rlt = Relentless::open(".")?
        // SECONDS. `work_time` excludes time blocked on a human — see "Asking a human" below.
        .limits(Limits { tokens: Some(40_000_000), cost: None, sessions: Some(300),
                         wall_time: Some(10.0 * 3600.0), work_time: None })
        .on_regression(OnRegression::Rollback);

    let implement = Atom::new("implement").prompt("Make the failing tests pass.");
    let tests     = Evaluator::script("tests_pass", "rlt/evaluators/tests.sh");
    let slow      = Evaluator::script("load_ok", "rlt/evaluators/loadtest.sh").timeout(45 * 60);

    let cycle = rlt.pos("cycle", 20);          // the breadcrumb readers render
    for c in 1..=20 {
        cycle.update(c);
        rlt.check_limits()?;                   // ceilings are OPT-IN — this is where they fire

        rlt.run(&implement)?;                 // stages work on a session branch; nothing merged
        if !(rlt.evaluate(&tests).met() && rlt.evaluate(&slow).met()) {
            continue;                          // `&&` IS the cost gate: `slow` never runs when red
        }
        rlt.attempt()?;                           // close the span: merge it, or apply on_regression
    }
    Ok(())
}
```

| call | what it does |
|---|---|
| `Relentless::open(dir)` | opens the project; normalises git; **boots lazily** — nothing is published until real work happens |
| `.limits()` `.on_regression()` `.ratchet()` `.merge_requires_improvement()` `.instructions()` | the builder chain (self-consuming; build evaluators *above* it) |
| `.user_settings(bool)` | whether workers load the operator's own agent settings (plugins, MCP servers, hooks, personal instructions). On by default; off, Claude workers start with `--setting-sources project,local`, and an agent that can't leave them out says so |
| `.user_env(false \| true \| [keys])` | which keys of the operator's settings `env` block (`$CLAUDE_CONFIG_DIR/settings.json`, else `~/.claude/settings.json`) every Claude worker and one-shot call gets as environment variables without the rest of those settings: none (default), every key, or the named ones. A variable rlt's own environment has wins; `RLT_*` keys are never taken; string values only; only names are logged. Process-wide like `RLT_MODELS`. Other agents: no-op |
| `.reachable(&atom)` | one tiny call with the atom's agent and model, its settings and `user_env` as the run has them, before the run starts: `Ok` with what answered, or an error naming the agent's cause (and, for an authentication error where the operator's settings hold `ANTHROPIC_*` keys the run does not pass, the setting that passes them). A process calls it before its first atom (`preflight: false` skips it) |
| `.system_prompt(text)` | text every worker's agent adds to its system prompt, for a rule that must hold for the whole session rather than the first turn (A-34). Claude: `--append-system-prompt`; an agent that can't take it runs without it and says so |
| `.vars([(name, value), ..])` | the workflow's variables: `{{ name }}` in every atom's prompt **file** (the role prompt's too) and every rubric evaluator's rubric (its `inputs:` frontmatter too) is filled in where rlt reads it; a name the map lacks fails that atom or evaluator. Inline prompts a driver builds aren't templates (they may carry a project's own `{{ … }}`; code has `format!`), and other `{{` (no plain name inside) stays as it is. `relentless::prelude::render(text, &vars)` renders a file of the driver's own (its config) the same way |
| `.memory(bool)` | the run's default for `Atom::memory`: whether sessions keep rlt's working memory (forward state, wiki, memory log, summary). On by default; an atom's own setting wins |
| `.evaluator_agent(Agent::Codex)` `.evaluator_model(m)` `.evaluator_timeout(secs)` | the ruler — a workflow file's role `ruler` and its `evaluator.timeout` ([Roles](WORKFLOW_FILES.md#roles)). `Agent::Custom` is refused when the run boots: the ruler is resolved by name |
| `.context(path, name)` `.network(Network::Allow(..))` `.image()` `.evaluator_image()` `.pass_env([..])` `.credentials([..])` | the run's confinement: read-only context dirs, the egress allow-list, the container images and what crosses into a container — a loop's `context:` / `isolation_policy:` / `image:` / `evaluator.image` ([WORKFLOW_FILES](WORKFLOW_FILES.md#network-egress--isolation_policynetwork)) |
| `rlt.run(&s)` | run one session. Commits on a session branch — **stages**, never merges |
| `rlt.evaluate(&j)` | this atom's evaluation, running it if not yet asked. **Memoized until the next `run()` or attempt** |
| `rlt.group(&g)` | every member of a `Group`'s evaluation, through `evaluate()`'s memoized cache — count over it: `.at_least(2)`, `.all()`, `.any()` |
| `rlt.attempt()` | close the span: merge everything staged since the last attempt, or discard it per policy |
| `rlt.rollback()` | close the span by discarding it, whatever the evaluators say (a try whose own condition failed); counts as a rollback |
| `rlt.run_workflow(&term)` | run a [term](#terms-the-algebra-in-rust): whether it is met, or the `Err` that ended it |
| `.evaluators([..])` `.atoms([(name, term), ..])` | what a term's names resolve to: evaluators by name (else `rlt/evaluators/<name>.{sh,md}`), terms by name |
| `rlt.attempt_state()` | the attempt's own history: ratchet references, `rollbacks`, `consecutive_rollbacks`, `no_improvements`, `consecutive_no_improvements`, `no_changes`, `consecutive_no_changes`, `oscillating(k)` |
| `rlt.check_limits()` | enforce ceilings, drain the operator bus, honour Ctrl-C |
| `rlt.pos(label, max)` | an RAII breadcrumb — `cycle 3/20 › attempt 2/3` — published to `state.json` |
| `rlt.ask()` `rlt.info()` `rlt.log()` | the three notification levels — non-blocking, and still the default |
| `rlt.gate_bool(q)` `gate_choose(q,&[..])` `gate_input(q)` | **ask a human and get the value back.** BLOCKS until answered |
| `rlt.open_asks()` | the asks a human still owes an answer to — including ones the WORKER opened |
| `rlt.block(q)` | the old doorbell: waits for `rlt send resume`, returns nothing. Prefer `gate_bool` |
| `rlt.finish(outcome)` `rlt.finish_with(outcome, reason)` | end the run explicitly (else dropping `Relentless` records `GoalsMet`). `finish_with(RunOutcome::Halt, "rollbacks >= 2")` names the stop condition the driver saw fire, worded as `rlt run` words a fired `abort_if` term: report `stop_reason` `ABORT: rollbacks >= 2`, run-ledger end reason `abort:rollbacks >= 2` |

An atom's task can live in a file: `Atom::new("implement").prompt_file("prompts/implement.md")` (relative
to `rlt/`, or absolute) is read at every session start and hashed into `rlt/private/prompts.jsonl`,
exactly like a loop's `prompt_file:`. `.prompt()` and `.prompt_file()` replace each other — a derived
atom overrides its template's choice — and `rlt.run()` refuses an atom carrying both, or naming a
file it cannot read.

The role works the same way: `.role_prompt(text)` / `.role_prompt_file("roles/tester.md")` are a loop's
per-atom `role_prompt:` / `role_prompt_file:`, replace each other, and — set either — replace the run's
defaults for that atom; an atom that sets neither runs with the defaults.

An atom that runs once and hands its result on in its own files can drop rlt's working memory:
`Atom::new("check").memory(false)`. Its brief then names no `STATE.md`, wiki or memory log, and no memory
fold or summary runs after it. Memory stays on for atoms that loop, where one session advises the next.

`.retry(Retry { attempts: 5, ..Retry::default() })`, `.no_retry()` and `.timeout(Duration::from_secs(2700))` set how a session that
failed for no fault of the work (an overload, a dropped connection, a crash, a hang) is tried again; a retry is one
ledger record with `attempts`, not a session ([WORKFLOW_FILES.md](WORKFLOW_FILES.md#retries-and-timeouts)). `rlt.min_free_disk(Floor::Bytes(…))`
sets the free-disk floor the run stops below (default 10 GB, `Floor::Off` for none).

`.tools(["Bash", "Read", "Edit", "Write"])` limits a worker to these tools of its agent, by the agent's own
names; its MCP servers' tools come on top. A session then starts with only those tools' descriptions in its
context. Claude: `--tools`; an agent that can't limit its tools runs with all of them and the atom says so.

An atom can start from an earlier atom's agent session instead of a fresh context:
`rlt.run(&review.create("fix").resume(&done.agent_session.unwrap()))` continues it, `.fork(&s)` branches
off it and leaves it as it was, so several atoms can start from one session and a rerun starts from the
same context. `AtomOutcome::agent_session` is the handle (the agent and its session id). Only the agent that
ran the session can continue it; on another agent, a backend without resume (or fork: only Claude has it),
or a session the agent no longer has, the atom says so and starts fresh. The context is a cache, never the
record: an atom must still pass started fresh. Not to be confused with resuming a crashed run, below.
`.news(text)` names what is new for this attempt (also written into its brief): a session that continues its
own gets it in its opening message after the pointer to the brief (cut at 4000 characters), since it takes
the rest of the brief for known; a fresh or forked session gets the pointer alone.

### Evaluators

Three kinds, one type:

```rust
Evaluator::script("tests_pass", "rlt/evaluators/tests.sh")     // any executable; evaluation JSON on stdout
Evaluator::rubric("spec_sound", "rlt/evaluators/spec.md")      // the .md IS the prompt; graded by the ruler
Evaluator::rubric("review", "rlt/evaluators/review.md")       // …asking its OWN agent, model and effort,
    .agent(Agent::Codex).model("gpt-5").effort(Effort::Low) // not the run's ruler (a reviewer ≠ the worker)
Evaluator::native("p99_ok", |c| {                          // a Rust closure over a EvaluatorCtx
    let ms = std::fs::read_to_string(c.scratch().join("bench.json"))
        .ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v["p99_ms"].as_f64()).unwrap_or(f64::MAX);
    Evaluation::binary(ms <= 5.0).with_value(ms).with_rationale(format!("p99 {ms}ms"))
})
```

⛔ `EvaluatorCtx` offers **no clock, no randomness, no network and no environment** — deliberately. A
evaluator that reads the wall clock returns a different evaluation on replay, and resume would silently
diverge from the run it claims to reproduce. A check that genuinely needs the clock is a
`Evaluator::script`, where the impurity sits in a file a reviewer can see.

`c.scratch()` is the per-session directory evaluators may write — **shared between them**, so one evaluator
can measure and another apply a threshold. An evaluator able to write the tree it grades can make the code
pass, so under a confining tier the project tree is read-only to it and writes are relocated:
`$RLT_EVALUATOR_SCRATCH` for working files, a persistent per-project dir for toolchain caches
(`CARGO_TARGET_DIR`, `PYTHONPYCACHEPREFIX`, `GOCACHE`, …). Full table in
[WORKFLOW_FILES.md](WORKFLOW_FILES.md#-a-evaluator-may-not-write-the-project-tree).

An evaluation's `.with_evidence([...])` paths are KEPT: when the driver asks an evaluator, rlt copies each
named file (relative paths resolve in `c.scratch()` first, then the project) to
`rlt/private/evidence/<run_id>/<session>/<evaluator>/` — under the session it was VERIFIED in, since a later
`attempt()` sees another scratch — and names the copies on the attempt's ledger row and in the report.
`Relentless::evidence_max_mb(n)` bounds one run's copies (default 100, the twin of `evaluator.evidence_max_mb`).

⚠ **What confines a driver's evaluators is `.isolation()` on its ATOMS.** There is no separate knob: the
run's tier is the strongest tier any atom has declared, and evaluators take that — never the tier of
whichever atom happens to be current, because an evaluator's confinement follows from its role, not from
its caller.

```rust
let build = Atom::new("implement").isolation(Isolation::Sandbox);   // ← this confines the EVALUATORS too
```

A context dir or a network allow-list needs EVERY atom confined: `rlt.run()` refuses an
`Isolation::None` atom when the run has either, and refuses an atom whose agent's endpoint is not on
the allow-list (a driver's atoms never reach a loop's startup check, so the rule runs per atom).
`Atom::image("…")` picks a container atom's image; under `Isolation::Container` the evaluators run in
`.evaluator_image()` (else `.image()`, else the base image), with the project read-only.

**Observe-only and inline.** `Evaluator::script("lint", "rlt/evaluators/lint.sh").observe()` runs and records, but never decides: its
evaluation reads met (and vacuous, so it cannot regress the attempt), `evaluation.observed` is `Some(what it really said)`, and the ledger keeps
both. Use it to calibrate a new evaluator before it is enforced. `Atom::new("fix").inline(&tests)` makes the evaluator an **inline evaluator**
of that atom: when the agent (Claude Code) tries to stop, the evaluator runs in the session, and one that is not met sends it back to
work, in the same session, with its reason; `Evaluator::max_blocks(n)` limits the blocks (default 3). An inline evaluator is a nudge, not the
contract: ask the same evaluator at the attempt (`rlt.evaluate(&tests)`, then `rlt.attempt()`; the attempt warns when an inline evaluator was never asked). A script, a command, a
rubric, a metric or a score evaluator can run inline; a native one cannot (the atom then runs without it and says so). The hook runs `rlt inline-hook`, so
`rlt` must be on `PATH` for a driver. `rlt observed` tallies what the observe-only evaluators of a project would have blocked. See [WORKFLOW_FILES.md](WORKFLOW_FILES.md#inline-evaluators--inline).

A driver that declares no tier anywhere runs its evaluators unconfined, exactly as it runs its workers
unconfined. That is the default and it is the honest one — but if you sandbox the worker and not the
evaluators, the evaluator script is the way out, because a confined worker can rewrite `rlt/evaluators/*.sh` in
its own writable cwd.

---

### The ratchet and the attempt's history

`attempt()`'s boolean rule protects `met`. A ratchet protects a NUMBER: a ratcheted evaluator's `value` may not
get worse than at the last kept attempt by more than its tolerance, or the attempt counts a regression and,
under `OnRegression::Rollback`, discards the span. Same engine, same body as a loop's
[`invariant.ratchet`](WORKFLOW_FILES.md#the-ratchet--numeric-no-regression):

```rust
let rlt = Relentless::open(".")?
    .ratchet("cc_p95", Ratchet::down(0.5))                        // lower is better, ±0.5
    .ratchet("mutation", Ratchet::up(1.0).baseline(71.0));        // higher is better, seeded

rlt.evaluate(&cc_p95);              // asked BEFORE the first atom() = the driver's baseline pass
for _ in 0..20 {
    rlt.run(&implement)?;
    rlt.evaluate(&cc_p95);          // the ratchet applies to the evaluators ASKED since the last attempt
    rlt.evaluate(&mutation);
    rlt.attempt()?;                 // a regression beyond tolerance ⇒ AttemptOutcome::RolledBack
    let g = rlt.attempt_state();
    if g.consecutive_rollbacks >= 3 || g.oscillating(4) { break; }   // a loop's abort_if terms, in Rust
}
```

- **The reference** before the first keep is the seed, else the first value asked before the first
  `run()`; without either, the first kept attempt sets it. A kept attempt moves it; a rollback never does.
- **A ratcheted evaluator that errored or emitted no number never passes** — it rolls the span back.
- **`attempt_state()`** is what `ratchet_regressed`, `<evaluator>.ref`, `rollbacks`, `consecutive_rollbacks`,
  `no_improvements`, `no_changes` (and their `consecutive_` forms) and `oscillating` read in a loop.
  A span with no commits returns `AttemptOutcome::Nothing` from `attempt()`, but it is still an attempt: its rows
  are stamped `no_changes` and it counts for `no_changes` / `consecutive_no_changes` — bound an idle
  worker with `rlt.attempt_state().consecutive_no_changes >= 3`. The signature `oscillating` compares is every evaluator asked since the
  last attempt that was unmet, plus every ratchet regression.
- **On resume** the state is restored from the last replayed `attempt` record — i.e. as of the last kept
  attempt — not from `rlt/private/attempt.json`, which may be ahead of it by attempts that will re-execute.

### Metric and score evaluators (swe-metrics)

A workflow file's `evaluators.<name>.metric` / `.score` declarations
([WORKFLOW_FILES](WORKFLOW_FILES.md#evaluators-built-on-swe-metrics--metric-and-score)) are two more evaluator constructors —
the same engine, so evaluators asked in one span share ONE `swe-metrics measure` of the tree:

```rust
use relentless::prelude::*;
let cc = Evaluator::metric("cc_p95", MetricEvaluator::new("complexity.cyclomatic").stat(Stat::P95).tool("lizard").max(10.0));
let vulns = Evaluator::metric("vulns", MetricEvaluator::new("dependencies.vulnerabilities").label("severity", &["critical", "high"]).max(0.0));
let quality = Evaluator::score("quality", ScoreEvaluator::new("swe-default", "2").min(80.0));
let rlt = Relentless::open(".")?.ratchet("cc_p95", Ratchet::down(0.5));   // the driver states the direction
```

`MetricEvaluator` also takes `.combine(Combine::All)`, `.scope(Scope::Changed)` and `.min(..)`; `ScoreEvaluator` takes
`.scope(Scope::Path("work".into()))` (never `Scope::Changed`), and both take `Scope::ChangedIn { path, since }`:
the files of `path` changed since the Git ref `since` (an atom's own changes; a score of them has no incumbent,
and is vacuously met when nothing changed). `ScoreEvaluator::reports(script)` scores the build's reports too (see
`score.reports` in [WORKFLOW_FILES.md](WORKFLOW_FILES.md#evaluators-built-on-swe-metrics--metric-and-score)); a relative
`ScoreEvaluator` definition file is resolved against the project dir. A missing value fails closed exactly
as in a loop. When the run's tier is `container` (an atom with `Isolation::Container`),
swe-metrics runs in `.evaluator_image()` like every evaluator. Two differences: a driver has no startup, so a
missing or incompatible `swe-metrics` shows as an ERRORED evaluation, not a refusal; and a driver run has no incumbent until its
first kept attempt — a score asked before that is computed without `--baseline`.

### Groups and the improvement rule

A [`Group`](WORKFLOW_FILES.md#evaluator-groups--k-of-n) names evaluators that measure one thing; `rlt.group(&g)` asks
every member (each through the same memoized cache as `rlt.evaluate()`) and returns a `GroupEvaluation` to
count over. The threshold lives where you branch, never on the group:

```rust
let quality = Group::new("quality", [sonar.clone(), codescene.clone(), lizard.clone()]);
let rlt = Relentless::open(".")?.merge_requires_improvement(true);
for _ in 0..20 {
    rlt.run(&implement)?;
    if !rlt.group(&quality).at_least(2) { continue; }    // two of three
    let outcome = rlt.attempt()?;                            // Kept · RolledBack · NoImprovement · …
    if outcome == AttemptOutcome::NoImprovement && rlt.attempt_state().consecutive_no_improvements >= 4 {
        break;                                            // four sessions in a row that moved nothing
    }
}
```

- **At `attempt()`, an evaluator asked ONLY through `group()` is verified with its group, net**: one member going
  met→unmet while another goes unmet→met is not a regression; a net loss is. An evaluator the driver also
  asked by name (`rlt.evaluate`) is held to the per-evaluator rule. A driver that never asks a group sees no
  change.
- **`merge_requires_improvement(true)`** — `attempt()` keeps a span only if an evaluator asked since the last
  attempt went unmet→met (a group: gained ground net) or a ratcheted evaluator moved the good way beyond its
  tolerance; otherwise it returns `AttemptOutcome::NoImprovement` and discards the span. That is **not** a
  rollback: `rollbacks` does not move, `no_improvements` / `consecutive_no_improvements` do. A regression
  under `OnRegression::Rollback` wins over it (`RolledBack`).

## Asking a human

Three calls, one behaviour: **block until a human answers.** No timeout, no default, no ending the
run — an idle process spends no tokens, and waiting is cheaper than the machinery that avoids waiting.

```rust
let i  = rlt.gate_choose("Which store?", &["postgres", "sqlite"])?;   // -> usize  (closed set)
let v  = rlt.gate_input("Which instance is prod?")?;                  // -> String (open set)
let ok = rlt.gate_bool("Deploy to prod?")?;                           // -> bool
```

A human answers with `rlt answer <id> …` (`rlt status` lists open asks and their ids). For a
`choose`/`bool` ask the value must be on the recorded list, so the CLI refuses anything else and this
call cannot hand you a value you did not offer — that is why `gate_choose` exists next to `gate_input`.

⛔ **A loop-shaped workflow has no `gate` and the worker cannot reach these.** `rlt gate` records an ask and
exits; only a driver author, at a call site they wrote, can make the loop wait. With no bound on the
wait, that asymmetry is the only thing standing between this and the interactive agent rlt replaces.

Four rules, and they are the whole design:

1. **A human's answer unblocks the ATOM; an evaluator still owns the EVALUATION.** Never let a "done" satisfy
   a goal — `while !rlt.evaluate(&dns_ok).met() { rlt.gate_bool("created the record?")?; }`.
2. **An answer may NAME a secret, never CONTAIN one.** `gate_input` writes to the ask ledger and the
   next session's brief. Ask for the credential to be *placed*, and confirm with `gate_bool`.
3. **`attempt()` before you block for a human who will touch the tree.** `run()` only stages, so a
   human editing an open span collides with staged work. rlt warns; it cannot fix it for you.
4. **Set `work_time`, not just `wall_time`.** Ceilings keep firing while blocked, so an overnight
   question would otherwise consume a ceiling meant to measure the agent's effort. `work_time`
   excludes human wait; `wall_time` is a genuine end-to-end deadline.

`rlt stop` and Ctrl-C interrupt a wait — the bus is drained on every poll — which is why no timeout is
needed to escape a question nobody will answer.

### Exit codes

`fn main() -> Result<(), Fatal>` collapses **every** ending to exit 1: Rust's `Termination` impl
prints `Error: {:?}` and returns `FAILURE`, so `rlt stop`, a blown ceiling and a genuine panic all
look identical to a wrapper. Use `relentless::driver::run`:

```rust
fn main() -> std::process::ExitCode { relentless::driver::run(real_main) }
fn real_main() -> Result<(), Fatal> { /* … */ }
```

It maps the ending to the same codes `rlt run` uses: **0** goals met · **3** `abort_if` · **4**
max-sessions · **5** stopped by an operator · **7** free disk below the floor (resumable) · **1** a real fault. `relentless::workflow::run` adds **6**: a halt
because the repair's re-entries and repairs for the failed atom are spent (a restart of that atom halts
again; something it works on must change first).

A driver run writes the same `rlt/private/report.json` as `rlt run` (see
[WORKFLOW_FILES.md](WORKFLOW_FILES.md#the-run-report-rltprivatereportjson)), when the `Relentless` drops. `Drop` cannot see
whether `main` returned `Err`, so a driver's own error reads as `done` there — `relentless::driver::run`
corrects it to `outcome: error`, which is one more reason to use it. A driver that panics leaves no
report; a consumer reads a missing report as `error`.

## Workflow building blocks (`relentless::workflow`)

A process of named atoms — a script, an agent's work verified and repaired, a condition, a human's approval —
needs the same few blocks in every driver. `relentless::workflow` has them, built on the calls above (no second
execution model). An atom's **key** (its step in the run) is the first word of its name (`"2.5"` of `"2.5 Resolve bindings"`).

```rust
use relentless::prelude::*;
use relentless::workflow::{self, Flow, Run, Task, Roles};

fn main() -> std::process::ExitCode {
    workflow::run(drive)                       // starts the run again where the repair sent it (--from, --note)
}

fn drive() -> Result<(), Fatal> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let roles = Roles::load("roles.yaml".as_ref(), &["worker", "critic"])?;
    let flow = Flow::new(Relentless::open(".")?, Run::from_args(&args)?)
        .history("reports/steps.jsonl")        // default rlt/private/steps.jsonl; a tracked path is committed
        .own(["task.md"])                      // what --reset never takes back
        .on_failure(roles.atom("worker", "repair", "/abs/repair.md"), 3);
    flow.script_atom("1 Fetch", &Evaluator::script("fetch", "scripts/fetch.sh"))?;
    let design = Task::new(roles.atom("worker", "2 Design", "/abs/design.md"))
        .check(Evaluator::script("design-ok", "evaluators/design.py"))
        .critic(roles.evaluator("critic", "design-review", "/abs/design-review.md"))
        .repairs(2);
    if let workflow::Outcome::Accepted(point) = flow.task(&design)? {
        // the critic's point after its repair round: the work is kept; put it before the next approval
    }
    flow.approval("3 Sign-off", "design.md", "Approve the design?", "decisions.md", &[])?;
    Ok(())
}
```

| block | what it does |
|---|---|
| `Flow::new(rlt, Run)` | the run: `Run::from_args` reads `--from <key> [--note t | --note-file f [--decided]] [--reset] [--until <key>] [--reentries n]`; an atom before `from` doesn't run, the `from` atom always runs, the note leading its brief (`--decided`: the note is the humans' decision, and the `from` atom adjusts its result to it, unchanged when it doesn't concern it), every later atom is refreshed by its read set ([Re-entry and refresh](WORKFLOW_FILES.md#re-entry-and-refresh)); `--until` ends the run after that atom |
| `.history(path)` `.own(paths)` `.hooks(f)` `.on_start(f)` `.on_failure(atom, max)` `.trust(rule)` | the step history (one entry per atom result); files `--reset` keeps; checks before and after every atom (recorded as `hook`); what the driver does as an atom starts; the repair (at most `max` re-entries and repairs in place per failed atom of a run, kept in `rlt/private/repair.json` across the driver's processes, a restart `--from` an atom included; a run from the start begins the count anew; past it the run exits 6); which of the repair's proposals go ahead without a human's yes (`rule(failed atom, re-enter at)`) |
| `.order(keys)` `.constraints(f)` | every atom key of the driver in order, built or not, so `--until` ends the run before the first atom after it even when the atoms up to it never run; what a failed atom must keep to (`f(flow, atom) -> Option<String>`: its scope, its rubric), in the repair's brief |
| `flow.script_atom(name, &evaluator, ReadSet { reads, writes })` | a script atom: the script does the work; met: its changes are committed, recorded `tool`; unmet: the atom fails, and after the repair in place the script runs again. After a re-entry, `reads` (`Some`) and `writes` unchanged since its result: `refreshed`, the script doesn't run (`ReadSet::default()`: it reads everything, always runs) |
| `flow.recover(name, why, &again)` | the driver's own failure that `again` can verify again (`Ok(None)`: met now): the repair may repair it in place, and when `again` is met the call returns and the atom goes on; `flow.fail(name, why)` for one it can't verify again |
| `flow.applies(name, &when)` | the atom applies when `when` is met; otherwise recorded `skipped` with the reason, no session; a condition that errs fails the atom |
| `flow.task(&Task)` | an agent atom: `Task::new(atom)` `.check(j)` (several, in order) `.critic(j)` `.critic_context(t)` `.repairs(n)` `.first(script)` `.inputs(paths)` `.outputs(paths)` `.section(text)` `.voices(roles)`; returns `Outcome::{Done, Refreshed, Unchanged, Accepted(point), Unmet(why), NotReached}` |
| `flow.approval(name, doc, question, decisions, inputs)` | a human approves `doc`, writing their decisions first; after a re-entry before it, unchanged inputs (else the document): `refreshed`, the approval stands without asking |
| `flow.reenter(key, note)` | the driver itself sends the run back with a decision: it ends this run and starts it again at an atom the run has seen, with `note` and `--decided`, as after a proposal a human said yes to (counts as a re-entry, recorded `reentry`); e.g. a decision taken at an approval that an earlier atom's result doesn't carry yet |
| `workflow::run(drive)` | `driver::run`, then starts the run again at the atom the repair or `reenter` chose, with its note |
| `Roles::load(file, names)` | named roles (`agent`, `model`, `effort`) from a YAML file; an agent that isn't installed is an error at load |

An agent atom, in order: after a re-entry before it, the refresh check (its `inputs` and `outputs` unchanged since its
result, its checks met: `Refreshed` without a session; else recorded `stale` and run); the `first`
script does what it can (nothing left and the evaluators met: done without a session); the worker's brief gets
what is new first (the note, the changes since its result, the review to address), then its task, the
driver's sections, the critic's rubric, the checks to run before finishing and a file for "I can't fix this";
every session starts fresh, its repairs' too: what an atom knows is in its brief and the project's files; then
the checks in order, then the critic with the worker's task below its rubric. Only an atom with `inputs` may be
refreshed after a re-entry (one without them runs its task whole); one whose inputs or outputs changed adjusts its result
to those changes (`Unchanged` when it changes nothing and its checks are met), one whose checks no longer hold runs its
task whole. A
repair is a fresh session with the review leading the brief and a file for disputes; the critic re-reviews only its earlier points and gets one repair
round, after which its open point is accepted and returned. No further round when the worker can't fix it, a
check fails exactly as before, or a check's evaluation is `blocked_by` another atom's result. A failed atom goes
to the repair: its agent writes `outcome`, `reenter`, `cause` and `note` to the file its brief names. `fixed`: it
repaired the cause in place, and the atom's evaluators (a script atom: its script) verify it again; met, the atom
is done and the run goes on, recorded `repair` with the files it changed; still unmet, the run ends.
`reenter`: an approval is never a re-entry point; a yes ends the run, and `workflow::run` starts it again.
`escalate` (or no atom): the run ends for a human. Repairs in place and re-entries share the repair's limit.

A task with `voices` (roles: agent, model, effort) is discussed before the worker's session (A-36): each voice
writes a position on the task on its own, then in turn each reads the others' latest, agrees or disagrees with
evidence, keeps, changes or drops its own points (for evidence, not to meet the others halfway) and ends with
`DISAGREE: <n>`, the others' points it still disputes. The discussion ends when every voice says 0, or after
three rounds. The voices read the task with its sections but not how it is reviewed, and change nothing in the
project (their positions are in the flow's scratch folder); the worker then gets their last positions, carries
out what they agree on and names each point it decided where they don't. Recorded `discussion` (met when they
agreed); a refresh doesn't discuss again; a voice that writes no position fails the atom. Worth its sessions
where one agent's blind spots cost most, with voices of comparable strength: a weaker voice tends to defer.

The files a brief names (`flow.scratch(file)`, `flow.wrapper(file, command)`) live in the flow's own folder
outside the project, `rlt-flow-<pid>-<n>` in the temp dir. It is removed when the flow is dropped, however the
run ended, and a flow that starts removes the folders of runs whose process is gone: a file a dead run left
there would read as current to a later run's agent.

## Resuming a crashed run

An overnight driver that dies at hour six should not start again at hour zero.

```rust
let rlt = Relentless::open_with(".", Opts { resume: true })?;   // instead of Relentless::open(".")
```

Every completed call appended a line to `rlt/private/calls.jsonl`, and on resume the same calls are
answered from that file — no worker, no ruler, no git, no tokens. **Your loop is not serialized and
does not need to be:** it runs from the top and its own `if`/`for` walk it back to where it stopped,
because identical inputs produce identical branches.

⚠ **Fast-forward reaches back only as far as the last `attempt()` that returned `Kept`.** Everything
after it is discarded and re-executes. That is not conservatism: `run()` always *stages*, so until
an attempt lands it the work is on a per-run branch the ledger cannot describe — replaying such an atom
as "done" would leave the next session building on an orphaned ref. rlt prints exactly what it
drops.

Three consequences worth designing around:

- **Side effects outside `rlt.*` re-execute.** A `println!`, a file write or an HTTP POST in your
  loop body happens again during replay. Put once-only effects behind an `rlt.*` call (`log`, `info`,
  `ask`, `block` are all recorded) or make them idempotent.
- **An answered `gate_*`/`block()` after the last kept attempt will ask again**, and the original answer
  is not recoverable — the one resume cost paid by a person rather than by tokens. Gate before you ask
  if that matters; rlt prints exactly which human calls it dropped.
- **Don't branch on the clock, `rand`, or an env var.** Anything derived from a `Evaluation` or a
  `AtomOutcome` is safe by construction; anything else can send the replay down a different path,
  and rlt will refuse rather than guess — a call that does not match the record aborts the resume
  naming both sides.

## Forks: parallel work

Work that doesn't depend on each other can run at once. The parallelism is plain Rust (`rayon`, `std::thread::scope`, a thread
pool, tokio's blocking pool: `Relentless` is `Send + Sync`); what the engine adds is the one thing Rust can't know: two agents in
one folder overwrite each other's files and git branch. So each parallel piece of work gets **a copy of the project of its own**,
and its result comes back through git:

- `rlt.fork()?` is a new `Relentless` in a worktree of its own, on a branch of its own cut from what `rlt` has kept. It has `rlt`'s
  settings and is a full instance: it runs atoms, attempts, verifies, and forks again.
- `rlt.merge(fork)?` merges the fork's branch into `rlt`'s (`git merge --no-ff`, subject `rlt: merge fork <name>`) and returns the
  merge commit. A conflict is aborted and comes back as `Fatal::Conflict { branch, files }`; `rlt` is as it was and the branch is kept.
- A fork that is **dropped** instead of merged is **discarded**: its worktree goes, its branch stays.

```rust
let mut rlt = Relentless::open(".")?;

// different atoms at once
let (guide, slides) = (rlt.fork()?, rlt.fork()?);
let (a, b) = rayon::join(|| guide.run(&write_guide), || slides.run(&write_slides));
a?; b?;
rlt.merge(guide)?;
rlt.merge(slides)?;

// the best of three tries
let tries = [rlt.fork()?, rlt.fork()?, rlt.fork()?];
tries.par_iter().for_each(|t| { let _ = t.run(&fix_the_bug).and_then(|_| t.attempt()); });
let best = tries.into_iter().find(|t| t.evaluate(&tests_pass).met()).context("no try passed")?;
rlt.merge(best)?;   // the other tries are dropped, so they are discarded

// many items, at most 4 at once: the pool's size is the limit
let forks: Vec<_> = units.iter().map(|_| rlt.fork()).collect::<Result<_, _>>()?;
rayon::ThreadPoolBuilder::new().num_threads(4).build()?.install(|| {
    forks.par_iter().zip(&units).for_each(|(f, u)| { let _ = f.run(&port(u)).and_then(|_| f.attempt()); })
});
for f in forks { rlt.merge(f)?; }
```

`examples/forks.rs` runs these with plain functions in place of agent atoms. The rules:

1. **`fork` and `merge` take `&mut self`**, so a driver forks and merges on the thread that owns the instance, in the order its
   code has. A fork is named by the number its call has in the run's ledger (`4`; a fork of the fork `4` is `4-2`), which is how a
   resumed run finds it again. The worktree is `rlt/private/lanes/fork-<name>/`, the branch `rlt/<project>/lane-fork-<name>`, its
   sessions `rlt/<project>-fork-<name>/session-N`.
2. **Attempt first.** `fork` refuses while the instance has unattempted work (a fork starts from what the run has *kept*), and `merge` refuses
   while either side has some. The project must be a git repository, and the tree must be clean when the first fork starts.
3. **The worktree is made at the fork's first call**, not at `fork()`: forking fifty items and running four at a time makes four at a
   time. `Relentless::fork_seed(["node_modules/"])` names ignored or untracked paths (dependencies, build caches) that every fork's
   worktree is given, as it starts from what git holds.
4. **One thread at a time per instance.** The same thread may nest calls; a call from a second thread while it is busy panics
   ("give each thread its own fork"), as two sessions in one worktree would corrupt each other. A fork carries its parent's settings
   and variables to whichever thread runs it.
5. **One run, seen from outside.** `rlt stop`, `pause`, `resume`, `wake` and `inject` sent to the run reach every fork (each applies
   them at its next boundary, as a run does); a fork's `gate_*` and `block` questions are in the run's list of asks, marked
   `[fork <name>]`, so `rlt answer` and `rlt status` see them; `rlt/private/lanes.json` (shown by `rlt status`) lists the forks. What
   the forks spend counts toward the run's `limits`, a rate limit one meets holds back the others, and the run's report adds up what
   the forks reported (one line, atom `forks`, in its `session_log`).
6. **Resume.** A fork that was merged or dropped replays from its saved ledger (`rlt/private/forks/<name>/`) with no agent call; one
   that was still running continues after its last kept attempt. The forks' spend is kept in `rlt/private/forks/spend.json`, so a
   resumed run's ceilings count what they spent before; work run again after a resume counts twice, which errs on the safe side.

Not there yet: forks on another machine from Rust (use the process shape's `lanes.target`), and ending one fork from code.

## Terms: the algebra in Rust

A workflow file's `workflow:` is a term of the algebra; in Rust the same term is a value of `Workflow`, built with the
functions of `relentless::algebra` (all in the prelude) and run by `rlt.run_workflow(&term)`, which interprets it on the
calls above. Direct style stays the general case; a term is worth it when the flow is data: built once, passed around, run
on a fork, read by a view.

```rust
use relentless::prelude::*;

let mut rlt = Relentless::open(".")?.evaluators([tests, lint]);
let fix = |name: &str| agent(Atom::new(name).prompt("Make the tests pass."), Contract::default().post("tests").post("lint"));
let term = script("deps", "make deps")
    >> until("tests AND lint", 4, fix("fix"))
    >> (fix("again") | fix("once more") | gate("human", "None passed: go on?"));
rlt.run_workflow(&term)?;
```

| term | runs |
|---|---|
| `seq([a, b])`, `a >> b` | in order; the first item that is not met ends it (not met) |
| `until(c, max, body)` | `body` while `c` does not hold, at most `max` times; met when `c` holds |
| `when(c, body)`, `when_else(c, body, otherwise)` | `if`/`else` on a condition (asked as a [condition](#evaluators): no regression) |
| `choice([a, b])`, `a \| b`, `choice_until(c, [..])` | each item an attempt of its own, in order: an unmet try is rolled back (`rlt.rollback()`), the first met one kept |
| `attempt(body)`, `attempt_keep_if(c, body)` | `body` as one attempt: kept when it (or `c`) holds, else rolled back |
| `par([a, b])` | each item in a fork, at once, then merged in order (`rlt.fork()`/`rlt.merge()`); met when all are |
| `each(file, body)` | `body` once per item of the list in `file`, with `{{ item }}` and `{{ item.<field> }}` set |
| `agent(atom, contract)` | `rlt.run(&atom)`, the contract's precondition before and postcondition after |
| `script(id, cmd)` | the command in the project: met when it exits 0, what it wrote committed |
| `gate(id, question)` | `rlt.gate_bool(question)` |
| `condition(id, contract)` | the contract's postcondition, read now |
| `func(name, contract, \|rlt\| …)` | **any Rust function as an atom**: `Fn(&Relentless) -> Result<bool, Fatal>` (met or not), its contract checked around it |
| `skip(id)`, `named(name)` | a place not run (met); the term given with `.atoms([(name, term)])` |
| `import("m.e")`, `import(Import::new("m.e").with(k, v).post(check))` | the export `e` of the module `m` given with `.modules([..])`, its variables bound, its postcondition strengthened ([Modules](#modules)) |

A **condition** is the condition language of a workflow file (`tests AND lint`, `coverage.value >= 80`) over evaluator names:
the evaluators given with `.evaluators([..])`, else `rlt/evaluators/<name>.{sh,md}`; each is asked afresh where the term
reads it, and one that cannot tell (an error) ends the term. A **contract** is `Contract::default().pre(condition).post(check)`:
an unmet precondition ends the run before the atom runs (an `Err`); the postcondition's checks (an evaluator's name, else a
command) are asked in order and the first unmet one decides, so cheap checks first keep the `&&` cost gate. The rest of the
contract is checked after the atom's work, by the same rules as `rlt run` (`docs/WORKFLOW_FILES.md`, "Contracts at run
time"); a broken part makes the atom unmet, like an unmet postcondition (an agent atom's next round, a `choice`'s next try,
an `attempt` rolled back):

```rust
let contract = Contract {
    writes: Some(vec!["src/**".into()]),            // what it changed since HEAD at its start, outside `src/`: unmet
    invariant: Some(Invariant { conditions: vec!["lint".into()], ..Invariant::default() }),  // met at its start: stays met
    ..Contract::default().pre("deps_ok").post("tests")
};
rlt.run_workflow(&agent(Atom::new("fix").prompt("Make the tests pass."), contract))?;
```

`writes` needs the project in git; a file git ignores, rlt's `rlt/`, and a file already changed when the atom started are
not its writes. `invariant.ratchet` holds a number to its value at the atom's start; `invariant.protected` is the atom's
`write_deny`; an atom's own `invariant.no_regression` is an `Err` (the instance's rule is `Relentless::on_regression`).
`reads` is recorded, not enforced at run time; [`rlt.check`](#checking-a-term) holds it to what runs before.

### Checking a term

`rlt.check(&term, inputs)` reads a term without running it — the same function `rlt check` runs on a file
(`relentless::check::term::workflow`, [`docs/WORKFLOW_FILES.md`](WORKFLOW_FILES.md#what-rlt-check-verifies-on-the-term)):
the wiring of `reads` to `inputs` and earlier `writes`, the `writes` of `par` branches (and an `each`'s lanes) held apart,
every condition parsed and each evaluator name resolved as `run_workflow` resolves it (`.evaluators([..])`, then the
project's `rlt/evaluators/`), and every `named(..)` given with `.atoms([..])`. Each `Finding` has a `severity` (`Error`,
`Warning`) and a `problem` with its dotted path (`workflow.seq[1].reads[0]`):

```rust
let read = Contract { reads: Some(vec!["plan.md".into()]), writes: Some(vec!["src/**".into()]), ..Contract::default() };
let term = func("plan", Contract { writes: Some(vec!["plan.md".into()]), ..Contract::default() }, |_| Ok(true))
    >> func("build", read, |_| Ok(true));
let errors: Vec<_> = rlt.check(&term, ["task.md"]).into_iter().filter(|f| f.is_error()).collect();
assert!(errors.is_empty(), "{errors:?}");
```

Without a `Relentless` at hand, build a `relentless::check::term::Scope` (inputs, atoms, evaluator names, the project) and
call `check::term::workflow(&term, &scope)`.

A term parsed from a workflow file runs here too (`relentless::workflow::term::parse`): an agent atom's YAML keys map onto
an `Atom`; a key only the runner has (a role by name, a critic, a review, a gate's `owner`) is an `Err` naming it.
`rlt run` still lowers a file onto the loop engine and the runner; this interpreter is the general case.

### Modules

A module names, versions and ships workflows; its exports are terms other workflows import (`docs/WORKFLOW_FILES.md`,
"Modules"). In Rust a `Module` is built in code or loaded from its folder (`module.yaml`), given to the instance with
`.modules([..])` (the workflow's direct dependencies), and an export is imported by its name `<module>.<export>`:

```rust
use relentless::prelude::*;

let greet = Module::new("greet", "0.1.0", "modules/greet")         // its files (prompts, scripts) resolve in this folder
    .export("hello", func("hello", Contract::default().post("greeted"), |rlt| {
        Ok(rlt.var("who").is_some())                                   // `with:` variables, bound while it runs
    }))
    .export_file("stamp", "stamp.yaml");                               // a workflow file of the module (`#atom`: one of its atoms)
let app = Module::load(Path::new("modules/app"))?;                     // module.yaml: name, version, dependencies, exports

let mut rlt = Relentless::open(".")?.modules([greet, app]).evaluators([polite]);
let hello = Import::new("greet.hello").with("who", "the team").post("polite");   // the `postcondition` slot: the caller's
rlt.run_workflow(&(import(hello) >> import("app.sign")))?;
let stamp = rlt.import("greet.stamp")?;                                // the resolved term, to run, keep or check
```

- **`with(name, value)`** binds a variable for the imported workflow while it runs (`rlt.var(name)` reads it; prompt
  files render it); the instance's own variables are back after it.
- **Slots** are the export's parameters, filled by its caller (any caller: a test harness too). `post(check)` fills the
  one kind built, the `postcondition` slot: the check is added to the export's postcondition, resolved in the caller's
  scope (`.evaluators([..])`, the project's `rlt/evaluators/`). On an export that is an atom it joins the atom's own (its
  rounds go on until it holds); on a combinator it is asked after the combinator, which is unmet when it is.
- The export's term is resolved when it runs (or by `rlt.import`): its module's named atoms inlined, its paths rebased to
  the module's folder (an evaluator a module names bare is its `evaluators/<name>.sh`), its own imports resolved in its
  module's scope. **Rule 1**: the instance imports only from the modules given to it, a module only from its
  `dependencies` (a dependency none of them is named after is loaded from its path). **Rule 2**: no cycle. Breaking one,
  or naming an unknown module or export, is an `Err` of the run and of `rlt.import`, and an error of
  [`rlt.check`](#checking-a-term), which checks the imported atoms' `reads` and `writes` where the import stands.
- The lookup is an exact name among the declared modules (`Modules::lookup`).

## Two rules that are easy to get wrong

**An evaluator's `met` must mean GOOD.** `attempt()`'s regression rule is *"was met, now unmet"*, which only
means "worse" under that convention. An inverted detector (met-when-bad, like the shipped `stalled`)
has to be inverted before it is used as a driver evaluator.

**`run()` stages; `attempt()` lands.** A driver that never attempts loses nothing — every session is
committed on its own branch and the span tip holds them all — but the base branch never moves
either. An attempt on an empty span is free, so calling it unconditionally at the bottom of a `for` is
the right default.

---

## Where to look next

| | |
|---|---|
| `examples/workflow.rs` | the full surface in use — atoms, all three evaluator kinds, `&&` attempting, `block()` |
| `examples/algebra.rs` | `examples/graph.rs`'s flow as a term: `agent(..) \| agent(..) \| func(..)`, run by `run_workflow` |
| `examples/selfimprove.rs` | a driver that improves the tool that runs it, and the hazards that come with it |
| `examples/workflow.yaml` | the same workflow as a workflow file of the loop shape, with an honest list of what it loses |
| `docs/WORKFLOW_FILES.md` | every key of a workflow file |

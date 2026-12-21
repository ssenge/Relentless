# The Rust API

Relentless is Rust. A workflow is a value of ONE type, `Workflow`: an atom (an agent's work, a script, a human's gate, a
condition, an exam, a skipped place, a block, an import) or a combinator of workflows (`seq`, `choice`, `when`, `par`,
`each`, `attempt`; `until` on any of them). Any workflow runs with `.run()`. Written in **direct style** (`a.run()?; b.run()?;`, `if`, `while`,
`?`), a program has any control flow: a branch that depends on an evaluator's number, the best of several tries, a
bound that changes with what the run learned, a loop that asks an expensive evaluator only when three cheap ones passed.
That is the general case.

A YAML workflow file is a special case of it: its `workflow:` is the same term, every key of it a constructor or a
builder method of the same name in Rust and back (`tests/symmetry.rs` holds the two to one vocabulary). One executor runs
every term, built in Rust (`w.run()`) or read from a file (`rlt run <file>`), and makes the same library calls direct Rust
makes ([WORKFLOW_FILES.md](WORKFLOW_FILES.md)).

```rust
use relentless::prelude::*;

#[relentless::main]
fn main() -> Workflow {                                  // rlt runs the workflow `main` returns
    let tests = evaluator("tests");                       // `demo/evaluators/tests.sh`, by convention
    let readability = evaluator("evaluators/readability.md");      // or by its path
    let fix = task("prompts/fix.md")                      // an agent's work; its name `fix`, from the file
        .until(tests & readability.at_least(80))          // again until the evaluators say so…
        .max(3);                                          // …at most three rounds
    let give_up = block("the fix did not reach the bar in three rounds");
    (fix | give_up) >> gate("Approve the change to add.py?")      // or else stop with a reason; then a human's yes
}
```

`examples/demo.rs` is this program four ways (as a term from functions, from `let` values, in direct style, and with
plain Rust `for`/`if`), `examples/demo.yaml` the same workflow as a file.

---

## The surface

| | |
|---|---|
| `task(prompt)` | an agent's work: a fresh session of the default agent (or its `role`, its `worker`). The workflow file's `prompt`: one word ending in `.md` is a FILE in the workflow's folder, anything else the prompt's text |
| `script(command)` | a command in the project: met when it exits 0, what it wrote committed |
| `gate(question)` | a human's decision: met on "yes", a "no" ends the run blocked. `gate(q).choose(&options)?` → the index of the option chosen, `gate(q).input()?` → a line of text |
| `condition(check)` | a condition a human makes true outside the run: met when its check holds now |
| `exam(examinee, grader)` | an examinee (a prompt file) answers about the work, a grader (a rubric) grades it |
| `skip(id)` | a place kept in the order, not run (met) |
| `block(reason)` | the run ends here, blocked, with `reason` (`Fatal::Blocked`, exit 3): `fix \| block("..")` |
| `import("module.export")` | an export of a module ([Modules](#modules)) |
| `seq([a, b])`, `a >> b` | in order; the first item that is not met ends it |
| `choice([a, b])`, `a \| b` | "or else": each item an attempt of its own, in order: an unmet try is rolled back, the first met one kept |
| `par([a, b])`, `a & b` | at once, each a lane in a git worktree of its own, joined in order; `.lanes(..)` bounds how many at once |
| `w.until(c)` | any workflow again while the condition `c` does not hold; `.max(n)` bounds it |
| `when(c, w)` | `w` when `c` holds; `.otherwise(v)`, else nothing (met) |
| `each(file, w)` | `w` once per item of the list in `file`, with `{{ item }}` and `{{ item.<field> }}` set |
| `attempt(w)` | `w` as ONE attempt: kept when it is met (or its `.keep_if(c)` holds), else rolled back |
| `w.run()` | run it on the thread's current run (made when first needed, or the one a file run or a lane made current): `Ok(())` when it is met; at its top an unmet atom is `Err(Fatal::Unmet)`; `?` passes any other ending on |
| `w.check()` | its static check, nothing run ([Checking a workflow](#checking-a-workflow)) |
| `evaluator(name)` | the evaluator `name` (a value with `/` or an extension: its path in the workflow's folder); `.met()?`, `.value()?` ask it now; `&`, `\|`, `!`, `.at_least(n)`, `.at_most(n)` build a `Condition` |
| `f.into()` | a direct-style function (`fn() -> Outcome`, or a closure) as an atom of a term: `fix() >> my_check.into()`; inside a `par` it runs in its lane's worktree (the lane's run is current on its thread) |

**Builder methods** set the rest, one per key of the workflow file, named as the key: the contract (`.precondition(c)`,
`.postcondition(check)`, `.invariant(inv)`, `.reads(globs)`, `.writes(globs)`), the run of an agent (`.max(n)`,
`.role(name)`, `.worker(Role::agent("codex").model("…").effort("high"))`, `.isolation(Isolation::Sandbox)`, `.image(..)`,
`.readonly(..)`, `.writable(..)`, `.tools(..)`, `.timeout(..)`, `.retry(..)`, `.state(..)`, `.role_prompt(..)`,
…), its name (`.id(..)`, `.name(..)`), the commands around it (`.before(..)`, `.after(..)`), a
gate's `.doc(..)`, `.prepare(..)`, `.until(c)` and `.max(n)` on any workflow, a combinator's companions (`.otherwise(w)`, `.keep_if(c)`,
`.lanes(..)`, `.with(name, value)`, `.slots(..)`). A key that takes a list takes one (`.writes("add.py")`) or several
(`.writes(["a.py", "b.py"])`). A key on a workflow it doesn't go with panics with the parser's words ("`writes` doesn't go
with `seq`"). The keys given as a constructor's argument are an agent's `prompt`, a script's `run`, a
gate's `question`, an exam's `examinee` and `grader`, and the body (`do`) of `when`/`each`.

**Names** come from the files: an agent is named after its prompt file's stem (`prompts/fix.md` → `fix`), a script after
its command's (`scripts/build.sh` → `build`), unless `.id(..)` says otherwise.

**Every atom is an attempt.** An atom's work is kept when it is met and nothing it asked regressed, and rolled back
otherwise; inside an `attempt(..)` or a `choice(..)`, the enclosing attempt decides instead. There is no `attempt()` or
`rollback()` to call.

**The workflow's folder.** A workflow's prompt files and its evaluators by name are looked up in its folder first: the
folder of its name beside it, one rule for a Rust program and a workflow file (`examples/demo.rs` and `examples/demo.yaml`
→ `examples/demo/`), as a Rust module's; a workflow file without one, its own folder. Then the project's `rlt/`. An evaluator `tests` is `evaluators/tests.sh` (a script)
or `evaluators/tests.md` (a rubric) there, the kind from the extension.

**Conditions** are typed values, `Condition`, built from evaluators: `tests & readability.at_least(80)` (`&` AND, `|` OR,
`!` NOT, `.at_least(n)`/`.at_most(n)` its value against a number); an evaluator alone is its being met. Building one
evaluates nothing. A workflow file writes the same condition as text (`tests AND readability >= 80`), read into the same
type and checked by `rlt check`. Each evaluator is asked afresh where a condition reads it; one that cannot tell ends the
run.

### `main` and the run

`#[relentless::main]` on `fn main() -> Workflow` (rlt runs the workflow it returns) or `fn main() -> Outcome` (direct
style) is the whole entry: the program runs on the project in the current directory, opened at its first `.run()`; `?`
passes an ending on; when `main` returns, the run ends (its report written) and the process exits with the run's code:

| `Outcome` | exit |
|---|---|
| `Ok(())` — met | **0** |
| `Err(Fatal::Unmet(why))` — not met (an agent's rounds spent) | **3** |
| `Err(Fatal::Blocked(why))` — a `block`, or a gate answered no | **3** |
| `Err(Fatal::Ended(o))` — a ceiling (**3**), `rlt stop` or Ctrl-C (**5**), free disk below the floor (**7**) | the run's |
| any other `Err` — a fault | **1** |

`Outcome<T>` is `Result<T, Fatal>`, so a program's own `?` on a file operation composes with rlt's. An unmet workflow
is an `Err` so that `?` stops the program there; to go on, match it: `match w.run() { Err(Fatal::Unmet(_)) => …, done =>
done? }`. The run writes the same `rlt/private/report.json` as `rlt run` (`outcome` `done`, `aborted` for not met, `stopped`,
`error`).

A program with **run settings** of its own (ceilings, the regression rule, a ruler, isolation, ratchets, modules)
builds its run and makes it current; the workflows then run on it, and its own calls (`info`, `ask`, `log`, `pos`,
`check_limits`, `attempt_state`, `fork`) are at hand:

```rust
#[relentless::main]
fn main() -> Outcome {
    let rlt = Relentless::open_with(".", Opts { resume: false })?
        .limits(Limits { tokens: Some(40_000_000), cost: None, sessions: Some(300),
                         wall_time: Some(10.0 * 3600.0), work_time: None })   // SECONDS
        .on_regression(OnRegression::Rollback)
        .enter();                                  // this thread's workflows run on it
    let implement = task("Make the failing tests pass.").id("implement");
    let (tests, load) = (evaluator("tests_pass"), evaluator("load_ok").timeout(45 * 60));
    let cycle = rlt.pos("cycle", 20);              // the breadcrumb readers render
    for c in 1..=20 {
        cycle.update(c);
        rlt.check_limits()?;                       // ceilings are OPT-IN — this is where they fire
        implement.run()?;
        if tests.met()? && load.met()? {           // `&&` IS the cost gate: `load` never runs when red
            break;
        }
    }
    Ok(())
}
```

| call on a run | what it does |
|---|---|
| `Relentless::open(dir)`, `open_with(dir, Opts { resume })`, `.enter()` | a run on the project `dir` (**boots lazily**); `.enter()` makes it this thread's, for as long as the `Current` it returns lives |
| `.folder(dir)` | the workflow's folder (default: the program's, else the project's `rlt/`) |
| `.limits()` `.on_regression()` `.ratchet()` `.merge_requires_improvement()` `.instructions()` | the builder chain (self-consuming) |
| `.roles(spec)` | the roles an agent's `role` names — a workflow file's `roles:`. None given: the agents installed here (`worker` and `ruler` the first of claude, codex, copilot; `critic` the next one) |
| `.evaluators([..])` | the evaluators a condition names that have no file — a command, a metric, a score: a workflow file's `evaluators:` |
| `.modules([..])` | the modules an `import` names — a workflow file's `modules:` |
| `.user_settings(bool)` | whether workers load the operator's own agent settings (plugins, MCP servers, hooks, personal instructions). On by default; off, Claude workers start with `--setting-sources project,local` |
| `.user_env(false \| true \| [keys])` | which keys of the operator's settings `env` block every Claude worker and one-shot call gets as environment variables: none (default), every key, or the named ones. `RLT_*` keys are never taken; only names are logged |
| `.system_prompt(text)` | text every worker's agent adds to its system prompt (Claude: `--append-system-prompt`) |
| `.vars([(name, value), ..])` | the workflow's variables: `{{ name }}` in every prompt **file** and every rubric is filled in where rlt reads it; a name the map lacks fails that atom or evaluator. `relentless::prelude::render(text, &vars)` renders a file of the program's own the same way |
| `.memory(bool)` | whether sessions keep rlt's working memory (forward state, wiki, memory log, summary). On by default |
| `.evaluator_agent(Agent::Codex)` `.evaluator_model(m)` `.evaluator_timeout(secs)` | the ruler — a workflow file's role `ruler` and its `evaluator.timeout` |
| `.context(path, name)` `.network(Network::Allow(..))` `.image()` `.evaluator_image()` `.pass_env([..])` `.credentials([..])` | the run's confinement: read-only context dirs, the egress allow-list, the container images and what crosses into a container ([WORKFLOW_FILES](WORKFLOW_FILES.md#network-egress--isolation_policynetwork)) |
| `rlt.attempt_state()` | the attempt's own history: ratchet references, `rollbacks`, `consecutive_rollbacks`, `no_improvements`, `no_changes` (and their `consecutive_` forms), `oscillating(k)` |
| `rlt.group(&g)` | every member of a `Group`'s evaluation — count over it: `.at_least(2)`, `.all()`, `.any()` |
| `rlt.check_limits()` | enforce ceilings, drain the operator bus, honour Ctrl-C |
| `rlt.pos(label, max)` | an RAII breadcrumb — `cycle 3/20 › attempt 2/3` — published to `state.json` |
| `rlt.ask()` `rlt.info()` `rlt.log()` | the three notification levels — non-blocking, and still the default |
| `rlt.open_asks()` | the asks a human still owes an answer to — including ones the WORKER opened |
| `rlt.finish(outcome)` `rlt.finish_with(outcome, reason)` | end the run explicitly (else it ends `done` when the last `Current` of it drops) |
| `rlt.fork()` `rlt.merge(fork)` | [forks](#forks-parallel-work) |

An agent's prompt file is read at every session start and hashed into `rlt/private/prompts.jsonl`, like a loop's
`prompt:`. `.retry(RetrySetting::…)` and `.timeout(Duration::from_secs(2700))` set how a session that failed for no
fault of the work (an overload, a dropped connection, a crash, a hang) is tried again
([WORKFLOW_FILES.md](WORKFLOW_FILES.md#retries-and-timeouts)). `.tools(["Bash", "Read", "Edit", "Write"])` limits a worker
to these tools of its agent.

### Evaluators

An evaluator is asked by name (`evaluator("tests")`: its file, `.sh` a script, `.md` a rubric), or built — the kinds with no
file are declared to the run with `.evaluators([..])` so a condition can name them:

```rust
evaluator("tests_pass")                                     // evaluators/tests_pass.sh: evaluation JSON on stdout
evaluator("spec_sound")                                     // evaluators/spec_sound.md: the .md IS the prompt, graded by the ruler
evaluator("review").agent(Agent::Codex).model("gpt-5")      // …asking its OWN agent, model and effort, not the run's ruler
Evaluator::command("lint", CommandEvaluator::new("cargo clippy -- -D warnings"))   // no file: met on exit 0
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

An evaluation's `.with_evidence([...])` paths are KEPT: when a program asks an evaluator, rlt copies each
named file (relative paths resolve in `c.scratch()` first, then the project) to
`rlt/private/evidence/<run_id>/<session>/<evaluator>/` — under the session it was VERIFIED in, since a later
`attempt()` sees another scratch — and names the copies on the attempt's ledger row and in the report.
`Relentless::evidence_max_mb(n)` bounds one run's copies (default 100, the twin of `evaluator.evidence_max_mb`).

⚠ **What confines a program's evaluators is `.isolation()` on its ATOMS.** There is no separate knob: the
run's tier is the strongest tier any atom has declared, and evaluators take that — never the tier of
whichever atom happens to be current, because an evaluator's confinement follows from its role, not from
its caller.

```rust
let build = task("prompts/implement.md").isolation(Isolation::Sandbox);   // ← this confines the EVALUATORS too
```

A context dir or a network allow-list needs EVERY atom confined: an `Isolation::None` agent atom is refused when the run
has either, and so is an atom whose agent's endpoint is not on the allow-list (the rule runs per atom). `.image("…")`
picks a container atom's image; under `Isolation::Container` the evaluators run in
`.evaluator_image()` (else `.image()`, else the base image), with the project read-only.

**Observe-only and inline.** `evaluator("lint").observe()` runs and records, but never decides: its
evaluation reads met (and vacuous, so it cannot regress the attempt), `evaluation.observed` is `Some(what it really said)`, and the ledger keeps
both. Use it to calibrate a new evaluator before it is enforced. An **inline evaluator** (a workflow file's
`postcondition: [{ evaluator: tests, inline: true }]`) runs inside the session: when the agent (Claude Code) tries to stop, the evaluator runs in the session, and one that is not met sends it back to
work, in the same session, with its reason; `Evaluator::max_blocks(n)` limits the blocks (default 3). An inline evaluator is a nudge, not the
contract: the same evaluator is asked at the attempt. A script, a command, a
rubric, a metric or a score evaluator can run inline; a native one cannot (the atom then runs without it and says so). The hook runs `rlt inline-hook`, so
`rlt` must be on `PATH`. `rlt observed` tallies what the observe-only evaluators of a project would have blocked. See [WORKFLOW_FILES.md](WORKFLOW_FILES.md#inline-evaluators--inline).

A program that declares no tier anywhere runs its evaluators unconfined, exactly as it runs its workers
unconfined. That is the default and it is the honest one — but if you sandbox the worker and not the
evaluators, the evaluator script is the way out, because a confined worker can rewrite `rlt/evaluators/*.sh` in
its own writable cwd.

---

### The ratchet and the attempt's history

The attempt's boolean rule protects `met`. A ratchet protects a NUMBER: a ratcheted evaluator's `value` may not
get worse than at the last kept attempt by more than its tolerance, or the attempt counts a regression and,
under `OnRegression::Rollback`, discards the span. Same engine, same body as a loop's
[`invariant.ratchet`](WORKFLOW_FILES.md#the-ratchet--numeric-no-regression):

```rust
let rlt = Relentless::open_with(".", Opts::default())?
    .ratchet("cc_p95", Ratchet::down(0.5))                        // lower is better, ±0.5
    .ratchet("mutation", Ratchet::up(1.0).baseline(71.0))         // higher is better, seeded
    .enter();
let implement = task("prompts/implement.md").postcondition("cc_p95").postcondition("mutation");
for _ in 0..20 {
    let _ = implement.run();        // asked in the atom ⇒ held by the ratchet at its attempt; a regression rolls it back
    let g = rlt.attempt_state();
    if g.consecutive_rollbacks >= 3 || g.oscillating(4) { break; }   // a loop's abort_if terms, in Rust
}
```

- **The reference** before the first keep is the seed, else the first value asked before the first
  atom; without either, the first kept attempt sets it. A kept attempt moves it; a rollback never does.
- **A ratcheted evaluator that errored or emitted no number never passes** — it rolls the span back.
- **`attempt_state()`** is what `ratchet_regressed`, `<evaluator>.ref`, `rollbacks`, `consecutive_rollbacks`,
  `no_improvements`, `no_changes` (and their `consecutive_` forms) and `oscillating` read in a loop.
  An atom that changed nothing is still an attempt: its rows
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
let rlt = Relentless::open_with(".", Opts::default())?.evaluators([cc, vulns, quality]).ratchet("cc_p95", Ratchet::down(0.5)).enter();
```

`MetricEvaluator` also takes `.combine(Combine::All)`, `.scope(Scope::Changed)` and `.min(..)`; `ScoreEvaluator` takes
`.scope(Scope::Path("work".into()))` (never `Scope::Changed`), and both take `Scope::ChangedIn { path, since }`:
the files of `path` changed since the Git ref `since` (an atom's own changes; a score of them has no incumbent,
and is vacuously met when nothing changed). `ScoreEvaluator::reports(script)` scores the build's reports too (see
`score.reports` in [WORKFLOW_FILES.md](WORKFLOW_FILES.md#evaluators-built-on-swe-metrics--metric-and-score)); a relative
`ScoreEvaluator` definition file is resolved against the project dir. A missing value fails closed exactly
as in a loop. When the run's tier is `container` (an atom with `Isolation::Container`),
swe-metrics runs in `.evaluator_image()` like every evaluator. Two differences: a program has no startup, so a
missing or incompatible `swe-metrics` shows as an ERRORED evaluation, not a refusal; and a program's run has no incumbent until its
first kept attempt — a score asked before that is computed without `--baseline`.

### Groups and the improvement rule

A [`Group`](WORKFLOW_FILES.md#evaluator-groups--k-of-n) names evaluators that measure one thing; `rlt.group(&g)` asks
every member (each through the same memoized cache as `evaluator(..).met()`) and returns a `GroupEvaluation` to
count over. The threshold lives where you branch, never on the group:

```rust
let quality = Group::new("quality", [evaluator("sonar"), evaluator("codescene"), evaluator("lizard")]);
let rlt = Relentless::open_with(".", Opts::default())?.merge_requires_improvement(true).enter();
for _ in 0..20 {
    implement.run()?;
    if rlt.group(&quality).at_least(2) { break; }                     // two of three
    if rlt.attempt_state().consecutive_no_improvements >= 4 { break; } // four sessions in a row that moved nothing
}
```

- **At the attempt, an evaluator asked ONLY through `group()` is verified with its group, net**: one member going
  met→unmet while another goes unmet→met is not a regression; a net loss is. An evaluator also
  asked by name is held to the per-evaluator rule. A program that never asks a group sees no
  change.
- **`merge_requires_improvement(true)`** — an attempt keeps a span only if an evaluator asked since the last
  attempt went unmet→met (a group: gained ground net) or a ratcheted evaluator moved the good way beyond its
  tolerance; otherwise it discards the span (`no_improvement`). That is **not** a
  rollback: `rollbacks` does not move, `no_improvements` / `consecutive_no_improvements` do. A regression
  under `OnRegression::Rollback` wins over it (`RolledBack`).

## Asking a human

One word, `gate`, one behaviour: **block until a human answers.** No timeout, no default — an idle process spends no
tokens, and waiting is cheaper than the machinery that avoids waiting.

```rust
gate("Deploy to prod?").run()?;                                        // met on "yes"; a "no" ends the run blocked
let i = gate("Which store?").choose(&["postgres", "sqlite"])?;        // -> usize  (closed set)
let v = gate("Which instance is prod?").input()?;                     // -> String (open set)
```

A human answers with `rlt answer <id> …` (`rlt status` lists open asks and their ids). For a yes/no or a `choose` ask the
value must be on the recorded list, so the CLI refuses anything else and a program cannot be handed a value it did not
offer — that is why `choose` exists next to `input`.

⛔ **The worker cannot reach these.** `rlt gate` records an ask and exits; only a program's author, at a call site they
wrote (or a workflow file's `gate`), can make the run wait. With no bound on the wait, that asymmetry is the only thing
standing between this and the interactive agent rlt replaces.

Four rules, and they are the whole design:

1. **A human's answer unblocks the ATOM; an evaluator still owns the EVALUATION.** Never let a "done" satisfy a goal —
   `while !evaluator("dns_ok").met()? { gate("Created the record?").run()?; }`.
2. **An answer may NAME a secret, never CONTAIN one.** `input` writes to the ask ledger and the next session's brief. Ask
   for the credential to be *placed*, and confirm with a yes.
3. **What the agent did is kept before a human touches the tree** — every atom is an attempt of its own.
4. **Set `work_time`, not just `wall_time`.** Ceilings keep firing while blocked, so an overnight question would otherwise
   consume a ceiling meant to measure the agent's effort. `work_time` excludes human wait; `wall_time` is a genuine
   end-to-end deadline.

`rlt stop` and Ctrl-C interrupt a wait — the bus is drained on every poll — which is why no timeout is needed to escape a
question nobody will answer. `block(reason)` is the end with a reason: the run stops there, blocked (exit 3), the reason
in its report.

## Workflow building blocks (`relentless::workflow`)

The library calls the executor makes, for a program that wants a process of named atoms — a script, an agent's work verified by a
critic and repaired, a condition, a human's approval — with its history, re-entry and repair. `relentless::workflow` has them, built on the calls above (no second
execution model). An atom's **key** (its step in the run) is the first word of its name (`"2.5"` of `"2.5 Resolve bindings"`).

```rust
use relentless::prelude::*;
use relentless::workflow::{self, Flow, Run, Assignment, Roles};

fn main() -> std::process::ExitCode {
    workflow::run(drive)                       // starts the run again where the repair sent it (--from, --note)
}

fn drive() -> Outcome {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let roles = Roles::load("roles.yaml".as_ref(), &["worker", "critic"])?;
    let flow = Flow::new(Relentless::open_with(".", Opts::default())?, Run::from_args(&args)?)
        .history("reports/steps.jsonl")        // default rlt/private/steps.jsonl; a tracked path is committed
        .own(["task.md"])                      // what --reset never takes back
        .on_failure(roles.atom("worker", "repair", "/abs/repair.md"), 3);
    flow.script_atom("1 Fetch", &Evaluator::script("fetch", "scripts/fetch.sh"))?;
    let design = Assignment::new(roles.atom("worker", "2 Design", "/abs/design.md"))
        .check(Evaluator::script("design-ok", "evaluators/design.py"))
        .critic(roles.evaluator("critic", "design-review", "/abs/design-review.md"))
        .repairs(2);
    if let workflow::Outcome::Accepted(point) = flow.assign(&design)? {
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
| `flow.assign(&Assignment)` | an agent atom with its checks: `Assignment::new(atom)` `.check(j)` (several, in order) `.critic(j)` `.critic_context(t)` `.repairs(n)` `.first(script)` `.inputs(paths)` `.outputs(paths)` `.section(text)` `.voices(roles)`; returns `Outcome::{Done, Refreshed, Unchanged, Accepted(point), Unmet(why), NotReached}` |
| `flow.approval(name, doc, question, decisions, inputs)` | a human approves `doc`, writing their decisions first; after a re-entry before it, unchanged inputs (else the document): `refreshed`, the approval stands without asking |
| `flow.reenter(key, note)` | the driver itself sends the run back with a decision: it ends this run and starts it again at an atom the run has seen, with `note` and `--decided`, as after a proposal a human said yes to (counts as a re-entry, recorded `reentry`); e.g. a decision taken at an approval that an earlier atom's result doesn't carry yet |
| `workflow::run(drive)` | the exit of `#[relentless::main]`, then starts the run again at the atom the repair or `reenter` chose, with its note |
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
let rlt = Relentless::open_with(".", Opts { resume: true })?.enter();
```

Every completed call appended a line to `rlt/private/calls.jsonl`, and on resume the same calls are
answered from that file — no worker, no ruler, no git, no tokens. **Your program is not serialized and
does not need to be:** it runs from the top and its own `if`/`for` walk it back to where it stopped,
because identical inputs produce identical branches.

⚠ **Fast-forward reaches back only as far as the last attempt that was kept.** Everything
after it is discarded and re-executes. That is not conservatism: an agent's session *stages*, so until
its attempt lands it the work is on a per-run branch the ledger cannot describe — replaying such an atom
as "done" would leave the next session building on an orphaned ref. rlt prints exactly what it
drops.

Three consequences worth designing around:

- **Side effects outside rlt re-execute.** A `println!`, a file write or an HTTP POST in your
  program happens again during replay. Put once-only effects behind an rlt call (`log`, `info`,
  `ask`, `block` are all recorded) or make them idempotent.
- **An answered `gate`/`block` after the last kept attempt will ask again**, and the original answer
  is not recoverable — the one resume cost paid by a person rather than by tokens. Gate before you ask
  if that matters; rlt prints exactly which human calls it dropped.
- **Don't branch on the clock, `rand`, or an env var.** Anything derived from an `Evaluation` or an
  `Outcome` is safe by construction; anything else can send the replay down a different path,
  and rlt will refuse rather than guess — a call that does not match the record aborts the resume
  naming both sides.

## Forks: parallel work

Work that doesn't depend on each other can run at once: `par([a, b])` runs workflows as lanes, each in a worktree of its
own, and joins them all. For more (the best of several tries, a pool), a program forks its run (`Relentless::fork`/`merge`,
a direct-Rust API). The parallelism is plain Rust (`rayon`, `std::thread::scope`, a thread
pool, tokio's blocking pool: `Relentless` is `Send + Sync`); what the engine adds is the one thing Rust can't know: two agents in
one folder overwrite each other's files and git branch. So each parallel piece of work gets **a copy of the project of its own**,
and its result comes back through git:

- `rlt.fork()?` is a new `Relentless` in a worktree of its own, on a branch of its own cut from what `rlt` has kept. It has `rlt`'s
  settings and is a full run: it works in its worktree, attempts, verifies, and forks again.
- `rlt.merge(fork)?` merges the fork's branch into `rlt`'s (`git merge --no-ff`, subject `rlt: merge fork <name>`) and returns the
  merge commit. A conflict is aborted and comes back as `Fatal::Conflict { branch, files }`; `rlt` is as it was and the branch is kept.
- A fork that is **dropped** instead of merged is **discarded**: its worktree goes, its branch stays.

```rust
let rlt = Relentless::open_with(".", Opts::default())?.enter();
// different work at once, each in a fork of its own (a fork's `dir()` is its worktree), merged in the order you choose
let (guide, slides) = (rlt.fork()?, rlt.fork()?);
let (a, b) = rayon::join(|| write_guide(guide.dir()), || write_slides(slides.dir()));
a?; b?;
rlt.merge(guide)?;
rlt.merge(slides)?;
```

A term's `par([a, b])` (and an `each` with `lanes`) uses lanes instead: each item runs in a git worktree of its own and is
joined in the listed order (one merge commit each, `rlt: join <id> <key>`). `examples/forks.rs` runs these with plain functions (`rayon::join`, `std::thread::scope`, the best of three, a pool). The rules:

1. **A program forks and merges on the thread that owns the run**, in the order its code has. A fork is named by the number its call has in the run's ledger (`4`; a fork of the fork `4` is `4-2`), which is how a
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
   them at its next boundary, as a run does); a fork's `gate` and `block` questions are in the run's list of asks, marked
   `[fork <name>]`, so `rlt answer` and `rlt status` see them; `rlt/private/lanes.json` (shown by `rlt status`) lists the forks. What
   the forks spend counts toward the run's `limits`, a rate limit one meets holds back the others, and the run's report adds up what
   the forks reported (one line, atom `forks`, in its `session_log`).
6. **Resume.** A fork that was merged or dropped replays from its saved ledger (`rlt/private/forks/<name>/`) with no agent call; one
   that was still running continues after its last kept attempt. The forks' spend is kept in `rlt/private/forks/spend.json`, so a
   resumed run's ceilings count what they spent before; work run again after a resume counts twice, which errs on the safe side.

Not there yet: forks on another machine from Rust (use a lane's `lanes.target`), and ending one fork from code.

## Modules

A module names, versions and ships workflows; its exports are terms other workflows import (`docs/WORKFLOW_FILES.md`,
"Modules"). In Rust a `Module` is built in code or loaded from its folder (`module.yaml`), given to the run with
`.modules([..])` (a workflow file's `modules:`, the workflow's direct dependencies), and an export is imported by its name
`<module>.<export>`:

```rust
use relentless::prelude::*;

let greet = Module::new("greet", "0.1.0", "modules/greet")         // its files (prompts, scripts) resolve in this folder
    .export("hello", task("prompts/hello.md").postcondition("greeted"))   // `{{ who }}` in its prompt: a `with` variable
    .export_file("stamp", "stamp.yaml");                               // a workflow file of the module (`#atom`: one of its atoms)
let app = Module::load(Path::new("modules/app"))?;                     // module.yaml: name, version, dependencies, exports

let _rlt = Relentless::open_with(".", Opts::default())?.modules([greet, app]).enter();
let hello = import("greet.hello").with("who", "the team")
    .slots(Slots::default().postcondition("polite"));                   // the `postcondition` slot: the caller's
(hello >> import("app.sign")).run()?;
```

- **`.with(name, value)`** binds a variable for the imported workflow while it runs (prompt files render it); the run's
  own variables are back after it.
- **Slots** are the export's parameters, filled by its caller (any caller: a test harness too). `Slots::default().postcondition(check)` fills the
  one kind built, the `postcondition` slot: the check is added to the export's postcondition, resolved in the caller's
  scope. On an export that is an atom it joins the atom's own (its
  rounds go on until it holds); on a combinator it is asked after the combinator, which is unmet when it is.
- The export's term is resolved when it runs: its module's named atoms inlined, its paths rebased to
  the module's folder (an evaluator a module names bare is its `evaluators/<name>.sh`), its own imports resolved in its
  module's scope. **Rule 1**: the run imports only from the modules given to it, a module only from its
  `dependencies` (a dependency none of them is named after is loaded from its path). **Rule 2**: no cycle. Breaking one,
  or naming an unknown module or export, is an `Err` of the run and an error of
  [`check`](#checking-a-workflow), which checks the imported atoms' `reads` and `writes` where the import stands.
- The lookup is an exact name among the declared modules (`Modules::lookup`).

### Checking a workflow

`w.check()?` reads a workflow without running it — the same function `rlt check` runs on a file
(`relentless::check::term::workflow`, [`docs/WORKFLOW_FILES.md`](WORKFLOW_FILES.md#what-rlt-check-verifies-on-the-term)):
every `reads` traced to what the workflow reads from outside (the `reads` of its outermost `seq`, or an atom's own) or to
an earlier atom's `writes`, the `writes` of `par` branches (and an `each`'s lanes) held apart, every condition parsed and
each evaluator name resolved as a run resolves it. Each `Finding` has a `severity` (`Error`, `Warning`) and a `problem`
with its dotted path (`workflow.seq[1].script.reads[0]`):

```rust
let w = seq([script("scripts/plan.sh").writes("plan.md"), task("prompts/build.md").reads("plan.md").writes("src/**")])
    .reads("task.md");                                        // what the workflow takes from outside
let errors: Vec<_> = w.check()?.into_iter().filter(|f| f.is_error()).collect();
assert!(errors.is_empty(), "{errors:?}");
```

The rest of an atom's contract is checked at run time, by the same rules as `rlt run` (`docs/WORKFLOW_FILES.md`,
"Contracts at run time"): an unmet precondition ends the run before the atom runs; the postcondition's checks are asked in
order and the first unmet one decides (cheap checks first keep the `&&` cost gate); `writes` (what it changed since HEAD at
its start; a file git ignores, rlt's `rlt/` and a file already changed are not its writes), `invariant.conditions` (met at
its start: stays met) and `invariant.ratchet` hold after its work, and a broken part makes the atom unmet.
`invariant.protected` is the atom's write-deny; an atom's own `invariant.no_regression` is refused (the run's rule is
`Relentless::on_regression`). Every key of an atom applies here as in a file (a critic, a review, a gate's `owner`).

## Two rules that are easy to get wrong

**An evaluator's `met` must mean GOOD.** The attempt's regression rule is *"was met, now unmet"*, which only means
"worse" under that convention. An inverted detector (met-when-bad, like the shipped `stalled`) has to be inverted before
a program uses it.

**An unmet workflow is an `Err`.** `?` stops the program at the first workflow that was not met, which is what direct
style wants; a program that goes on after one matches `Err(Fatal::Unmet(_))` and passes every other ending on.

---

## Where to look next

| | |
|---|---|
| `examples/demo.rs` | the smallest program four ways: a task until its evaluators hold, or else a block, then a gate |
| `examples/workflow.rs` | the surface in use — atoms, the three evaluator kinds, the `&&` cost gate, run settings |
| `examples/algebra.rs` | `examples/graph.rs`'s flow as a term: `task(..) \| task(..) \| task(..)` |
| `examples/gate.rs` | every human-in-the-loop case on `gate` |
| `examples/selfimprove.rs` | a program that improves the tool that runs it, and the hazards that come with it |
| `examples/workflow.yaml` | a workflow file whose goal is a top-level `until`, with an honest list of what it loses |
| `docs/WORKFLOW_FILES.md` | every key of a workflow file |

<h1 align="center">
  <img src="assets/logo.png" width="170" alt="Relentless: a macaw inside a loop arrow"><br>
  Relentless
</h1>

<h3 align="center">The Agentic Workflow Engine</h3>
<p align="center"><strong>that doesn't stop until the job is truly done.</strong></p>

<p align="center">
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-2a9d8f?style=flat-square"></a>
  <img alt="Version 0.8.1" src="https://img.shields.io/badge/version-0.8.1-e76f51?style=flat-square">
  <img alt="Built with Rust" src="https://img.shields.io/badge/built_with-Rust-264653?style=flat-square&logo=rust&logoColor=white">
  <img alt="Workflows in Rust or YAML" src="https://img.shields.io/badge/workflows-Rust_or_YAML-e9c46a?style=flat-square&labelColor=555">
  <img alt="Agents: Claude Code, Codex, Copilot" src="https://img.shields.io/badge/agents-Claude_Code_%2B_Codex_%2B_Copilot-f4a261?style=flat-square&labelColor=555">
  <img alt="Platforms: macOS, Linux" src="https://img.shields.io/badge/platforms-macOS_%7C_Linux-457b9d?style=flat-square">
</p>

**Relentless** is a **workflow engine** for (coding) agents - but not only for coding. It runs agentic **workflows** (branching, loop, forking, ...), e.g. a bug fix, a migration, a whole business
process, written in Rust, or in YAML as one workflow-file form: a term of atoms and combinators. Coding agents (Claude Code, Codex CLI, GitHub Copilot CLI, …) do the work, **evaluators** they can't fool decide when it is
done, and humans decide only where they must via human-in-the-loop (HiL). A long-running agentic job, written as a workflow (simple loop or, more generally a graph), therefore ends only when the job is *truly* done.

<p align="center">
  <img src="assets/intro.png" width="860" alt="Relentless keeps a loop going: agents do the work, evaluators decide when it is done and send it back with the reason when it is not, and humans decide only where they must">
</p>

More sophisticated use cases include autoresearch (e.g. with Lean as evaluator), large-scale software transformations (e.g. with software & architecture quality and unit test & user journey evaluators) and any arbitrarily complex workflow (with custom evaluators).

## Why Relentless

- **Agents usually grade their own homework.** "Done" is whatever the last message said, and it is often wrong.
- **Long work stalls.** The context fills up, the agent stops one step short, and you end up typing "continue" into a terminal.
- **Relentless takes "done" out of the agent's hands.** The workflow around the agent is code: evaluators the agent can't run
  or edit decide, an evaluator that isn't met sends its reason back for another attempt, and a human approves only where it matters.

## Features

Relentless drives a loop: agents work, evaluators decide, and a failed attempt goes around again. The workflow around that loop
can branch, run in parallel and remotely, and wait for humans:

<p align="center">
  <img src="assets/features.png" width="1000" alt="Relentless in the middle of a ring: a task goes to agents (in parallel lanes, local, over ssh or in containers), then to evaluators; when not all are met the reason goes back, with a stronger agent or the repair; when met a human approves where it matters, an if condition picks the next steps, and the workflow ends done">
</p>

- **Evaluators decide.** Scripts, rubrics for an agent to grade, metrics such as complexity and coverage, and conditions like
  `until: "tests AND docs"`. They are committed in git, and a change a worker makes to one is rolled back.
- **Workflows in Rust, or in YAML as a term.** In Rust any control flow is possible. A YAML workflow file is one form: a
  term of atoms (agents, scripts, gates) combined by `seq`, `until`, `when`, `choice`, `par`, `each` — a loop (one job,
  repeated until verified) or a process (phases, human gates, `each` over a list), and `rlt run <file>` runs either.
  [More](#workflows-in-rust-or-in-yaml)
- **A fresh session for every attempt**, on its own git branch: kept when verified, rolled back when not. No context rot.
- **Humans where they must.** A gate waits for an answer (`rlt answer`, or the web UI), and what the human decides goes
  back to the step that wrote the document.
- **Parallel by design.** Items, or different steps, at once, each in a worktree of its own: on this machine, over ssh or in
  containers. In Rust, `fork()` and `merge()` with rayon or plain threads.
- **Any agent.** Claude Code, Codex and Copilot CLI; Gemini, OpenCode, Qwen Code and Pi (experimental); or any CLI you describe
  in a few lines.
- **Resume from anywhere.** Every call is recorded: a crash, a stop or a rate limit costs no tokens to continue from.
- **Ladders and a repair.** A cheap agent first, a stronger one when it fails; a failed step has its cause found and
  repaired, is re-entered at an earlier step, or goes to a human.
- **Confined.** Per step: the agent's own permissions, an OS sandbox, or a container with an egress allow-list; paths a worker
  may read but never change.
- **Testable without tokens.** Scenarios play a whole workflow with scripted agents.
- **Observable.** A live TUI, a web UI with the workflow map, reports and timelines, `rlt status --json`.

## How it works

**The problem.** You ask an agent to make the failing tests pass. It edits some files and says *done*, and two tests still
fail. Or it runs out of context halfway, and you type "continue" until you give up. Nobody checks the agent's word, and nobody
keeps it going.

**The solution.** Put a workflow around the agent. Relentless starts it in a fresh session on its own git branch, then **runs
the evaluators itself**: the agent can't run or edit them. A step's evaluators, together with the paths it may not change, are
its **contract**. The agent isn't asked to keep it: Relentless enforces it at the **attempt**. Work that meets the contract is
merged; work that doesn't is rolled back, and the reason goes back for another attempt. Where a human should look (a design, a
release), a gate waits for an answer. Steps chain into a workflow, and the workflow ends only when it is truly done.

## Workflows: in Rust, or in YAML

Relentless is Rust. A workflow is a Rust program on the engine's calls (`run`, `evaluate`, `attempt`, `rollback`, `gate_*`, `fork`, `merge`, `block`)
and its building blocks, with any control flow: `if`, best of N, cycles, work in parallel. A YAML **workflow file** says it as
data, in one form: its `workflow:` is a **term** — atoms (an agent's work, a script, a human's gate, …) combined by `seq`,
`until`, `when`, `choice`, `par`, `each` — and `rlt run <file>` runs it. In Rust the same term is a value too
(`relentless::algebra`: `seq`, `until`, `choice`, `>>`, `|`, any Rust function as an atom), run by `rlt.run_workflow(&term)`.
Everything a workflow file says, Rust can say too; the reverse is not true.

| | **Rust** | **YAML: the loop shape** | **YAML: the process shape** |
|---|---|---|---|
| What it is | any control flow | one job, repeated until verified | phases of atoms, in order |
| Written as | a program on `relentless::driver` and `relentless::workflow` | `workflow: { until: …, do: … }` | `workflow: { seq: [phases] }` |
| Run with | your binary | `rlt run <file>` | `rlt run <file> <project>` |
| Pick it when | what happens next depends on results: `if`, best of N, cycles | one job has one definition of done | a pipeline needs gates, lists of items, choices of tries |

A workflow file can have any name (`fix_loop.yaml`, `release_process_v3.yaml`); the shape of its term decides which engine
runs it. All three examples below solve one small problem: a project has a bug. `add.py` should print the sum of
1 and 2, and it prints 2. The job is to have an agent fix it and to **prove** that it is fixed.

The proof is an evaluator, a script that runs the program and prints an evaluation as its last line. This is all an evaluator needs to
be (`evaluators/tests.sh`; the Rust program and the workflow file below read it from `rlt/evaluators/`):

```sh
#!/bin/sh
# A script evaluator: it runs the program and prints one JSON line, the evaluation. Relentless runs it, never the agent.
out=$(python3 add.py 2>&1)
if [ "$out" = "3" ]; then
  printf '{"met": true, "rationale": "add.py prints 3"}\n'
else
  printf '{"met": false, "rationale": "add.py printed: %s (expected 3)"}\n' "$out"
fi
```

### 1. Any workflow, in Rust

What happens next can depend on what the results were: run the slow evaluator only when the quick one passes, try three
approaches at once and keep the best, go back when a human says so. In Rust any `if`, `for`, `match`, thread pool or library
works the same way, and the engine still gives every step its fresh sessions, evaluators, resume and human gates.

<p align="center">
  <img src="assets/kind-graph.png" width="1000" alt="A graph workflow in Rust: an agent analyzes the change, an if decides between three parallel tries and a quick fix, a verified-or-not condition leads to a merge and done or to a human, whose decision goes back to the start">
</p>

For the bug: three agents try at once, each in a worktree of its own. The first try that meets a quick evaluator and then a slow
one is merged and the others are dropped; when none passes, a human is asked (`examples/graph.rs`):

<!-- example: examples/graph.rs -->
```rust
use rayon::prelude::*;
use relentless::prelude::*;

fn main() -> std::process::ExitCode {
    relentless::driver::run(|| {
        let mut rlt = Relentless::open(".")?;
        let quick = Evaluator::script("tests", "rlt/evaluators/tests.sh");
        let slow = Evaluator::script("no-literal", "rlt/evaluators/no_literal.sh");   // in a real project: the full suite
        let fix = Atom::new("fix").prompt("Fix add.py so that `python3 add.py` prints 3 by adding the numbers. Change only add.py.");

        // fan out: three tries at once, each in a worktree of its own
        let tries = [rlt.fork()?, rlt.fork()?, rlt.fork()?];
        tries.par_iter().for_each(|t| {
            let _ = t.run(&fix).and_then(|_| t.attempt());
        });

        // fan in: keep the first try that passes, drop (discard) the others
        match tries.into_iter().find(|t| t.evaluate(&quick).met() && t.evaluate(&slow).met()) {
            Some(best) => {
                rlt.merge(best)?;
            }
            None => rlt.block("none of three tries passed: a human is needed")?,
        }
        Ok(())
    })
}
```

### 2. A loop, in YAML

One job, repeated until its evaluators are met: the agent works in a fresh session, the evaluators run, and when they are not all
met the reason goes back for another lap.

<p align="center">
  <img src="assets/kind-loop.png" width="1000" alt="A loop workflow: a task goes to an agent in a fresh session, then to the evaluators, the step's contract; at the attempt, met means done, and not met sends the reason back to the agent, or gives up when a budget is spent">
</p>

**In YAML**, two lines in a file of any name, here `rlt/loop.yaml` (the evaluator next to it is `rlt/evaluators/tests.sh`):

```yaml
atoms: { worker: { prompt: "Fix add.py so that `python3 add.py` prints 3. Change only add.py." } }
abort_if: "over_iterations"
workflow:
  until: "tests"
  do: worker
```

```bash
rlt run rlt/loop.yaml
```

**In Rust**, the same loop (`examples/fix_add.rs`):

<!-- example: examples/fix_add.rs -->
```rust
use relentless::prelude::*;

fn main() -> std::process::ExitCode {
    relentless::driver::run(|| {
        let rlt = Relentless::open(".")?;
        let tests = Evaluator::script("tests", "rlt/evaluators/tests.sh");
        let fix = Atom::new("fix").prompt("Fix add.py so that `python3 add.py` prints 3. Change only add.py.");

        let mut news = "This is the first attempt.".to_string();
        for attempt in 1..=5 {
            rlt.check_limits()?;
            rlt.run(&fix.clone().news(news))?;      // a fresh agent session, staged on its own branch
            let evaluation = rlt.evaluate(&tests);      // Relentless runs the evaluator, never the agent
            if evaluation.met() {
                rlt.attempt()?;                         // the attempt: the work is kept (the branch is merged)
                return Ok(());
            }
            news = format!("Attempt {attempt} did not pass: {}", evaluation.rationale);   // the reason goes back
        }
        rlt.block("add.py is still wrong after five attempts: a human is needed")?;
        Ok(())
    })
}
```

### 3. A process, in YAML

Phases of steps, each held to its contract: an agent step with evaluators and a review by a second agent, a script, a human's
gate, the same steps for every item of a list, in parallel lanes. A step that fails goes to the repair.

<p align="center">
  <img src="assets/kind-process.png" width="1000" alt="A process workflow: phase one builds with a script, two agent steps that each run until their evaluators and a critic are met, and a human's approval; phase two runs each item in a parallel lane, then a script, then done; a human's no re-enters the step that wrote the document">
</p>

For the bug, the process is: an agent fixes it, a second agent reviews the fix, and a human approves.

<p align="center">
  <img src="assets/example.png" width="1000" alt="The example workflow: Claude Code fixes add.py, an evaluator checks that it prints 3, Codex reviews the change, a human approves; whenever one of them says no, the reason goes back and a new session starts">
</p>

```
my-project/
  add.py                  print(1 + 2 - 1)               # wrong on purpose
  tools.yaml              worker: claude · critic: codex  # which agent works, which one reviews
workflow/
  process.yaml            the workflow, below
  prompts/fix.md          what the agent is told: "Fix add.py so that python3 add.py prints 3. Change only add.py."
  evaluators/tests.sh      the evaluator, above
  evaluators/fix-review.md the rubric the reviewing agent grades against
```

**In YAML** (`examples/hello/process.yaml`):

```yaml
roles: { file: tools.yaml }            # in the project: which agent works (the worker) and which one reviews (the critic)
run: { history: reports/steps.jsonl }     # the record of what ran, kept in git
workflow:
  seq:
  - id: build
    name: Build
    seq:
    - agent:                           # the agent is told what to do by prompts/fix.md
        id: fix
        name: Fix add.py
        postcondition: [evaluators/tests.sh]   # must be met: a script whose last output line is {"met": …, "rationale": …}
        review: true                   # a second agent grades the result against evaluators/fix-review.md
    - gate:
        id: approve
        name: Human approval
        doc: add.py                    # what the human reads
        question: "Approve the fix to add.py?"
```

```bash
rlt run workflow/process.yaml my-project
```

The agent works in a fresh session on its own branch. Then Relentless runs `evaluators/tests.sh` itself; if it isn't met, the
reason goes back to the agent for another attempt, and the work is not kept until it is. A second agent reviews. Then the run
stops at the gate, shows you `add.py`, and waits for your answer (`rlt answer`, or the web UI).

**In Rust**, the same process on the building blocks the process runner is made of (`examples/process_flow.rs`):

<!-- example: examples/process_flow.rs -->
```rust
use relentless::prelude::*;
use relentless::workflow::{self, Flow, Roles, Run, Task};
use std::path::Path;

fn main() -> std::process::ExitCode {
    workflow::run(drive)
}

fn drive() -> Result<(), Fatal> {
    let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello");   // the workflow's prompts/ and evaluators/
    let args: Vec<String> = std::env::args().skip(1).collect();
    let roles = Roles::load("tools.yaml".as_ref(), &["worker", "critic"])?;     // which agent works, which one reviews
    let flow = Flow::new(Relentless::open(".")?, Run::from_args(&args)?).history("reports/steps.jsonl");

    let fix = Task::new(roles.step("worker", "1 Fix add.py", home.join("prompts/fix.md").display().to_string()))
        .check(Evaluator::script("tests", home.join("evaluators/tests.sh")))       // must be met
        .critic(roles.evaluator("critic", "fix-review", home.join("evaluators/fix-review.md")))   // a second agent reviews
        .repairs(2);
    flow.task(&fix)?;
    flow.approval("2 Approve", "add.py", "Approve the fix to add.py?", "decisions.md", &[])?;   // a human decides
    Ok(())
}
```

**Try it without tokens.** A scenario plays the YAML process with scripted agents:

<!-- check -->
```bash
rlt run examples/hello/process.yaml --scenario examples/hello/scenario.yaml --projects examples/hello/projects
```

Same evaluators, fresh sessions, attempt, resume and gates in Rust and in both YAML forms
([the Rust API](docs/RUST_API.md), [YAML workflow files](docs/WORKFLOW_FILES.md)).

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/ssenge/Relentless/main/scripts/install.sh | sh
```

Or from source: `cargo install --git https://github.com/ssenge/Relentless relentless`. You need `git` and one coding agent
CLI that can run headless: [Claude Code](https://claude.com/claude-code),
[OpenAI Codex](https://developers.openai.com/codex/cli) or [GitHub Copilot](https://github.com/github/copilot-cli).

```bash
rlt doctor     # the agents are on PATH; `rlt doctor <file>` also checks what a workflow file asks of them
```

→ [All install options](docs/INSTALL.md) · [choosing an agent](docs/GUIDE.md#choosing-an-agent)

## Evaluators

An evaluator decides whether one goal is met. It is the Definition of Done, made executable.

- **Script evaluators.** Any script that prints an evaluation as the last line of its output:
  `{"met": true, "rationale": "17 of 17 tests pass"}`. A value and a target make it a number the ratchet can hold.
- **Rubric evaluators.** A `.md` file is a rubric; an agent grades the work against it and answers with the same evaluation.
  Use one where only judgement can decide, and keep the rubric narrow.
- **Declared evaluators.** A command met by its exit code, a metric of the code (complexity, coverage, duplication) with
  a bound, or a template a document must follow.
- **Yield.** `yield_after: n` bounds an attempt that may never be met: it decides for its first `n` unmet evaluations, then gives way (and the
  shortfall goes to the next gate's open points), so no run loops or halts on it.
- **Observe-only.** `observe: true` runs a new evaluator and records what it says, but never lets it decide: calibrate it
  against real work (`rlt observed` counts how often it would have blocked; you decide whether it was right) before it is enforced.
- **Inline evaluators.** `inline: true` also runs an evaluator when a Claude Code worker tries to stop: one that is not met sends it back to
  work in the same session, with the reason. It is a nudge; the evaluator still runs at the attempt, which is the contract.
- **Conditions.** `until: "tests AND docs"` says what *done* means; `abort_if` says when to give up. A ratchet turns
  "never worse than the last kept result" into an attempt.

Evaluators are committed with the project. If a worker changes one, the change is rolled back. Together with the paths a
step may not change, they are its **contract**, enforced at the **attempt**, not left to the agent's word. Evaluators run in the run's
isolation, their evaluations are cached on the content they saw, and the agent never decides that it is done.

→ [Writing evaluators](docs/GUIDE.md#building-evaluators) · [every key of a workflow file](docs/WORKFLOW_FILES.md)

## Workflow files

A YAML workflow file is one form: run-level settings and `workflow:`, a term. A term of the loop shape (a top-level
`until`) runs on the loop engine, a `seq` of phases on the process runner; `rlt run <file>` runs either and
`rlt check <file>` checks it without running, naming every place a term is not interpretable yet. The term's nodes:

| Term | What it does |
|---|---|
| `script` | runs a command; its evaluation is the step's |
| `agent` | an agent's task, with its `postcondition` (evaluators), a `review` (a critic agent) and `max` rounds |
| `gate` | a human approves a document; their decisions go back to the atom that wrote it |
| `seq` | terms in order (with an `id` and a `name`: a phase) |
| `until` | a term again and again until a condition holds, at most `max` times |
| `when` | a term only when a condition holds |
| `each` | the same atoms once per item of a list (at once with `lanes:`) |
| `par` | different atoms at once, each as a lane in a worktree of its own |
| `choice` | tries of one agent atom, first to last (a cheap agent first, a stronger one when it fails) |
| `exam` | an examinee, a grader and a repairer, in rounds |

Around the atoms: a **repair** that
finds the cause of a failed step and repairs it in place, re-enters an earlier step or asks a human, **re-entry** with
a decision, hooks, an evaluation cache, and **scenarios** that play the whole workflow with scripted agents (no tokens) so
control flow can be tested.

→ [Workflow files](docs/WORKFLOW_FILES.md) · [`examples/process/`](examples/process/)

## Running it

- `rlt dashboard`: the live TUI. `rlt serve`: a web UI with the workflow map, open asks, the reviews and the report.
- `rlt show <file> --report timeline <project>`: what ran, when, and what each step cost.
- **Resume:** `--resume` continues an interrupted run from its call ledger without re-spending a token. A stop
  (`rlt stop`, Ctrl-C) keeps the work.
- **Rate limits:** a limited agent makes the run wait for the reset (`rlt send wake` ends the wait), and it never
  burns attempts on the wait.
- `rlt status --json` gives programs the run's state; `rlt answer` answers an open ask from any shell.

## Agents and where they run

| Agent | `agent:` | Notes |
|---|---|---|
| Claude Code | `claude` | the default; usage and cost reported |
| OpenAI Codex | `codex` | |
| GitHub Copilot CLI | `copilot` | |
| Gemini CLI, OpenCode, Qwen Code, Pi | `gemini`, `opencode`, `qwen`, `pi` | experimental presets of the command harness; so is any CLI you describe under `agents:` |

**Parallel work.** Items of an `each` can run at once (`lanes: { max: 4 }`), and so can different atoms (`par`): each as
a lane in a worktree of its own, joined in order, on this machine, on another or in a container (`target: { kind: ssh | container |
command }`). See [WORKFLOW_FILES.md](docs/WORKFLOW_FILES.md#parallel-lanes). In Rust there is no scheduler to learn: `rlt.fork()` gives you an
instance in its own worktree, you run it with `rayon` or `std::thread`, and `rlt.merge(fork)` brings its work back
([the Rust API](docs/RUST_API.md#forks-parallel-work), [`examples/forks.rs`](examples/forks.rs)).

A worker's confinement is one of three **isolation** tiers, set per step:

| Tier | What it is |
|---|---|
| `none` | the agent's own permission model |
| `sandbox` | an OS jail (Seatbelt on macOS, bubblewrap on Linux): writes only to the project and the temp folder |
| `container` | Docker or Podman, with an egress allow-list |

→ [Adding an agent](docs/BACKENDS.md) · [isolation](docs/WORKFLOW_FILES.md)

## Learn more

| | |
|---|---|
| [docs/README.md](docs/README.md) | the map of the docs |
| [docs/GUIDE.md](docs/GUIDE.md) | the full walkthrough |
| [docs/WORKFLOW_FILES.md](docs/WORKFLOW_FILES.md) | YAML workflow files, a loop or a process: every key, steps, evaluators, ladders, the repair, scenarios |
| [docs/RUST_API.md](docs/RUST_API.md) | the Rust API: steps, evaluators, forks, resume |
| [docs/BACKENDS.md](docs/BACKENDS.md) | adding an agent backend |
| [docs/CONCEPTS.md](docs/CONCEPTS.md) | the ideas behind it |
| [AGENTS.md](AGENTS.md) | the reference for an agent working on this repository |

## Where it comes from

The [Ralph loop](https://ghuntley.com/ralph/) showed that a fresh agent session in a deterministic outer loop beats one
long conversation. Relentless adds the missing half, that the agent never decides it is done, and builds on it:
**Loop Engineering** (the loop is code, not a conversation), **Graph Engineering** (a loop laps in a fixed order; a graph
chooses) and **Agentic Workflows as Code** (the workflow is a reviewable artifact). → [docs/CONCEPTS.md](docs/CONCEPTS.md)

## Licence

MIT

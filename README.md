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
  <img alt="Platforms: macOS, Linux, Windows" src="https://img.shields.io/badge/platforms-macOS_%7C_Linux_%7C_Windows-457b9d?style=flat-square">
</p>

**Relentless** is a **workflow engine** for (coding) agents - but not only for coding. It runs agentic **workflows** (branching, loop, forking, ...), e.g. a bug fix, a migration, a whole business
process, written in Rust, or in YAML for the two simple cases (a loop, a process). Coding agents (Claude Code, Codex CLI, GitHub Copilot CLI, …) do the work, **verifiers** they can't fool decide when it is
done, and humans decide only where they must via human-in-the-loop (HiL). A long-running agentic job, written as a workflow (simple loop or, more generally a graph), therefore ends only when the job is *truly* done.

<p align="center">
  <img src="assets/intro.png" width="860" alt="Relentless keeps a loop going: agents do the work, verifiers decide when it is done and send it back with the reason when it is not, and humans decide only where they must">
</p>

More sophisticated use cases include autoresearch (e.g. with Lean as verifier), large-scale software transformations (e.g. with software & architecture quality and unit test & user journey verifiers) and any arbitrarily complex workflow (with custom verifiers).

## Why Relentless

- **Agents usually grade their own homework.** "Done" is whatever the last message said, and it is often wrong.
- **Long work stalls.** The context fills up, the agent stops one step short, and you end up typing "continue" into a terminal.
- **Relentless takes "done" out of the agent's hands.** The workflow around the agent is code: verifiers the agent can't run
  or edit decide, a verifier that isn't met sends its reason back for another attempt, and a human approves only where it matters.

## Features

Relentless drives a loop: agents work, verifiers decide, and a failed attempt goes around again. The workflow around that loop
can branch, run in parallel and remotely, and wait for humans:

<p align="center">
  <img src="assets/features.png" width="1000" alt="Relentless in the middle of a ring: a task goes to agents (in parallel lanes, local, over ssh or in containers), then to verifiers; when not all are met the reason goes back, with a stronger agent or the task force; when met a human approves where it matters, an if condition picks the next steps, and the workflow ends done">
</p>

- **Verifiers decide.** Scripts, rubrics for an agent to grade, metrics such as complexity and coverage, and conditions like
  `done_if: "tests AND docs"`. They are committed in git, and a change a worker makes to one is rolled back.
- **Workflows in Rust, or in YAML for two simple cases.** In Rust any control flow is possible. A YAML file holds a loop
  (one job, repeated until verified) or a process (phases, steps, human checkpoints, `each` over a list), and `rlt run <file>`
  runs either. [More](#workflows-in-rust-or-in-yaml-for-two-simple-cases)
- **A fresh session for every attempt**, on its own git branch: kept when verified, rolled back when not. No context rot.
- **Humans where they must.** A checkpoint waits for an answer (`rlt answer`, or the web UI), and what the human decides goes
  back to the step that wrote the document.
- **Parallel by design.** Items, or different steps, at once, each in a worktree of its own: on this machine, over ssh or in
  containers. In Rust, `fork()` and `merge()` with rayon or plain threads.
- **Any agent.** Claude Code, Codex and Copilot CLI; Gemini, OpenCode, Qwen Code and Pi (experimental); or any CLI you describe
  in a few lines.
- **Resume from anywhere.** Every call is recorded: a crash, a stop or a rate limit costs no tokens to continue from.
- **Ladders and a task force.** A cheap agent first, a stronger one when it fails; a failed step has its cause found and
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
the verifiers itself**: the agent can't run or edit them. A step's verifiers, together with the paths it may not change, are
its **contract**. The agent isn't asked to keep it: Relentless enforces it at the **gate**. Work that meets the contract is
merged; work that doesn't is rolled back, and the reason goes back for another attempt. Where a human should look (a design, a
release), a checkpoint waits for an answer. Steps chain into a workflow, and the workflow ends only when it is truly done.

## Workflows: in Rust, or in YAML for two simple cases

Relentless is Rust. A workflow is a Rust program on the engine's calls (`step`, `verifier`, `gate`, `fork`, `merge`, `block`)
and its building blocks, with any control flow: `if`, best of N, cycles, work in parallel. Two simple cases need no program:
a YAML file holds a **loop** or a **process**, and `rlt run <file>` runs it. Everything a YAML file says, Rust can say too;
the reverse is not true.

| | **Rust** | **YAML: a loop** | **YAML: a process** |
|---|---|---|---|
| What it is | any control flow | one job, repeated until verified | phases of steps, in order |
| Written as | a program on `relentless::driver` and `relentless::workflow` | a file with `sequence:` | a file with `phases:` |
| Run with | your binary | `rlt run <file>` | `rlt run <file> <project>` |
| Pick it when | what happens next depends on results: `if`, best of N, cycles | one job has one definition of done | a pipeline needs checkpoints, lists of items, ladders |

A YAML file can have any name (`fix_loop.yaml`, `release_process_v3.yaml`); what it holds decides whether it is a loop or a
process. All three examples below solve one small problem: a project has a bug. `add.py` should print the sum of
1 and 2, and it prints 2. The job is to have an agent fix it and to **prove** that it is fixed.

The proof is a verifier, a script that runs the program and prints a verdict as its last line. This is all a verifier needs to
be (`verifiers/tests.sh`; the Rust program and the loop file below read it from `rlt/verifiers/`):

```sh
#!/bin/sh
# A script verifier: it runs the program and prints one JSON line, the verdict. Relentless runs it, never the agent.
out=$(python3 add.py 2>&1)
if [ "$out" = "3" ]; then
  printf '{"met": true, "rationale": "add.py prints 3"}\n'
else
  printf '{"met": false, "rationale": "add.py printed: %s (expected 3)"}\n' "$out"
fi
```

### 1. Any workflow, in Rust

What happens next can depend on what the results were: run the slow verifier only when the quick one passes, try three
approaches at once and keep the best, go back when a human says so. In Rust any `if`, `for`, `match`, thread pool or library
works the same way, and the engine still gives every step its fresh sessions, verifiers, resume and human checkpoints.

<p align="center">
  <img src="assets/kind-graph.png" width="1000" alt="A graph workflow in Rust: an agent analyzes the change, an if decides between three parallel tries and a quick fix, a verified-or-not condition leads to a merge and done or to a human, whose decision goes back to the start">
</p>

For the bug: three agents try at once, each in a worktree of its own. The first try that meets a quick verifier and then a slow
one is merged and the others are dropped; when none passes, a human is asked (`examples/graph.rs`):

<!-- example: examples/graph.rs -->
```rust
use rayon::prelude::*;
use relentless::prelude::*;

fn main() -> std::process::ExitCode {
    relentless::driver::run(|| {
        let mut rlt = Relentless::open(".")?;
        let quick = Verifier::script("tests", "rlt/verifiers/tests.sh");
        let slow = Verifier::script("no-literal", "rlt/verifiers/no_literal.sh");   // in a real project: the full suite
        let fix = Step::new("fix").prompt("Fix add.py so that `python3 add.py` prints 3 by adding the numbers. Change only add.py.");

        // fan out: three tries at once, each in a worktree of its own
        let tries = [rlt.fork()?, rlt.fork()?, rlt.fork()?];
        tries.par_iter().for_each(|t| {
            let _ = t.step(&fix).and_then(|_| t.gate());
        });

        // fan in: keep the first try that passes, drop (discard) the others
        match tries.into_iter().find(|t| t.verifier(&quick).met() && t.verifier(&slow).met()) {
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

One job, repeated until its verifiers are met: the agent works in a fresh session, the verifiers run, and when they are not all
met the reason goes back for another lap.

<p align="center">
  <img src="assets/kind-loop.png" width="1000" alt="A loop workflow: a task goes to an agent in a fresh session, then to the verifiers, the step's contract; at the gate, met means done, and not met sends the reason back to the agent, or gives up when a budget is spent">
</p>

**In YAML**, two lines in a file of any name, here `rlt/loop.yaml` (the verifier next to it is `rlt/verifiers/tests.sh`):

```yaml
steps: { worker: { prompt: "Fix add.py so that `python3 add.py` prints 3. Change only add.py." } }
sequence: { steps: [worker], done_if: "tests", abort_if: "over_iterations" }   # done when `tests` is met; give up at the session cap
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
        let tests = Verifier::script("tests", "rlt/verifiers/tests.sh");
        let fix = Step::new("fix").prompt("Fix add.py so that `python3 add.py` prints 3. Change only add.py.");

        let mut news = "This is the first attempt.".to_string();
        for attempt in 1..=5 {
            rlt.check_limits()?;
            rlt.step(&fix.clone().news(news))?;      // a fresh agent session, staged on its own branch
            let verdict = rlt.verifier(&tests);      // Relentless runs the verifier, never the agent
            if verdict.met() {
                rlt.gate()?;                         // the gate: the work is kept (the branch is merged)
                return Ok(());
            }
            news = format!("Attempt {attempt} did not pass: {}", verdict.rationale);   // the reason goes back
        }
        rlt.block("add.py is still wrong after five attempts: a human is needed")?;
        Ok(())
    })
}
```

### 3. A process, in YAML

Phases of steps, each held to its contract: an agent step with verifiers and a review by a second agent, a script, a human's
checkpoint, the same steps for every item of a list, in parallel lanes. A step that fails goes to the task force.

<p align="center">
  <img src="assets/kind-process.png" width="1000" alt="A process workflow: phase one builds with a script, two agent steps that each run until their verifiers and a critic are met, and a human's approval; phase two runs each item in a parallel lane, then a script, then done; a human's no re-enters the step that wrote the document">
</p>

For the bug, the process is: an agent fixes it, a second agent reviews the fix, and a human approves.

<p align="center">
  <img src="assets/example.png" width="1000" alt="The example workflow: Claude Code fixes add.py, a verifier checks that it prints 3, Codex reviews the change, a human approves; whenever one of them says no, the reason goes back and a new session starts">
</p>

```
my-project/
  add.py                  print(1 + 2 - 1)               # wrong on purpose
  tools.yaml              worker: claude · critic: codex  # which agent works, which one reviews
workflow/
  process.yaml            the workflow, below
  prompts/fix.md          what the agent is told: "Fix add.py so that python3 add.py prints 3. Change only add.py."
  verifiers/tests.sh      the verifier, above
  verifiers/fix-review.md the rubric the reviewing agent grades against
```

**In YAML** (`examples/hello/process.yaml`):

```yaml
roles: { file: tools.yaml }          # in the project: which agent works (the worker) and which one reviews (the critic)
run: { history: reports/steps.jsonl }   # the record of what ran, kept in git
phases:
- id: build
  name: Build
  steps:
  - id: fix
    name: Fix add.py
    kind: agent                        # the agent is told what to do by prompts/fix.md
    verifiers: [verifiers/tests.sh]    # must be met: a script whose last output line is {"met": …, "rationale": …}
    review: true                       # a second agent grades the result against verifiers/fix-review.md
  - id: approve
    name: Human approval
    kind: checkpoint
    doc: add.py                        # what the human reads
    question: "Approve the fix to add.py?"
```

```bash
rlt run workflow/process.yaml my-project
```

The agent works in a fresh session on its own branch. Then Relentless runs `verifiers/tests.sh` itself; if it isn't met, the
reason goes back to the agent for another attempt, and the work is not kept until it is. A second agent reviews. Then the run
stops at the checkpoint, shows you `add.py`, and waits for your answer (`rlt answer`, or the web UI).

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
    let home = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello");   // the workflow's prompts/ and verifiers/
    let args: Vec<String> = std::env::args().skip(1).collect();
    let roles = Roles::load("tools.yaml".as_ref(), &["worker", "critic"])?;     // which agent works, which one reviews
    let flow = Flow::new(Relentless::open(".")?, Run::from_args(&args)?).history("reports/steps.jsonl");

    let fix = Task::new(roles.step("worker", "1 Fix add.py", home.join("prompts/fix.md").display().to_string()))
        .check(Verifier::script("tests", home.join("verifiers/tests.sh")))       // must be met
        .critic(roles.verifier("critic", "fix-review", home.join("verifiers/fix-review.md")))   // a second agent reviews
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

Same verifiers, fresh sessions, gate, resume and checkpoints in Rust and in both YAML forms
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

## Verifiers

A verifier decides whether one goal is met. It is the Definition of Done, made executable.

- **Script verifiers.** Any script that prints a verdict as the last line of its output:
  `{"met": true, "rationale": "17 of 17 tests pass"}`. A value and a target make it a number the ratchet can hold.
- **Rubric verifiers.** A `.md` file is a rubric; an agent grades the work against it and answers with the same verdict.
  Use one where only judgement can decide, and keep the rubric narrow.
- **Declared verifiers.** A command met by its exit code, a metric of the code (complexity, coverage, duplication) with
  a bound, or a template a document must follow.
- **Yield.** `yield_after: n` bounds a gate that may never be met: it decides for its first `n` unmet verdicts, then gives way (and the
  shortfall goes to the next checkpoint's open points), so no run loops or halts on it.
- **Observe-only.** `observe: true` runs a new verifier and records what it says, but never lets it decide: calibrate it
  against real work (`rlt observed` counts how often it would have blocked; you decide whether it was right) before it is enforced.
- **Stop guards.** `guard: true` also runs a verifier when a Claude Code worker tries to stop: one that is not met sends it back to
  work in the same session, with the reason. It is a nudge; the verifier still runs at the gate, which is the contract.
- **Conditions.** `done_if: "tests AND docs"` says what *done* means; `abort_if` says when to give up. A ratchet turns
  "never worse than the last kept result" into a gate.

Verifiers are committed with the project. If a worker changes one, the change is rolled back. Together with the paths a
step may not change, they are its **contract**, enforced at the **gate**, not left to the agent's word. Verifiers run in the run's
isolation, their verdicts are cached on the content they saw, and the agent never decides that it is done.

→ [Writing verifiers](docs/GUIDE.md#building-verifiers) · [every key of a workflow file](docs/WORKFLOW_FILES.md)

## Workflow files

A YAML workflow file holds a loop (`sequence:`) or a process (`phases:`); `rlt run <file>` runs either and `rlt check <file>`
checks it without running. A process is a list of phases; each phase is a list of steps of a closed set of kinds:

| Kind | What it does |
|---|---|
| `script` | runs a command; its verdict is the step's |
| `agent` | an agent's task, with `verifiers`, a `review` (a critic agent) and repairs |
| `checkpoint` | a human approves a document; their decisions go back to the step that wrote it |
| `each` | the same steps once per item of a list (at once with `parallel:`) |
| `parallel` | different steps at once, each as a lane in a worktree of its own |
| `exam` | an examinee, a grader and a repairer, in rounds |

Around the steps: **ladders** (a cheap agent first, a stronger one when the cheap one fails), a **task force** that
finds the cause of a failed step and repairs it in place, re-enters an earlier step or asks a human, **re-entry** with
a decision, hooks, a verdict cache, and **scenarios** that play the whole workflow with scripted agents (no tokens) so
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

**Parallel work.** Items of an `each` can run at once (`parallel: { max: 4 }`), and so can different steps (`kind: parallel`): each as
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
| [docs/WORKFLOW_FILES.md](docs/WORKFLOW_FILES.md) | YAML workflow files, a loop or a process: every key, steps, verifiers, ladders, the task force, scenarios |
| [docs/RUST_API.md](docs/RUST_API.md) | the Rust API: steps, verifiers, forks, resume |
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

<h1 align="center">
  <img src="assets/logo.png" width="170" alt="Relentless: a macaw inside a loop arrow"><br>
  Relentless
</h1>

<h3 align="center">The Agentic Workflow Engine</h3>
<p align="center"><strong>that doesn't stop until the job is truly done.</strong></p>

<p align="center">
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-2a9d8f?style=flat-square"></a>
  <img alt="Built with Rust" src="https://img.shields.io/badge/built_with-Rust-264653?style=flat-square&logo=rust&logoColor=white">
  <img alt="Workflows in Rust or YAML" src="https://img.shields.io/badge/workflows-Rust_or_YAML-e9c46a?style=flat-square&labelColor=555">
  <img alt="Agents: Claude Code, Codex, Copilot" src="https://img.shields.io/badge/agents-Claude_Code_%2B_Codex_%2B_Copilot-f4a261?style=flat-square&labelColor=555">
  <img alt="Platforms: macOS, Linux" src="https://img.shields.io/badge/platforms-macOS_%7C_Linux-457b9d?style=flat-square">
</p>

**Relentless** (`rlt`) runs agentic **workflows**: a bug fix, a migration, a whole business process. Coding agents (Claude
Code, Codex CLI, GitHub Copilot CLI, …) do the work; **evaluators** they can't run or edit decide when it is done; humans
decide only where they must, at **gates**. A workflow is written in Rust, the general case, or as a YAML workflow file,
the special case; both are the same thing: a **term** of atoms and combinators.

<p align="center">
  <img src="assets/intro.png" width="860" alt="Relentless keeps a loop going: agents do the work, evaluators decide when it is done and send it back with the reason when it is not, and humans decide only where they must">
</p>

## Why

- **Agents grade their own homework.** "Done" is whatever the last message said, and it is often wrong.
- **Long work stalls.** The context fills up, the agent stops short, and you type "continue" into a terminal.
- **Relentless takes "done" out of the agent's hands.** Every atom runs in a fresh session on its own git branch;
  rlt runs the evaluators itself, keeps the work when they are met and rolls it back with the reason when they are not.

## The algebra in one screen

| | |
|---|---|
| **Atoms** | `agent` (an agent's work, with its own fix rounds) · `script` (a command) · `gate` (a human decision) · `condition` (made true by a human outside the run) · `exam` · `skip` · a Rust function |
| **Combinators** | `seq` (in order) · `choice` (ordered tries until one holds) · `until` (again until a condition holds) · `when` (only if) · `par` (at once, in lanes) · `each` (once per item) · `attempt` (keep or roll back) · `import` (an export of a module) |
| **Contract** | per atom: `precondition`, `postcondition`, `invariant`, and its frame: `reads`, `writes` |
| **Conditions** | evaluator → evaluation (`met`, `value`, `rationale`) → condition: `"tests AND docs"`, `coverage.value >= 80`, `over_budget` |

A term is a workflow, so a term can be named, exported by a module, imported and combined again. The concepts:
[docs/CONCEPTS.md](docs/CONCEPTS.md).

## A workflow in Rust

The running example: `add.py` should print the sum of 1 and 2, and it prints 2. The proof that it is fixed is an
evaluator, a script whose last output line is its evaluation (`rlt/evaluators/tests.sh`):

```sh
#!/bin/sh
out=$(python3 add.py 2>&1)
if [ "$out" = "3" ]; then
  printf '{"met": true, "rationale": "add.py prints 3"}\n'
else
  printf '{"met": false, "rationale": "add.py printed: %s (expected 3)"}\n' "$out"
fi
```

Rust in direct style: run the agent atom, evaluate, keep the attempt or send the reason back (`examples/fix_add.rs`):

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

Any Rust control flow works: `if`, best of N, cycles, `fork()`/`merge()` with rayon ([`examples/graph.rs`](examples/graph.rs),
[`examples/forks.rs`](examples/forks.rs)). The same workflows can also be built as a term with `relentless::algebra`
(`>>` is `seq`, `|` is `choice`) and run by `rlt.run_workflow(&term)`: three tries, each an attempt, the first that
meets both evaluators kept, then a human (`examples/algebra.rs`):

<!-- example: examples/algebra.rs -->
```rust
use relentless::prelude::*;

fn main() -> std::process::ExitCode {
    relentless::driver::run(|| {
        let quick = Evaluator::script("tests", "rlt/evaluators/tests.sh");
        let slow = Evaluator::script("no-literal", "rlt/evaluators/no_literal.sh");   // in a real project: the full suite
        let mut rlt = Relentless::open(".")?.evaluators([quick, slow]);
        let fix = Atom::new("fix").prompt("Fix add.py so that `python3 add.py` prints 3 by adding the numbers. Change only add.py.");
        let passes = Contract::default().post("tests").post("no-literal");
        let try_fix = || agent(fix.clone(), passes.clone());
        let human = func("human", Contract::default(), |rlt| rlt.block("none of three tries passed: a human is needed").map(|_| true));

        let workflow = try_fix() | try_fix() | try_fix() | human;
        rlt.run_workflow(&workflow)?;
        Ok(())
    })
}
```

## The same in YAML

A workflow file is run-level settings plus `workflow:`, the term. The fix as a loop, in a file of any name
(`rlt/loop.yaml`, its evaluator next to it in `rlt/evaluators/tests.sh`):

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

A named `seq` (a phase) of an agent atom with its postcondition and a review by a second agent, then a gate where a
human approves (`examples/hello/process.yaml`):

```yaml
roles: { file: tools.yaml }            # in the project: which agent works (the worker) and which one reviews (the critic)
run: { history: reports/steps.jsonl }  # the record of what ran, kept in git
workflow:
  seq:
  - id: build
    name: Build
    seq:
    - agent:
        id: fix
        name: Fix add.py
        postcondition: [evaluators/tests.sh]
        review: true                   # a second agent grades the result against evaluators/fix-review.md
    - gate:
        id: approve
        name: Human approval
        doc: add.py                    # what the human reads
        question: "Approve the fix to add.py?"
```

Try it without tokens: a scenario plays the workflow with scripted agents.

<!-- check -->
```bash
rlt run examples/hello/process.yaml --scenario examples/hello/scenario.yaml --projects examples/hello/projects
```

`rlt check <file>` checks a workflow file without running it: keys, conditions, wiring (every `reads` is written before),
parallel safety (`par` branches with overlapping `writes`), modules. Every key: [docs/WORKFLOW_FILES.md](docs/WORKFLOW_FILES.md).

## Modules

A module is a folder with a `module.yaml` (name, version, dependencies, exports). A workflow lists the modules it uses
and imports an export by `<module>.<export>`, binding its variables and filling its slots (`examples/modules/`):

```yaml
modules: [greet, app]
workflow:
  seq:
  - id: greet
    name: Greet
    seq:
    - import: greet.hello
      with: { who: "the team" }
      slots:
        postcondition: [evaluators/polite.sh]   # the caller's condition, added to the export's postcondition
    - import: app.sign
```

In Rust: `rlt.modules([..])` and `import("greet.hello")`. A module imports only from its declared dependencies, and
there are no cycles; `rlt check` enforces both.

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/ssenge/Relentless/main/scripts/install.sh | sh
rlt doctor     # the agents are on PATH; `rlt doctor <file>` also checks what a workflow file asks of them
```

You need `git` and one coding agent CLI that can run headless: [Claude Code](https://claude.com/claude-code),
[OpenAI Codex](https://developers.openai.com/codex/cli) or [GitHub Copilot](https://github.com/github/copilot-cli).
→ [All install options](docs/INSTALL.md)

## What else is there

- **Evaluators** of every kind: scripts, rubrics an agent grades against, metrics (complexity, coverage) with a bound and
  a ratchet, commands; `inline: true` also checks them when a Claude Code worker tries to stop; `observe: true` records an
  evaluator without letting it decide; `yield_after: n` bounds one that may never be met.
- **The repair**: when an atom's rounds are spent, its cause is found and it is repaired in place, an earlier atom is
  re-entered with a note, or a human is asked. After a re-entry, atoms whose `reads` did not change are **refreshed**
  instead of run again.
- **Isolation** per atom: `none` (the agent's own permissions), `sandbox` (Seatbelt or bubblewrap), `container` (Docker or
  Podman, with an egress allow-list); protected paths a worker may read but never change.
- **Parallel lanes**: `par` and `each` with `lanes:` run in worktrees of their own, on this machine, over ssh or in
  containers.
- **Resume**: every call is recorded; `--resume` continues a stopped or crashed run without re-spending a token.
- **Observable**: `rlt dashboard` (TUI), `rlt serve` (web UI with the workflow map), `rlt status --json`, reports and
  timelines (`rlt show <file> --report timeline <project>`).
- **Any agent**: Claude Code, Codex, Copilot; Gemini, OpenCode, Qwen Code and Pi (experimental); or any CLI you describe
  in a few lines ([docs/BACKENDS.md](docs/BACKENDS.md)).

## Learn more

| | |
|---|---|
| [docs/CONCEPTS.md](docs/CONCEPTS.md) | the algebra and the ideas behind it |
| [docs/GUIDE.md](docs/GUIDE.md) | the full walkthrough |
| [docs/RUST_API.md](docs/RUST_API.md) | the Rust API: atoms, evaluators, terms, forks, gates, modules, resume |
| [docs/WORKFLOW_FILES.md](docs/WORKFLOW_FILES.md) | workflow files: every key, atoms, combinators, contracts, the repair, scenarios |
| [docs/BACKENDS.md](docs/BACKENDS.md) | adding an agent backend |
| [AGENTS.md](AGENTS.md) | the reference for an agent working on this repository |

## Where it comes from

The [Ralph loop](https://ghuntley.com/ralph/) showed that a fresh agent session in a deterministic outer loop beats one
long conversation. Relentless adds the missing half, that the agent never decides it is done, and builds on it:
**Loop Engineering** (the loop is code, not a conversation), **Graph Engineering** (a loop laps in a fixed order; a graph
chooses) and **Agentic Workflows as Code** (the workflow is a reviewable artifact). → [docs/CONCEPTS.md](docs/CONCEPTS.md)

## Licence

MIT

# The ideas behind Relentless

Relentless is a framework for **Loop Engineering** (for example Ralph loops), **Graph Engineering** and **Agentic
Workflows as Code**, held together by one small **algebra of workflows**. Each of the three ideas generalises the one
before; if a change violates one of them, the change is the wrong one.

## Where it starts: the Ralph loop

[Ralph](https://ghuntley.com/ralph/) is the insight that a *fresh* agent session in a deterministic outer loop beats one
long conversation: no context rot, no drift, no "where were we". Relentless is that loop with the missing half added:
**the agent never decides it is done.** Evaluators do, and the agent cannot run them.

*(A similar generate, evaluate, keep approach, as in evolutionary code search, was proposed years earlier outside the
Ralph community by DeepMind's [AlphaCode](https://arxiv.org/abs/2203.07814) and its open-source variant
[CodeEvolve](https://arxiv.org/abs/2510.14150).)*

The executor runs one agent atom in four stages:

<p align="center">
  <img src="../assets/loop.png" alt="The four stages of the rlt loop: INJECT, RUN, EVALUATE, ATTEMPT, arranged in a circle" width="620">
</p>

| Stage | What it does | Who runs it |
|---|---|---|
| **`INJECT`** | Builds the agent's prompt: your standing instruction, what past sessions learned, any steering you queued. | code |
| **`RUN`** | Launches one **fresh** agent session (`claude -p`, `codex exec`, `copilot -p`). It edits files. It never decides whether it succeeded. | **the agent** |
| **`EVALUATE`** | `rlt` runs your **evaluators** itself. The agent is never asked to grade its own work. | code |
| **`ATTEMPT`** | Keeps or rolls back the work, checks the workflow's `until`, carries state forward, or stops. | code |

Three of the four stages are deterministic code; only `RUN` is a stochastic coding agent. Because the agent never runs
`EVALUATE`, it can't fake the evaluation that decides it is done.

The whole system is **the engine plus plain files**: `rlt` drives one fresh worker, which writes its own state to
`rlt/state/`, while `rlt` writes the run's ledger and scoreboard to `rlt/private/`. The TUI, the web UI and an
`/rlt:supervise` agent session all just *read* those files; the supervisor can *steer* through the bus.

<p align="center">
  <img src="../assets/arch.png" alt="The architecture: the rlt outer loop drives one fresh agent worker and writes plain state files that the TUI, the web UI and a supervisor read" width="720">
</p>

## The algebra

Every workflow, in Rust or in a YAML workflow file, is a **term**: atoms combined by combinators. A term is itself a
workflow, so it can be named, imported, and combined again.

### Atoms

| Atom | What it is |
|---|---|
| **task** | an agent's work in a fresh session, held to its contract; its own fix **rounds** are bounded by `max` |
| **script** | a command run in the project; its last output line is its evaluation |
| **gate** | a **human decision**: the run waits for an answer; a no ends the run blocked (a decision can send the work back to the atom that wrote the document) |
| **condition** | a condition a human makes true outside the run (the run records it and goes on; its contract is still checked) |
| **exam** | an examinee, a grader and a repairer, in rounds |
| **skip** | a place kept in the order, not run (planned work) |
| **block** | the run ends here, blocked, with a reason (what a workflow does when it can't go on) |

### Combinators

| Combinator | Meaning |
|---|---|
| `seq` | the terms in order; with an `id` and a `name`, a phase; its `reads`, at the top, are what the workflow reads from outside |
| `choice` | "or else", **ordered**: each term an attempt, tried first to last until one is met (a cheap agent first, a stronger one when it fails) |
| `when` | the term only when a condition holds (`otherwise`: another term) |
| `par` | different terms at once, each as a lane in a worktree of its own |
| `each` | the same term once per item of a list (at once with `lanes`) |
| `attempt` | the term as one attempt: **kept** when `keep_if` holds, else **rolled back** |
| `import` | an export of a module, with its variables (`with:`) and its slots filled |

On any term, `until` (+ `max`): `until(c, A) = (¬c·A)*·c`, the condition asked first, then the term and the condition
again while it does not hold, the term at most `max` times (then the `until` fails). In Rust, `>>` is
`seq`, `|` is `choice` and `&` is `par`.

Abort (`abort_if`) is the algebra's zero: a condition that ends the run, whatever else would have happened.

### Contracts

Each atom carries a **contract**, checked by rlt wherever the atom runs, never left to the agent's word:

- **precondition**: conditions read before the atom; one that does not hold keeps it from running and ends the run with
  the reason.
- **postcondition**: conditions the atom's result must meet (a bare evaluator name means "this evaluator is met");
  unmet, the work is rolled back or goes to another round.
- **invariant**: what must keep holding while it runs: conditions that stay met, ratcheted numbers that get no worse,
  protected paths that never change. The run has one invariant, an atom may add its own.
- **frame**: `reads` (what the atom depends on) and `writes` (all it may change). A change outside `writes` fails the
  atom like an unmet postcondition; `reads` drive refresh and `rlt check`'s wiring.

### Evaluators, evaluations, conditions

An **evaluator** measures one thing: a script, a rubric an agent grades against, a metric of the code, a command. Run,
it gives an **evaluation** (`met`, a `value`, a `rationale`, evidence). A **condition** is an expression over
evaluations (`tests AND docs`, `coverage >= 80`, `count_met(quality) >= 2`, `over_budget`); `until`, `when`,
`keep_if`, postconditions and `abort_if` are all conditions. Good evaluators are built on quantifiable goals: "`solve(Y)`
returns `X`", "18 of 28 benchmarks pass", "`f(x)` runs in under 200 ms". A vague Definition of Done such as "make the code
nicer" gives an LLM-based assessment far too much slack, and is easily gamed.

### Attempt, repair, round

An **attempt** is the unit of keep or roll back; every atom is one of its own, and `attempt` makes one of several. The
work of a span sits on its own git branch until its conditions
decide; met, it is merged, unmet, it is discarded and the reason goes back. An agent atom's own fix **round** is the next
session of the same atom with that reason. When an atom's rounds are spent, the **repair** finds the cause: it repairs in
place, re-enters an earlier atom with a note, or asks a human.

### Refresh

After a re-entry (`--from`, a repair's or a gate's decision), an atom after the re-entry point whose `reads` and `writes`
are unchanged since its last met result is not run again: its postcondition is asked instead. Met, the atom is
**refreshed**; otherwise it is **stale** and runs as usual. An atom without declared `reads` always runs.

### Modules

A **module** is a folder with a `module.yaml`: a name, a version, its dependencies and its **exports** (a workflow or a
named atom). A workflow lists the modules it uses and **imports** an export by `<module>.<export>`; the caller fills the
export's **slots** (for example, conditions added to its postcondition). A module imports only from its declared
dependencies, and there are no cycles; `rlt check` enforces both.

*The formal basis of the algebra (its laws and their proofs) is deferred; the semantics above are the ones the
executor implements and the tests pin down.*

## 1. Loop Engineering: the loop is code, not a conversation

A fresh session each cycle beats one long conversation, and the agent never decides it is done. The loop is plain code:
it never hallucinates a decision. In the algebra it is `task(prompt).until(condition)`.

## 2. Graph Engineering: a loop laps in a fixed order, a graph chooses

A **loop is the degenerate graph**: one node, one back-edge, one condition. Generalise it and the transitions become
explicit: which atom runs next may depend on what the last one produced. That buys four things a fixed cycle cannot
express: **conditional work** (skip an atom an evaluation made pointless), **cost control** (order checks cheap to
expensive and short-circuit), **recovery paths** (step back, try another approach, escalate to a human), and **bounds that
respond to what the run learned** rather than constants chosen up front.

In Relentless that is Rust, the general case ([the Rust API](RUST_API.md)), and the cost lever is not rhetorical:

```rust
if tests.met()? && load.met()? { ship.run()?; }
```

`&&` short-circuits, so the 40-minute load test never runs on a red build. A postcondition does the same: it asks its
conditions in order and stops at the first unmet one.

> The word carries a **second sense** at a different level: `rlt/state/wiki/` is a knowledge graph (one concept per
> file, typed frontmatter, cross-linked, not an append-only log), so a fresh session enters at the right node instead of
> re-reading everything. Control flow and memory both stop being lines. Open `rlt/` as an
> [Obsidian](https://obsidian.md) vault to see it.

## 3. Agentic Workflows as Code: the workflow is a reviewable artifact

A graph is a **program**: branches, joins, state between atoms, conditions evaluated in flight. Expressing that in a
config format means inventing a small language for control flow, which acquires a conditional, then an expression
syntax, then variables, and arrives at a bad programming language with no type checker and no debugger. Languages built
for control flow already exist.

So the whole orchestration (atoms, combinators, contracts, the Definition of Done) is **committed source**: a **Rust
program you can unit-test**, on one type, `Workflow`: in direct style (`a.run()?; b.run()?;`) with any control flow, or as a
term (`a >> b`, `a | b`); or a
**workflow file**, the same term in YAML, which is the special case for workflows that need no Rust. A prompt in someone's
terminal history is not reproducible; this is. It is also why the evaluators are incorruptible: they are committed, so a
run that tampers with one is rolled back to the version in git.

**Why "workflows" and not "agents".** The agents stay agents: stochastic, swappable, doing the work inside one atom. It
is the *workflow around them* that becomes code. Naming it after the agents would point at the one part of the system
that is not a reviewable artifact.

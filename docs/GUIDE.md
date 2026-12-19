# The rlt guide

Everything past the [README](../README.md): installing, choosing an agent, writing workflows in Rust and as workflow
files, evaluators and conditions, gates, state and memory, the interfaces and the full CLI.

A **workflow** is one thing: a term of a small algebra. Its **atoms** are an agent's work, a script, a human's gate, a
condition made true outside the run, an exam, a skipped place and a Rust function. Its **combinators** are `seq`,
`choice` (ordered tries), `until`, `when`, `par`, `each`, `attempt` (keep or roll back) and `import` (an export of a
module). Every atom carries a **contract**: a precondition, a postcondition (its evaluators), an invariant and a frame
(what it reads, what it writes). An **evaluator** produces an **evaluation**; a **condition** over evaluations decides.

Rust is the general case: a workflow is a Rust program on rlt's calls, in direct style (`rlt.run(&a)?; rlt.run(&b)?;`)
or as a term built with the combinators. A **workflow file** is the same term as data, for the shapes that need no
program.

> The algebra → [CONCEPTS.md](CONCEPTS.md) · Rust API → [RUST_API.md](RUST_API.md) · workflow files → [WORKFLOW_FILES.md](WORKFLOW_FILES.md)

---

## Quick start

Say you have a project with a broken `calc.py` and you want it fixed:

```python
# calc.py — BROKEN on purpose
def add(a, b):
    return a * b            # bug: should be a + b

if __name__ == "__main__":
    print(add(1, 1))        # prints 1; should print 2
```

*(A deliberately trivial example — a one-line fix where `rlt` buys you nothing over just doing it
yourself. It's here to show the mechanics; the real payoff is long, multi-hour work you'd otherwise
have to babysit.)*

**0 — Install.** The binary:

```bash
curl -fsSL https://raw.githubusercontent.com/ssenge/Relentless/main/scripts/install.sh | sh
```

Then the `/rlt:*` skills. **All three agents have a plugin marketplace, and all three take the same
one** — add the marketplace, install the plugin:

```
# Claude Code — inside a session
/plugin marketplace add ssenge/Relentless
/plugin install rlt@relentless
```
```bash
# OpenAI Codex
codex plugin marketplace add https://github.com/ssenge/Relentless
codex plugin add rlt@relentless
```
```bash
# GitHub Copilot
copilot plugin marketplace add ssenge/Relentless
copilot plugin install rlt@relentless
```

Or install them straight into **this project**, with the binary you just installed — no marketplace,
same three skills, every agent:

```bash
rlt skills install --agent codex     # claude | codex | copilot · --user for account-wide
                                     # (rlt needs to know WHICH agent — it installs into a
                                     #  different directory for each, and this runs before
                                     #  the workflow file exists. Inside an agent's own shell it detects it.)
```

Full options (prebuilt binaries, from source, version pinning) →
**[docs/INSTALL.md](INSTALL.md)**.

**1 — Prerequisite: a coding agent.** `rlt` drives one headlessly. Install and authenticate whichever
you want, and check it works:

| agent | role | install + authenticate | check it works headlessly |
|---|---|---|---|
| **[Claude Code](https://claude.com/claude-code)** *(default)* | `agent: claude` | `npm i -g @anthropic-ai/claude-code` · `claude auth login` | `claude -p "hello"` |
| **[OpenAI Codex](https://developers.openai.com/codex/cli)** | `agent: codex` | `npm i -g @openai/codex` · `codex login` | `codex exec "hello"` |
| **[GitHub Copilot CLI](https://github.com/github/copilot-cli)** | `agent: copilot` | `npm i -g @github/copilot` · `copilot login` | `copilot -p "hello"` |

The **check** column is the one that matters: `rlt` only ever drives the agent *headlessly*, so a
version number or a login status proves nothing. If that one-shot prompt answers, `rlt` can drive it.

`rlt doctor rlt/loop.yaml` verifies the agent is on your PATH **and** that it can do what your workflow file
asks — run it before your first loop. `rlt check rlt/loop.yaml` validates the file alone and lists every
problem at once; both take `--json` for scripts. See [Choosing an agent](#choosing-an-agent) for what each one
can't do.

**2 — Let the agent write the workflow file.** Invoke the skill: **`/rlt:new`** (Claude Code), **`/rlt-new`**
(Copilot), **`$rlt-new`** (Codex — it uses `$`, not `/`). On any of them you can equally just *ask*
("set up Relentless for this project") and the agent picks the skill up by its description. Either
way it turns *your* DoD into config. Point it at a spec you already have (a PRD, ROADMAP, README,
`.planning/`), or just say what you want — e.g.

> `/rlt:new` — done = `python3 calc.py` prints `2` **and** `pytest -q` passes

It reads that plus your code, shows the `rlt/loop.yaml` it proposes, and lets you edit before writing.
Each evaluator is a small file in `rlt/evaluators/` named for the check it makes — an evaluator that passes IS a
met goal. The workflow file the skill writes might look like:

```yaml
roles:
  worker:                          # the role every atom runs on unless it names another
    agent: "claude"                # claude (default) · codex · copilot — see "Choosing an agent"
    model: "claude-opus-4-8[1m]"   # claude only. On codex: OMIT this line. On copilot: `auto`.
  ruler:                           # THE RULER — runs rubric evaluators + the summarizer
    agent: "claude"
    model: "claude-haiku-4-5-20251001"   # a cheap model grades; the worker stays on Opus

defaults:
  state: "state/STATE.md"          # the worker's forward "what to do next" advice

evaluator:
  timeout: 300

atoms:
  worker: {}                       # one plain worker atom

abort_if: "over_iterations OR work_time >= 3600"   # a ceiling, not part of the DoD

workflow:                          # THE TERM: lap `worker` until the Definition of Done holds —
  until: "outputs_two AND tests_pass"   # a boolean over evaluator names
  do: worker
```

Each fresh session's entire `-p` is now a tiny fixed pointer — *"read `rlt/private/INSTRUCTIONS.md`
and follow it"* — and `rlt` **composes that file anew at every `INJECT`** from the atom's role + its
`prompt:`, a recent tail of memory, any queued steering, and pointers to two files: `rlt/RLT.md`
(the stable scope/goals — "fix `calc.py` so `python3 calc.py` prints 2 and the tests pass") and
`rlt/state/STATE.md`, the forward "what to do next" advice the agent rewrites each session to track
progress (see [State and memory](#state-and-memory)).
Note the `until: "outputs_two AND tests_pass"` line: it composes two evaluators with `AND`, and each
name resolves to a file in `rlt/evaluators/`. Part 3 writes them.

**3 — Have the agent write the evaluators.** An evaluator is a **file named for the evaluator** that prints a
evaluation as JSON — `outputs_two` → `rlt/evaluators/outputs_two.sh` (see [Building evaluators](#evaluators-and-conditions)).
You can write one by hand, but asking your agent is the easy way:

> **Prompt:** Write the evaluator `rlt/evaluators/outputs_two.sh`: run `python3 calc.py`, print `{"met":true}` if its
> output is exactly `2`, else `{"met":false,"rationale":"calc.py did not print 2"}`. Nothing else on
> stdout. And `rlt/evaluators/tests_pass.sh`: `pytest -q` must exit 0.

The result might look like:

```bash
#!/usr/bin/env bash
# rlt/evaluators/outputs_two.sh — EVALUATE. rlt runs this; the agent never does.
[ "$(python3 calc.py 2>/dev/null)" = "2" ] \
  && echo '{"met":true}' \
  || echo '{"met":false,"rationale":"calc.py did not print 2"}'
```

```bash
#!/usr/bin/env bash
# rlt/evaluators/tests_pass.sh — the whole suite is green
pytest -q >/dev/null 2>&1 && echo '{"met":true}' || echo '{"met":false}'
```

The `until: "outputs_two AND tests_pass"` line requires **both**. Why chain them? Each catches
what the other misses: `outputs_two` alone is gameable — the agent could just hardcode `print(2)` —
but `tests_pass`, which checks `add(2, 3) == 5`, would still be red. That `AND` is evaluator chaining:
any boolean of evaluator names (`AND` / `OR` / `NOT`, with parentheses) is a valid `until`. (Need a
numeric threshold? Use the accessor: `until: "tests_pass AND coverage.value >= 80"`.)

**4 — Run it, and watch.**

```bash
rlt plan rlt/loop.yaml           # dry run: one EVALUATE pass, prints the scoreboard. No agent launched.
rlt run rlt/loop.yaml --detach   # drive the loop until its `until` holds; logs to rlt/private/run.log
rlt dashboard                    # live TUI  (or: rlt serve + the web UI — see Interfaces)
```

`EVALUATE` rejects the broken `calc.py` → the agent fixes `a * b` → `a + b` → `EVALUATE` re-runs both
evaluators → `ATTEMPT` sees the `until` hold → the loop stops. This toy finishes in a **single iteration**,
and there's no knob to force more — the loop stops the moment the `until` is true. Real projects run
as many iterations as it takes to satisfy every clause, sometimes hundreds, each a fresh session.

**5 — Optionally, supervise from a second agent session.** Open a second session **in the same project
folder** and invoke the supervisor skill — `/rlt:supervise` (Claude), `/rlt-supervise` (Copilot),
`$rlt-supervise` (Codex). It's not required — a plain session could read the state and run `rlt send`
too — but the skill hands that session the right playbook: read the compact scoreboard (never the
worker firehose, which would blow up your token bill), the steering vocabulary, and what to watch for.
And because a Claude Code session is reachable from the mobile app, you can check in and
course-correct from your phone:

```
/rlt:supervise
> how's it going?
> inject: the auth refactor is the blocker — do that first
```

The supervisor reads only `rlt/private/state.json` — the small scoreboard snapshot — and `rlt status`. It
**never** tails the workers' output, so supervising a long run costs you almost nothing.

## Choosing an agent

```yaml
# rlt/loop.yaml
roles:
  worker: { agent: "claude" }   # claude (default) · codex · copilot — the role every atom runs on by default
```
Supported features:

| | Claude | Codex | Copilot |
|---|---|---|---|
| Runs the loop, edits files | ✅ | ✅ | ✅ |
| Script evaluators (a `.sh` file) | ✅ | ✅ | ✅ |
| **rubric evaluators** (a `.md` rubric file) | ✅ | ✅ | ✅ |
| **Progress summaries** (`summary.enabled`) | ✅ | ✅ | ✅ |
| Token budget (`limits.tokens`, `over_budget`) | ✅ | ✅ | ✅ |
| Thinking effort (`effort:`) | ✅ | ✅ | ⚠️ ¹ |
| Rate-limit backoff | ✅ | ✅ | ❌ |
| **Dollar cost cap** (`limits.cost`, `over_cost`) | ✅ | ❌ | ❌ |

- **`model:`** (of a role) — **Codex: omit it entirely.** Which models you may use depends on how you
  authenticated, and naming a wrong one is a hard 400 at runtime. **Copilot: `model: auto`.**
- **`effort:`** takes `low|medium|high|xhigh|max`. Codex tops out at `high` (`max` clamps to it).
  ¹ **Copilot rejects `effort:` together with `model: auto`** — which is its default. Name a concrete
  model, or leave `effort:` empty. `rlt` refuses the pair at startup rather than letting every
  session die.
- **Dollar cost** is Claude-only: Codex reports no cost at all, Copilot bills in AI Credits, not
  dollars. Ask for `limits.cost` / `over_cost` on either and `rlt run` **refuses to start** — a
  spend guard that can never fire is worse than none. This is checked **per atom**: even one
  atom on a Codex role in an otherwise-Claude workflow makes the cost guard uncoverable. Use
  `limits.tokens` (tokens), which works everywhere. Copilot can also cap itself:
  `worker_args: ["--max-ai-credits", "50"]`.

**Another agent CLI?** A backend is one Rust module behind the `AgentBackend` trait; how to write one,
with the capability flags, the recorded fixtures and the required tests, is in
[docs/BACKENDS.md](BACKENDS.md). The Kiro CLI was investigated and is not supported yet:
[why](backends/kiro.md).

**Where `rlt skills install` puts the skills.** Both routes — the plugin marketplace (see
[Quick start](#quick-start)) and `rlt skills install` — work on all three agents. The *only* per-agent
difference is the install directory, which is why the latter is a command and not a `cp`:

| agent | project install | `--user` install |
|---|---|---|
| Claude Code | `.claude/skills/` | `~/.claude/skills/` |
| OpenAI Codex · GitHub Copilot | `.agents/skills/` | `~/.agents/skills/` |

Codex and Copilot both honour the agent-neutral `.agents/` convention, so one directory serves both;
Claude reads neither.

## Features

The high-level capabilities at a glance — deeper detail lives in the linked sections and
[`docs/WORKFLOW_FILES.md`](WORKFLOW_FILES.md).

**Correctness — the moat**
- **Deterministic four-stage loop** — INJECT → RUN → EVALUATE → ATTEMPT for every agent atom's session; only RUN is stochastic.
- **Fresh session every iteration** — no context degradation; git + memory carry state, not a long chat.
- **Incorruptible evaluators** — rlt runs them, the agent never grades itself ([script or rubric evaluator](#evaluators-and-conditions)).
- **Evaluators-as-DoD** — compose evaluator names with `AND` / `OR` / `NOT` (plus numeric accessors like `coverage.value >= 80`) into one `until` condition; resolved by name from disk, no registry.
- **Per-atom agents** — a repeating `seq` of agent atoms, each on its own role (agent, model, effort), so a stall can step back on a *different vendor* ([the workflow file](#the-workflow-file-atoms-and-the-term)). Making that step-back **conditional** ("only when stalled") is an `if` in a [workflow in Rust](#workflows-in-rust) — the loop shape has no `when:`.
- **Contracts** — every atom carries a precondition, a postcondition (its evaluators), an invariant and a frame (`reads`, `writes`), checked wherever it runs; `rlt check` reads the term before anything runs: every read is written earlier or is an input, `par` branches write apart, every condition resolves ([details](WORKFLOW_FILES.md#contracts-at-run-time)).
- **Repair and refresh** — a failed atom goes to the repair, which fixes it in place or re-enters an earlier atom; after a re-entry an atom whose reads are unchanged and whose postcondition still holds is `refreshed`, not run again ([details](WORKFLOW_FILES.md#re-entry-and-refresh)).
- **Modules** — a folder with a `module.yaml` exports workflows; `import: <module>.<export>` places one in a term, with `slots:` its caller fills ([details](WORKFLOW_FILES.md#modules)).
- **Attempt: keep or roll back** — a session that regresses a previously-met evaluator is reverted; the base never advances broken.
- **Numeric ratchet** *(`invariant.ratchet`)* — a tracked number (complexity, coverage, latency) may not get worse than at the last kept attempt beyond a tolerance, so the agent cannot trade one metric for another; seed the first reference or let the baseline pass measure it ([details](WORKFLOW_FILES.md#the-ratchet--numeric-no-regression)).
- **Evaluator groups, k of n** *(`groups`)* — name several evaluators that measure one thing (three static-analysis tools that disagree) and count over just them: `count_met(static_quality) >= 2`, `all_goals(security)`. At the attempt a group in the top-level `until` is verified net, so one tool flipping while another catches up is not a regression ([details](WORKFLOW_FILES.md#evaluator-groups--k-of-n)).
- **Evaluators built on swe-metrics** *(`evaluators.<name>.metric` / `.score`, optional)* — declare an evaluator as one number of a [swe-metrics](https://github.com/ssenge/swe-metrics) report (cyclomatic complexity p95 from lizard, duplication %, critical+high vulnerabilities) or as its 0–100 quality score, with a `max:`/`min:` threshold — no script to write. Every such evaluator of a session shares **one** measurement; a skipped or failed analyzer makes the evaluator error, never pass; several tools are merged with `combine: strictest | all | majority`; `scope: changed` evaluators only new code (and is vacuously met when there is none); the score is computed against the incumbent's report. Works with the ratchet without a `direction:`. rlt works without swe-metrics; declaring such an evaluator without it is refused at startup — checked where it will run: the host, or `evaluator.image` on a container run, which needs no swe-metrics on the host (reference image `docker/swe-metrics`) ([details](WORKFLOW_FILES.md#evaluators-built-on-swe-metrics--metric-and-score)).
- **Merge only on improvement** *(`merge_requires_improvement`, opt-in)* — a session that regressed nothing but improved nothing either (a reformat) is not merged and is recorded `no_improvement`; not a rollback, but it counts for `stalled` and `consecutive_no_improvements` ([details](WORKFLOW_FILES.md#merge-only-on-improvement--merge_requires_improvement)).
- **Damage, oscillation and idle stops** — `rollbacks`, `consecutive_rollbacks`, `oscillating` (fix A, break B, fix B, break A) and `consecutive_no_changes` (the worker thinks it is done while an evaluator is unmet, and changes nothing) are built-in condition terms computed by the attempt itself, so they are unfakeable and safe in `abort_if` ([details](WORKFLOW_FILES.md#rollbacks-and-oscillation--the-attempts-own-detectors)). A session that changes nothing is recorded `no_changes` and counts for `stalled` too ([details](WORKFLOW_FILES.md#a-session-that-changes-nothing--no_changes)).
- **Workflows in Rust** — a workflow is a Rust program on rlt's calls (`rlt.run()` / `rlt.evaluate()` / `rlt.attempt()`), in direct style or as a term of `relentless::algebra`, plus the `relentless::workflow` blocks, with any control flow: branch on an evaluation's number, step back only when stalled, best of N, forks, or short-circuit a 40-minute evaluator behind three cheap ones with `&&`. A workflow file is the same term as data, for the shapes that need no program; same machinery, same evaluators ([workflows in Rust](#workflows-in-rust)).
- **Crash-resumable driver runs** — every completed `rlt.*` call is recorded, so a driver that dies at hour six replays its finished work in seconds and spends nothing on it. Your loop is never serialized: it runs from the top and its own `if`/`for` walk it back. Fast-forward reaches back to the last attempt that landed on base — never past it, because staged work lives on a branch the ledger cannot describe ([details](#workflows-in-rust)).

**Guardrails for unattended runs**
- **Blast-radius isolation** *(`isolation: sandbox | container`, per atom)* — confines what an auto-mode worker (and its evaluators + hooks) can do to the **host** (`rm -rf ~`, read `~/.ssh`), orthogonal to session isolation. Two tiers: **`sandbox`** — an OS jail (`sandbox-exec` on macOS, `bwrap` on Linux) limiting **writes** to the project dir + tmp, reads and network open; **`container`** — re-hosts the worker inside a **Docker/Podman** image (`image:` key) with the project dir bind-mounted, the container boundary as the jail — the agent CLI itself runs in there (reference images in `docker/`, credentials passed by name, never baked in), and so do its evaluators. On both tiers `rlt/private/` is carved back **out** of the writable set, so a confined worker cannot forge the evaluation ledger that decides when its own run ends. ⚠ **An EVALUATOR is confined more tightly than the worker**: the project tree is **read-only** to it — an evaluator able to write what it grades can edit its way to a pass — and its writes are *relocated* to `$RLT_EVALUATOR_SCRATCH` plus a persistent toolchain cache (`CARGO_TARGET_DIR`, `PYTHONPYCACHEPREFIX`, …), so a well-behaved evaluator needs no change ([details](WORKFLOW_FILES.md#-a-evaluator-may-not-write-the-project-tree)). Refused at startup if the mechanism is missing, never a silent downgrade ([details](WORKFLOW_FILES.md#isolation--blast-radius-jail-a-different-axis-from-session-isolation)). *macOS verified; Linux experimental.*
- **Read-only context** *(`context:`)* — directories from **outside** the project (a knowledge base, reference architectures) that every session reads and none may change: kernel-denied under `sandbox`, mounted `:ro` at `/context/<as>` under `container`, listed in the brief with a pointer to each `index.md` ([details](WORKFLOW_FILES.md#context-directories--context-read-only-material-from-outside-the-project)).
- **Network egress allow-list** *(`isolation_policy.network: { allow: [...] }`)* — the worker and its evaluators reach only the listed hosts, through rlt's own proxy: an `--internal` network under `container` (the reference), Seatbelt under macOS `sandbox`; refused where it cannot be enforced, and refused when the agent's own endpoint is missing from the list ([platform matrix](WORKFLOW_FILES.md#network-egress--isolation_policynetwork)).
- **Protected paths** *(`invariant.protected`, in `defaults` and per atom)* — globs the worker may **read but never change**: oracles, golden files, rule files, attempt config. An agent that cannot pass a test will edit the test; this is what stops it. Enforced on **every** tier, `none` included, by a content-hash check at the attempt over every covered file — tracked, untracked and gitignored: a session that changed one is **rolled back**, the files are restored from rlt's own copies before any evaluator runs, and a `protected_path_violation` row with the paths lands in `rlt/private/violations.jsonl`. Under `sandbox`/`container` the kernel also denies the write itself. An atom's list is added to the default, never subtracted from. Tested against a fake agent that tries direct writes, symlinks, hard links, renames, `chmod`, `git checkout`, case variants and more ([details + platform matrix](WORKFLOW_FILES.md#protected-paths--invariantprotected-readonly-writable)).
- **Rate-limit wait** *(Claude + Codex)* — detects a usage/429 limit, saves the incomplete session's work under `refs/rlt/partial/<run>/<session>` (never verified), waits for the reset and retries fresh. The wait shows in `rlt status` (`waiting: {reason, agent, until}`), `rlt send wake` ends it early, it never counts against `work_time`, and `rlt run <file> --resume` continues an interrupted run ([details](WORKFLOW_FILES.md#rate-limits--wait-wake-resume)).
- **Stall watchdog** — kills a worker that's gone both idle *and* CPU-flat.
- **Stuck detection + async human notification** *(`notify_if` + `notify`)* — the non-terminal twin of `abort_if`: when a detector fires, `rlt` runs your `notify.cmd` (a push, a webhook, a log line) and **the loop keeps running**. Detectors are just evaluators — the shipped `stalled`, or a `stuck` rubric you write over the evaluation history — so there's no new machinery, and a human stays a *side-channel*, never an attempt. Debounced by `notify.cooldown_sessions` ([details](WORKFLOW_FILES.md#stuck-detection-and-notification)).
- **No orphaned compute** — process-group reaping sweeps stragglers when a session or the loop ends.
- **Token ceilings on every agent, dollar ceilings on Claude** — `over_budget` / `over_iterations` / `wall_time`/`work_time` everywhere; `over_cost` only where the agent reports dollars. Asking for a guard your agent can't report is refused at startup, never silently ignored.
- **Long-task tracking** — `rlt spawn` keeps a sim/build alive across sessions so the reaper spares it.

**State & memory**
- **Cross-session memory** — durable `LOG.md`, its recent tail injected into every session.
- **Plain-file state** — crash-safe and observable; no database or daemon ([details](#state-and-memory)).
- **Rolling summaries** — cheap progress digests for the dashboard and supervisor.

**Control & observability**
- **Live TUI + standalone web UI** — same state, two views ([Interfaces](#interfaces)).
- **Chat supervisor** (`/rlt:supervise` · `/rlt-supervise` · `$rlt-supervise`) — status and steering by chat in a second agent session; from your phone via Claude Code's mobile app.
- **Session-granular steering** — `rlt send inject / budget / pause / resume / wake / stop`.
- **Automation-friendly** — `--json` output and meaningful exit codes.

**Works with your setup**
- **Claude Code, OpenAI Codex or GitHub Copilot** — subscription or API key; the worker inherits your agent's MCP servers, plugins, hooks, and skills.
- **Tool-agnostic hooks** — wire in your own code graph, linter, or memory via lifecycle hooks + prompt includes.

## Workflows in Rust

Relentless is Rust. A workflow is a Rust program on rlt's calls (`run`, `evaluate`, `attempt`, `rollback`, `gate_*`,
`fork`, `merge`, `block`) and the `relentless::workflow` blocks, with any control flow: `if`, best of N, cycles, forks.
Direct style is the general case: each call is an atom, and Rust's own `;`, `if`, `for` and `loop` are the combinators.

A workflow file is the same term as data, lowered onto the machinery rlt already has: the **loop shape** (a top-level
`until` over agent atoms: one job, repeated in fresh sessions until its condition holds; [below](#the-workflow-file-atoms-and-the-term))
runs on the loop engine, the **process shape** (phases of atoms, gates, lists, choices;
[WORKFLOW_FILES.md](WORKFLOW_FILES.md#the-process-shape)) on the runner. Four things the loop shape cannot do, each of
which is an `if` or a `for` in Rust:

| you want | the loop shape | Rust |
|---|---|---|
| skip an atom based on an evaluation | ✗ — a lap runs every entry | `if rlt.evaluate(&x).met() { continue }` |
| **not run** an expensive evaluator unless cheap ones pass | ✗ — every run-set evaluator runs after every verified session | `rlt.evaluate(&cheap).met() && rlt.evaluate(&slow).met()` |
| a bound that changes with what the run learned | ✗ — `max:` is a literal | any expression |
| state that changes *within* a cycle | ✗ — evaluation rows land per attempt | a local variable |

The second row is the one that costs money: a 40-minute load test in a YAML run-set executes after
**every** verified session; in a driver, `&&` short-circuits and it runs only where it matters.

It is the **same machinery**: `rlt.run()` dispatches an agent atom through the identical primitive the loop engine
does, so session isolation, the attempt (keep or roll back), memory, evaluators and the ledger all behave identically.
A Rust workflow is a compiled program; a workflow file is data that `rlt check`, `rlt show` and scenarios can read.

```rust
let rlt = Relentless::open(".")?
    .limits(Limits { tokens: Some(40_000_000), cost: None,
                     sessions: Some(300), wall_time: Some(36000.0), work_time: None })
    .on_regression(OnRegression::Rollback);

let cycle = rlt.pos("cycle", 20);              // the breadcrumb the TUI renders
for c in 1..=20 {
    cycle.update(c);
    rlt.check_limits()?;                       // ceilings are OPT-IN — they fire here

    rlt.run(&implement)?;                     // stages on a session branch; nothing merged yet
    if !(rlt.evaluate(&tests).met() && rlt.evaluate(&load).met()) {
        continue;                              // `&&` IS the cost gate: `load` never runs when red
    }
    rlt.attempt()?;                               // land the whole span, or discard it per policy
}
```

The same flow can be a **term**, a value of `Workflow` built with `relentless::algebra` (in the prelude) and run by
`rlt.run_workflow(&term)`. Worth it when the flow is data: built once, passed around, checked by `rlt.check(&term, ..)`
before it runs:

```rust
let fix = |name: &str| agent(Atom::new(name).prompt("Make the tests pass."), Contract::default().post("tests"));
let term = script("deps", "make deps")                       // seq: `>>`
    >> until("tests AND load", 20, fix("implement"))         // until, with its bound
    >> (fix("again") | gate("human", "Still red: go on?"));   // choice: `|`, each try an attempt
rlt.run_workflow(&term)?;
```

Protected paths work the same way on this path: `Atom::template().write_deny(["tests/oracles/"])`
accumulates down the template chain like `readonly`, but nothing — not `.writable()` — subtracts from
it. An atom that changed a protected path makes the next `attempt()` return `RolledBack`, whatever the
evaluators and `on_regression` say.

**`run()` stages, `attempt()` lands** — a driver that never attempts loses nothing
(every session is committed on its own branch) but never advances the base branch either. Evaluators are
**lazy and memoized until the next `run()` or attempt**, which is what makes `&&` a real cost gate rather than a style choice.

A crashed run resumes with `Relentless::open_with(".", Opts { resume: true })`: completed calls are answered
from `rlt/private/calls.jsonl` — no worker, no ruler, no tokens — back as far as the last attempt that
landed. Your loop is never serialized; it runs from the top and its own control flow walks it back.

Full surface, the resume rules, and the three things a driver author must design around:
[`docs/RUST_API.md`](RUST_API.md). Working drivers: [`examples/workflow.rs`](../examples/workflow.rs)
and [`examples/selfimprove.rs`](../examples/selfimprove.rs), with
[`examples/workflow.yaml`](../examples/workflow.yaml) as the same workflow in YAML plus an honest list
of what it loses.

## The workflow file: atoms and the term

A workflow file of the loop shape: the top-level `until` says *what done means*, the **term** under it *how the run spends its sessions
getting there*. Most projects need one plain atom; the power shows up on long, open-ended runs.

An **agent atom** is a role (an agent, a model and an effort, declared under `roles:`) plus its prompts — a
body of overrides over `defaults:`, named under `atoms:`. The term of the loop shape laps over entries naming
them:

```yaml
roles:
  worker: { agent: "claude" }
  reconsider: { agent: "codex" }     # a DIFFERENT vendor — the perspective diversity is the point
                                   # (no model: — Codex picks its own; naming one is a hard 400)
atoms:
  worker: {}                       # pure defaults, on the role `worker` — the grunt worker
  reconsider:
    role: reconsider
    prompt: >
      Assume the current approach is wrong. Name 2-3 fundamentally different approaches,
      pick one, and write the rejected ones and WHY into your scratch note.
    stage_only: true              # no DoD evaluators run → nothing merges; this atom's work STAGES

workflow:
  until: all_goals
  do:
    seq:
      - { until: "NOT stalled", max: 4, do: worker }
      - reconsider
```

A long prompt does not have to live in the workflow file: `prompt_file: "prompts/reconsider.md"` (and
`role_prompt_file:`) reads it from a file next to the workflow file instead — re-read at every session start,
so an edit applies from the next session, with each version's hash recorded in `rlt/private/prompts.jsonl`
([details](WORKFLOW_FILES.md#prompts-from-files--prompt_file-role_prompt_file)).

An entry is tiny: an atom's `NAME`, or `{ until: <condition>, max: N, do: NAME }` (the `<condition>` is the
same grammar as the top-level `until`, checked after each dispatch; the bound is mandatory). The `seq`
repeats from the top until the top-level `until` holds or `abort_if` fires.

⚠ **Two things about an entry's `until:` that decide whether a term does what you think.**

**There is no `when:` in the loop shape** — a lap dispatches *every* entry, in order. `reconsider` above runs on every
lap, not only after a stall. The loop shape cannot say "step back **only when** stalled"; that is
conditional dispatch, and in a [workflow in Rust](RUST_API.md) it is an ordinary `if`.

**`max:` is a contract, not a budget.** An entry that spends its whole bound with the condition still
false has failed, and the run **aborts** naming the bound and the condition — it does not quietly
advance. Exhaustion and convergence used to take the same branch, which meant an entry burning four
sessions against an evaluator that was *timing out* looked exactly like an entry that had succeeded. Pick
these numbers as the point at which a human should be told, because that is what they now mean.

**Why per-atom *agents* is the headline, not a bonus.** The clearest finding in the reflection
literature is that an agent reflecting on its own reasoning tends to *reinforce* the flaw rather than
escape it — unless the reflection comes from a **different perspective**. A different **vendor** is the
strongest diversity available (different training, priors, failure modes): **a Claude rabbit hole is
not necessarily a Codex rabbit hole.** So a stall-triggered `reconsider` atom on a *different agent* is
a sharper instrument than "a stronger model of the same agent". And because `rlt` already resets
context every session and carries state in git + memory (both agent-agnostic), swapping vendor between
sessions **costs nothing** — there is no conversation to hand over.

**Plus cost.** Most sessions in a long run are grunt work — run them on a cheap model/agent, and spend
the strong one only on the step-back. The repeated `worker` on a cheap agent, `reconsider` on the
expensive one.

The `stalled` builtin (a library evaluator over the evaluation history) is what BOUNDS the grunt repeat —
it does not *trigger* the next entry, since every entry runs every lap; a
`stage_only: true` atom **stages** its work rather than merging it, and the next verified atom attempts the
whole span — so a red-team detour can never get the *next* session rolled back in its place. See
[`examples/p-vs-np/`](../examples/p-vs-np/) for a full term, and [`docs/WORKFLOW_FILES.md`](WORKFLOW_FILES.md#the-loop-shape)
for the complete grammar.

## Evaluators and conditions

An evaluator is any command that prints an **evaluation** as JSON to stdout. Only `met` is required; the rest
are optional:

```jsonc
{
  "met":       true | false,   // required — did this goal pass?
  "value":     <number>,       // optional — a count or percent (drives the progress bar)
  "max":       <number>,       // optional — the denominator for value
  "target":    <number>,       // optional — the value that counts as "done"
  "rationale": "<one line>",   // optional — shown on the dashboard
  "evidence":  ["<file>", ...] // optional — files the evaluation cites; rlt keeps a copy
}
```

So a **binary** evaluator can print just `{"met": true}`; a numeric one might print, as **one** example:

```json
{"met": false, "value": 18, "max": 28, "target": 28, "rationale": "18/28 tests pass"}
```

**Evidence survives the evaluator.** An evaluator writes its working files (a SARIF report, a benchmark, a
diff) to `$RLT_EVALUATOR_SCRATCH`, which is per session and transient. Name a file in `evidence` and rlt
copies it to `rlt/private/evidence/<run_id>/<session>/<evaluator>/` after verifying, records the copy on the
evaluation's ledger row, and lists it in the run report — so a pull request can show *why* an attempt
passed or failed. Only regular files inside the scratch or the project are kept; anything else is
refused and recorded. One run copies at most `evaluator.evidence_max_mb` (default 100)
([details](WORKFLOW_FILES.md#evidence--what-rlt-keeps)).

`rlt` uses the last JSON object on stdout, so an evaluator can log freely and print its evaluation last. There
is no `type:` field — an evaluator that emits a `value` shows partial progress; one that emits only `met`
is binary.

**Two flavours, chosen by extension.** An evaluator is a **file whose name is the evaluator name**
(`<name>.sh` or `<name>.md`), resolved in `evaluators/` next to the workflow file first, then in the project's
`rlt/evaluators/`, then in `~/.rlt/evaluators/`, the standard library rlt installs from its binary
([where files are found](WORKFLOW_FILES.md#where-files-are-found)):

- **`.sh` → a script evaluator.** Its stdout is the evaluation JSON. It runs from the project root with
  `RLT_SESSION` / `RLT_STEP` / `RLT_EVALUATOR` / `RLT_PROJECT_DIR` in the env (a script evaluator can even
  shell out to `claude -p` itself).
- **`.md` → a rubric evaluator, and the file IS the rubric.** It declares the files it reads in its own YAML
  **frontmatter** (`inputs: ["diff", "src/main.rs"]`) — one self-contained file, no `kind:` tag, no
  registry. `rlt` builds the prompt from your rubric plus those inputs (wrapped so the repo content is
  fed as *untrusted data* the evaluator is told never to obey), runs it **isolated** on the RULER (the
  role `ruler`) — `--setting-sources user` + `--strict-mcp-config`, no `--dangerously-skip-permissions`
  — and extracts the evaluation. The evaluator model is the RULER's, set once for the whole run.

Ready-made **parameterless** evaluators ship inside the binary and install to `~/.rlt/evaluators/`
(`cargo_test`, `build_ok`, `lint_clean`, `git_clean`, `no_regression`, `stalled`, `cmd_exit`,
`grep_count`) — name any of them in a condition and it just resolves. Copy one into `rlt/evaluators/` to
shadow it by name. The source lives in [`plugin/evaluators/`](../plugin/evaluators/) + [`plugin/rubrics/`](../plugin/rubrics/).

**Compose evaluators into your DoD.** Each evaluator checks **one clause**; the top-level `until` composes them into the
whole of it — any boolean of evaluator names (`a AND b`, `a OR b`, `NOT c`, with parentheses), plus numeric
accessors (`coverage.value >= 80`) and aggregates (`met_fraction >= 0.75`, `count_met >= 3`). So
The `until` *is* your DoD, as a condition.

`abort_if` takes the same grammar but is **not** part of your DoD: it is a ceiling (budget, time,
a regressed invariant, an evaluator error) that aborts the run as a failure. Done is one thing; giving up
is another:

`notify_if` takes the same grammar again, and is the one clause that **doesn't end the run**: when it's
true, `rlt` runs `notify.cmd` and the loop keeps going. Done is one thing, giving up is another —
*asking for help* is a third, and it must not stop the loop to do it:

```yaml
abort_if: "any_regressed(invariants) OR over_budget"     # optional guard — exit 3 — see docs/WORKFLOW_FILES.md
notify_if: "stalled"                                     # optional PING — the loop KEEPS RUNNING
notify:
  cooldown_sessions: 5                                   # at most one ping per 5 sessions (default 3)
  cmd: ["curl -s --max-time 10 -d {{reason}} ntfy.sh/my-topic"]     # bound it: delivery is FOREGROUND
workflow:                                                # both must hold — exit 0
  until: "outputs_two AND tests_pass"
  do: worker
```

`{{reason}}` is the rationale of an evaluator named in the expression (`met` first, then highest `value`) —
a heuristic, not proof of which subterm fired. It, plus `{{project}}` / `{{session}}` / `{{step}}`, is
substituted **shell-quoted by `rlt`** — so never wrap a placeholder in quotes of your own. Which clause
a detector sits in *is* your human policy: none = pure autonomy, `notify_if` = tell me but keep going,
`abort_if` = stop. Put
**worker-authored** signals in `notify_if` only, or the agent gains a way to end its own run — the
tradeoff, and the copy-ready `stuck` / `blocked` detectors, are in [`docs/WORKFLOW_FILES.md`](WORKFLOW_FILES.md#the-three-stuck-detectors).

**Numbers that may only get better: the ratchet.** An invariant keeps a `met` from flipping back; a
ratchet keeps a *number* from sliding back. Name the evaluator under `invariant.ratchet` with the direction
that is better and a tolerance for noise, and a session that makes it worse beyond that is rolled back
like any other regression:

```yaml
invariant:
  ratchet:
    complexity: { direction: "down", tolerance: 0.5 }                 # reference = last kept value
    coverage: { direction: "up", tolerance: 1.0, baseline: 71.0 }     # seed the first reference
abort_if: "consecutive_rollbacks >= 3 OR oscillating OR over_budget"
workflow:
  until: "tests_pass"
  do: worker
```

`consecutive_rollbacks` (damage: the agent keeps making things worse) and `oscillating` (it fixes A,
breaks B, then fixes B and breaks A) are counted by the attempt itself, in rlt's memory — not read from a
file the worker could touch — so unlike `stalled` they are safe in `abort_if` on every isolation tier.
The full rules (references, drift warnings, which sessions count) are in
[`docs/WORKFLOW_FILES.md`](WORKFLOW_FILES.md#the-ratchet--numeric-no-regression).

**Measured evaluators without a script: swe-metrics.** Most quality gates measure software — complexity,
duplication, vulnerabilities, secrets. With [swe-metrics](https://github.com/ssenge/swe-metrics) on
`PATH`, declare such an evaluator in `evaluators:` instead of writing a script that runs a tool and parses it:

```yaml
evaluators:
  cc_p95: { metric: { id: "complexity.cyclomatic", stat: "p95", tool: "lizard" }, max: 10 }
  vulns: { metric: { id: "dependencies.vulnerabilities", labels: { severity: ["critical", "high"] } }, max: 0 }
  quality: { score: { definition: "swe-default", version: "2" }, min: 80 }
invariant:
  ratchet:
    cc_p95: { tolerance: 0.5 }     # `max:` already says lower is better
workflow:
  until: "tests_pass AND quality AND vulns"
  do: worker
```

All such evaluators of a session share ONE `swe-metrics measure` (and its SARIF is kept as evidence). A
metric that was not measured — its analyzer skipped or failed — makes the evaluator **error** with the
analyzer's reason; it is never met. The score is computed against the report of the last kept state,
so a metric that got worse costs points. Selectors, `combine`, `scope: changed` and the score's
comparability rules are in [`docs/WORKFLOW_FILES.md`](WORKFLOW_FILES.md#evaluators-built-on-swe-metrics--metric-and-score).

On a `container` run swe-metrics runs where every evaluator does — in `evaluator.image`, on a read-only
project, with a fresh home per call — so it must be in that image, not on the host. The reference image
holds it with all its pinned tools; it is built from your swe-metrics checkout, and trivy reads the
host's vulnerability database read-only (seed it with `trivy image --download-db-only`):

```sh
docker/swe-metrics/build.sh ~/src/swe-metrics      # → rlt-swe-metrics
```
```yaml
evaluator: { image: "rlt-swe-metrics" }                # add your script evaluators' toolchain to it
```

**Several tools for one question: groups.** When three tools measure the same thing and disagree, name
them once and count over just them — *k of n* is a threshold in the condition, never on the group:

```yaml
groups:
  static_quality: ["sonar", "codescene", "lizard"]
merge_requires_improvement: true                           # optional: merge only sessions that improved something
workflow:                                                    # two of three; all of them: all_goals(static_quality)
  until: "tests_pass AND count_met(static_quality) >= 2"
  do: worker
```

A group named in the top-level `until` is part of your DoD, and the attempt verifies it **net**: a session in which one
tool flips to unmet while another flips to met is not a regression; one that loses ground is rolled back.
With `merge_requires_improvement`, a session that regressed nothing but also moved no goal and no ratchet
(a pure reformat) is not merged — recorded `no_improvement`, which is not a rollback. Details in
[`docs/WORKFLOW_FILES.md`](WORKFLOW_FILES.md#evaluator-groups--k-of-n).

The rule that makes it a moat: **`rlt` runs the evaluators, never the agent.** So make the evaluators check
the resulting artifacts — tests, a compiler, a proof checker — not the agent's claim about it — the agent will often enough hallucinate that a job is done.

## Steering a running workflow

You can't interrupt a headless agent mid-thought (a platform limit), so steering is
**session-granular**: queued on a bus, applied at the next `INJECT`.

```bash
rlt send inject "focus on the auth module; it's the blocker"
rlt send budget 8000000        # change the token ceiling mid-run
rlt send pause                 # …and `rlt send resume`
rlt send wake                  # end a rate-limit wait now (≥ 60 s after the limited attempt)
rlt stop "done for today"      # graceful stop at the next ATTEMPT
```

A **rate-limit wait** is the one place a command acts between sessions: the waiting loop polls the
bus every second, so `wake` (or `resume`) starts the next attempt and `stop` ends the run (exit 5) right
away. If the agent is still limited, rlt notices and waits again. An interrupted run — Ctrl-C, `rlt
stop`, a crash — continues with `rlt run <file> --resume`: same run id, the next session number, back to its
last kept attempt; the cut-off session's work waits on `refs/rlt/partial/<run>/<session>`, and the next session of the same atom
is told of it (an agent atom of the process shape: the section "Work a stopped session left", `docs/WORKFLOW_FILES.md`).

⚠ **Every `rlt send` needs a workflow running** — it is refused otherwise, naming the prerequisite.
A steering message with nothing to steer is not queued, it is a landmine that fires at the startup of
whatever runs next. Stale commands are purged when a workflow starts. (Answering a human ask is
different and needs no running workflow — it is `rlt answer`, not a `send`.)

Or skip the exact commands: tell your `/rlt:supervise` session in plain English — *"inject: focus on
the auth module", "raise the budget to 8M", "pause for now"* — and it runs the right `rlt send` for
you.

`Ctrl-C` or `rlt stop` shuts the agent and the loop down cleanly — no orphaned worker, ledger
finalized, base branch untouched.

## Gates: when a human is unavoidable

Steering above is *you* interrupting the loop. This is the loop needing *you*: an approval before a
deploy, a value only you have, a real-world action no agent can perform, a task the agent failed.

> **Off by default.** Declare no human call and the run is fully unattended, exactly as before this
> existed. Only a Rust driver can make the loop *wait*, and only where its author wrote the call;
> a loop-shaped workflow has no `gate`. The worker's channel is opt-in per project and can never stop the loop.

**The worker asks and exits** — once you have turned that channel on by adding the paragraph from
[Letting the worker ask](WORKFLOW_FILES.md#letting-the-worker-ask) to your `RLT.md`. It never waits (a session
is a paid subprocess holding a git branch), so the question is recorded, you are paged, and the answer
arrives at the top of its next brief:

```bash
rlt gate bool   "Firewall piercing for :443 requested. Done?"
rlt gate choose "Which store?" --option postgres --option sqlite
rlt gate input  "Which instance is prod?"
```

**A Rust driver may block**, because driver code runs *between* sessions. Only in Rust, at a call
site a human wrote — a loop-shaped workflow has no `gate`, so it never blocks:

```rust
let ok = rlt.gate_bool("Deploy v2.3 to prod?")?;      // blocks until answered
```

**Answering.** No workflow need be running — an ask outlives the run that raised it. Three channels,
one validator behind all of them, so a value off a closed option list is refused identically:

- the **CLI** below;
- the **web UI** — `rlt serve` renders open asks above the scoreboard, with a button per option;
- `POST /api/answer` `{"id":…,"value":…}` for anything else that can speak HTTP.

```bash
rlt status                    # lists open asks: id, question, how long it has waited
rlt answer 4f2a 2             # a choice: the option name, or its 1-based number
rlt answer 4f2a yes           # a yes/no ask
```

An answer off the recorded option list is refused with the options re-printed, and the ask stays
open. The first answer wins. An answer is written to `rlt/private/asks.jsonl`, which a confined
worker cannot write — **that** is what makes "a human approved this" mean something. It is not put on
the steering bus: an answer is a durable fact, not a message to a running workflow, which is why it
is `rlt answer` and not `rlt send answer`.

There is **no timeout**: an idle process spends no tokens, and `rlt stop` interrupts a wait. Two
rules keep that safe:

- **`work_time` excludes waiting.** Ceilings keep firing while blocked, so bound a run with humans in
  it on `work_time` (effort), not just `wall_time` (a deadline) — otherwise an overnight question
  aborts a healthy run. Both are **seconds**.
- **An answer unblocks the run; an evaluator still owns the evaluation.** Never let a human's "done" satisfy
  a goal — re-run the check that looks at the world.

⛔ **Never ask for a secret's value.** The question and answer are written to disk. Ask for the
credential to be *placed* (env, keychain, `.env`) and confirm with `rlt gate bool`.

→ [Asking a human](WORKFLOW_FILES.md#asking-a-human-gate) · worked driver: [`examples/gate.rs`](../examples/gate.rs)

## State and memory

`rlt` keeps **no state in a database or a long-running daemon**. Config lives under `<project>/rlt/`
(committed: `loop.yaml`, `RLT.md`, evaluators); runtime state lives in **two** gitignored, auto-created
directories beside it — plus git itself. The loop is the single *writer* of the private half; every
*reader* (the TUI, the web UI, `/rlt:supervise`, `rlt status`) reads the same files, so you can attach
any number of views to a running loop without coupling any of them to it.

The two directories are split by **who may write them** — *if the worker writing it could change when
the loop ends, what it may spend, or what rlt believes happened, it is private:*

```text
<project>/rlt/
  loop.yaml · RLT.md · evaluators/    COMMITTED — your workflow file, your graders
  state/                          GITIGNORED — the WORKER writes it (rlt reads it as untrusted input)
    STATE.md  wiki/  sessions/  spawns.json  spawns/  BLOCKED.md
  private/                        GITIGNORED — RLT writes it; a CONFINED worker cannot
    INSTRUCTIONS.md  LOG.md  state.json  project.json  evaluations.jsonl  bus/  run.pid  run.log
```

- **`rlt/private/state.json`** — the live scoreboard snapshot (evaluators, the current atom + its agent,
  tokens, phase, activity tail), written atomically after each change. The TUI, `rlt serve`, and the
  supervisor read this.
- **`rlt/private/evaluations.jsonl`** — the append-only, safety-critical ATTEMPT record: one line per evaluation,
  stamped with its merge outcome. The attempt's "was previously met" and `stalled` both read it.
- **`rlt/private/run.pid`** · **`rlt/private/run.log`** — the loop's liveness (double-run guard, `rlt stop`
  target) and its log when detached.
- **`rlt/private/bus/`** — the steering queue: `rlt send …` writes a command here; the loop drains it at
  the next `INJECT`. Private because it is the *operator's* channel — `rlt send budget` would otherwise
  let a worker raise its own token ceiling.
- **`rlt/private/project.json`** — the run-history ledger (`rlt history`): lifetime sessions/tokens across runs.
- **`rlt/RLT.md`** (committed) — the stable scope/goals/architecture the worker reads for
  orientation; human-owned, rarely edited. **`rlt/state/STATE.md`** — the forward "what to do next"
  advice the **worker** rewrites each session; gitignored, so it survives a session rollback (the code
  attempt is thrown away, the advice about it is not).
- **`rlt/private/INSTRUCTIONS.md`** — regenerated by **rlt** every session and pointed at by the worker's
  entire `-p`; rlt composes it from the atom's role + `prompt:`, a recent tail of memory, any queued
  steering, and pointers to `RLT.md` and `STATE.md`. Disposable; the worker reads it and never edits it —
  it is the worker's *orders*, so rewriting it would launder instructions past you.
- **`rlt/private/LOG.md`** — durable cross-session memory (`what we tried and rejected`), written by
  **rlt** (never the worker); its recent tail is injected into every session. The worker's own
  contribution arrives as a scratch note in `rlt/state/sessions/` that rlt sanitizes on the way in.
- **git commits** — the actual *work* state. **rlt** commits each session's work on its own branch (the
  worker never runs git) and attempts it; the next **fresh** session resumes from the filesystem + `LOG.md`.
  Git *is* the memory between sessions.

**The worker's wiki is an OKF bundle.** `rlt/state/wiki/` is the worker's durable knowledge base — one
concept per markdown file with a `type:` in its frontmatter, cross-linked, plus a reserved `index.md` and
`log.md` — in the [Open Knowledge Format v0.2](https://github.com/GoogleCloudPlatform/knowledge-catalog/blob/main/okf/SPEC.md),
so other tools (and an Obsidian vault opened on `rlt/`) can read it as is. rlt writes nothing into it;
the brief tells the worker the format. `rlt wiki lint` checks it, and exits 1 if it is not conformant —
see [the wiki](WORKFLOW_FILES.md#the-wiki-okf-v02-and-rlt-wiki-lint).

**`rlt/private/` is carved out of the sandbox's writable set.** Under `isolation: sandbox` or
`container`, the worker may write the project dir and its own `rlt/state/` but writes to `rlt/private/`
are refused by the kernel — otherwise a confined worker could append forged `merged` rows to
`evaluations.jsonl`, make `stalled` report met, and end its own run under `abort_if: "stalled"`. **Reads
are untouched**: the worker still reads its brief and evaluators still read the ledger. Under the default
`isolation: none` the worker has your whole filesystem and no directory layout changes that — see
[isolation](WORKFLOW_FILES.md#isolation--blast-radius-jail-a-different-axis-from-session-isolation).

**Protected paths are checked, not just carved out.** `rlt/private/` is protected by the kernel
alone, so under `none` it is a protocol boundary. The paths you list in `invariant.protected` get more: rlt
snapshots them before every worker and compares after it, on every tier, and rolls back a session
that changed one — see [protected paths](WORKFLOW_FILES.md#protected-paths--invariantprotected-readonly-writable).

> **Upgrading an existing project?** The private files used to live in `rlt/state/`. Nothing there is
> tracked, so the migration is a `mv` — see
> [Migrating an existing project](WORKFLOW_FILES.md#migrating-an-existing-project).

Because the log on stdout is the source of truth and `state.json` is just a view of it, a run is
**crash-safe and observable**: `tail`/`grep`/`cat` the files, kill and restart, inspect mid-run —
nothing important is hidden in process memory.

## Your agent's setup carries in

`rlt` bundles no tools of its own. `RUN` is an ordinary `claude -p` / `codex exec` / `copilot -p`
call, so it **inherits your agent's environment** — MCP servers, plugins, settings, and hooks all keep
working inside the worker, and `/rlt:new` will even detect your active MCP servers / skills / hooks
and offer to wire them into the loop (via `hooks:` + `prompt_includes:`). Nothing is hardcoded;
whatever your agent has, the worker gets.

Running an agent headlessly does impose real limits — worth knowing up front:

- **Don't rely on invoking a skill by name** inside the worker. Inline the content you need into
  `rlt/RLT.md` rather than calling `/some-skill`.
- **No mid-session interruption** (a platform limit on all three), so steering is session-granular —
  queued on the bus, applied at the next `INJECT`.
- **The worker runs with full tool access**, because a headless agent can't answer permission
  prompts: `--dangerously-skip-permissions` (Claude), `--dangerously-bypass-approvals-and-sandbox`
  (Codex), `--allow-all-tools` (Copilot). Narrow it with `worker_args`, which passes flags **verbatim
  to your agent** — so use that agent's own vocabulary (e.g. Claude's `--allowedTools Edit,Bash`,
  Copilot's `--max-ai-credits 50`).
- **MCP servers that need interactive auth** (an OAuth login, say) may be unavailable in a headless run.
- The **evaluator & summarizer** sessions are deliberately **read-only**, so the agent can't steer the
  process that grades it. Same guarantee, three mechanisms: Claude `--strict-mcp-config` +
  `--setting-sources user`; Codex `--sandbox read-only`; Copilot by withholding `--allow-all-tools`.

## Interfaces

Two ways to watch a run — same live state, two views — plus a chat supervisor:

<p align="center">
  <img src="../assets/dashboard.png" alt="rlt dashboard — the live TUI scoreboard, goals, and activity tail" width="49%">
  <img src="../assets/web.png" alt="the rlt web UI — scoreboard, controls, and activity log" width="49%">
</p>
<p align="center">
  <sub><b>TUI</b> (<code>rlt dashboard</code>) &nbsp;·&nbsp; <b>Web</b> (<code>rlt serve</code> + the SvelteKit app in <code>src/web/</code>)</sub>
</p>

| | |
|---|---|
| **TUI** | `rlt dashboard` — live scoreboard, goals, activity tail. `Tab` focus · `↑↓` `PgUp` `PgDn` `g` `G` scroll · `f` follow · `q` quit. `--once` prints a one-shot snapshot for CI/SSH. |
| **Web** | A standalone SvelteKit app in [`src/web/`](../src/web/). The binary stays UI-free and exposes a thin JSON API. |
| **Supervisor** | `/rlt:supervise` (Claude) · `/rlt-supervise` (Copilot) · `$rlt-supervise` (Codex), in a second agent session — status and steering by chat; a Claude session is reachable from the mobile app. Reads the snapshot only, not the workers' output. |

```bash
rlt serve                              # JSON API on :7878
cd src/web && npm install && npm run dev   # the web UI on :5173
```

## CLI reference

`<file>` is a workflow file, of any name and place: its term lowers onto the loop engine (a top-level `until`) or the runner (a `seq` of phases at the top
level); `rlt run` tells them apart. Global flag, valid on every subcommand: `--dir <path>` (project root,
default `.`; `--project <path>` is the same flag).

| Command | What it does | Flags |
|---|---|---|
| `rlt init` | Scaffold a **placeholder** workflow file you must then edit — a blank-slate fallback. Prefer `/rlt:new`, which fills it in from your project. Writes `rlt/loop.yaml` + `rlt/RLT.md` + a starter evaluator. | `--agent <a>` shape it for that agent · `--force` overwrite |
| `rlt doctor [<file>]` | Diagnose the setup: **every agent the file names** is on PATH, the file parses, conditions valid, evaluators resolve, **the agents can do what the file asks**, skills installed | `--json` versioned report: every backend (installed, path, version, capability flags), the isolation tiers this host offers, every problem with its path in the file · `--containers` only the container side |
| `rlt check <file>` | Validate a workflow file + its evaluators exactly as `rlt run` would at startup, listing **every** problem at once (each with a dotted path into the file). Runs no evaluator, no agent. Exit 1 on any problem; a file of the process shape prints its evaluation JSON | `--json` (loop shape) |
| `rlt schema workflow` | Print the JSON Schema of a workflow file, generated from the types rlt parses into | |
| `rlt skills install` | Install the `rlt-*` skills where your agent looks (`.claude/skills/` for Claude, `.agents/skills/` for Codex + Copilot) | `--agent <a>` (default: the agent whose shell you are in) · `--user` install under `$HOME` |
| `rlt plan <file>` | Run every run-set evaluator of a loop-shaped workflow once and print the starting scoreboard (a dry run) | |
| `rlt run <file> [<project>]` | Run a workflow file on a project (default: the current directory). The loop shape runs until its `until` holds (or `abort_if` fires); the process shape runs its phases. Writes `rlt/private/report.json` on every ending. A flag of the other engine is an error | both: `--resume` continues the last interrupted run (same run id, next session, back to its last kept attempt; refused for a different file) · the loop engine: `--max-sessions <n>` (0 = unlimited) · `--detach` / `-d` · `--report-json` logs to `rlt/private/run.log`, prints only the report · `--base-branch <ref>` overrides `session_isolation.base_branch` · the runner: `--from <step>` · `--until <step>` · `--note <text>` / `--note-file <f>` (`--decided`) · `--reset` · `--reentries <n>` · `--scenario <s.yaml>… --projects <dir>` ([details](WORKFLOW_FILES.md#the-process-shape)) |
| `rlt show <file>` | The process shape's read-only views; runs nothing | `--list` the numbered steps as JSON · `--overview` a Markdown table per phase · `--brief <step> <project>` what an atom's worker and critic get · `--report map\|timeline\|profile <project>` what a run left |
| `rlt evaluate <file> <name>` | Resolve **one** evaluator of a workflow file by name and print its raw evaluation — for authoring evaluators | |
| `rlt status` | The loop's latest scoreboard, from its snapshot (cheap; re-runs no evaluators) | `--json` the versioned live status (`docs/schemas/status.v3.json`) |
| `rlt history` | This project's run history, newest first, plus lifetime totals | `--json` (each run with its usage totals) |
| `rlt dashboard` | Live TUI | `--once` one-shot text snapshot |
| `rlt serve` | JSON API for the web UI: `/api/state`, `/api/history`, `/api/health`, `/api/process`, `/api/gate`, `/api/reviews`, `/api/projects`, `/api/ui`, `POST /api/send`, `POST /api/answer`, `POST /api/run`, `POST /api/projects` | `--port <n>` (7878) · `--cors-origin <url>` · `--token <t>` · `--projects <folder>` · `--process <file>` ([the web UI of a process](WORKFLOW_FILES.md#the-web-ui-of-a-process)) |
| `rlt spawn` | *(used by the worker, not to start the loop)* track a long child task so the reaper spares it and the next session polls it | `--name <n>` · `--reason <why>` · `-- <cmd…>` |
| `rlt stop [reason]` | Graceful stop at the next session boundary (the one top-level steering alias) | |
| `rlt send <cmd>` | Steering for a **running** workflow, applied at the next session boundary. Refused if none is running | `inject <text>` · `budget [total]` · `pause` · `resume` · `wake` (end a rate-limit wait now) · `stop [reason]` · `note <text>` · `answer <id> <value>` · `approve <id>` · `deny <id>` |
| `rlt answer <id> <value>` | Answer an open human ask. Needs NO running workflow — an ask outlives the run that raised it. A value off a `choose`/`bool` ask's options is refused (exit 1) | `--json` `{schema_version, accepted, reason, id, answer}` |
| `rlt gate <kind>` | *(used by the worker, not the operator)* ask a human. **Records and exits — it never waits** | `bool <q>` · `choose <q> --option … --option …` · `input <q>` |
| `rlt wiki lint [path]` | Check the worker's wiki (`rlt/state/wiki/`, or any `path`) against OKF v0.2: frontmatter with a non-empty `type` on every concept, a valid `index.md` and `log.md`. Read-only. Exit 1 on any violation | `--json` (`docs/schemas/wiki_lint.v1.json`) |

`rlt run` exit codes, so automation can branch on the outcome: **0** the `until` holds · **1** hard
error · **3** a guard fired (`abort_if`) · **4** hit `--max-sessions` · **5** an operator stopped it
(`rlt stop`, SIGTERM, SIGINT) · **7** free disk fell below `min_free_disk` (the run is stopped, not failed: free space and
`--resume`). The run report's `outcome` says the same thing and is authoritative — see [Embedding rlt](#embedding-rlt-stable-interfaces).
A process run exits **0** done · **3** halted (an escalation, a human's no) · **6** an atom's repair limit is
spent · **1** an error ([exit codes and the record](WORKFLOW_FILES.md#exit-codes-and-the-record)).

> ⚠ **5 is new, and it changed.** An operator stop used to report **0**, sharing it with a met goal —
> so `if rlt run; then ship; fi` shipped on `rlt stop`. A stop is not success. A wrapper that wants
> the old behaviour writes `case $? in 0|5)`.
>
> A **Rust driver** needs `fn main() -> ExitCode { relentless::driver::run(real_main) }` to get these codes
> at all: `-> Result<(), Fatal>` collapses every ending to 1. See [docs/RUST_API.md](RUST_API.md).

## Embedding rlt: stable interfaces

A program that drives rlt — a CI job, an orchestrator running many projects — should depend only on
these interfaces. A breaking change to a JSON document bumps its `schema_version`; a new field is not a
breaking change, so ignore unknown fields.

| Interface | Contract |
|---|---|
| **`rlt/private/report.json`** | How the run ended: `outcome` (`done` · `aborted` · `stopped` · `error`), the reason, session counts, clock, every evaluator's last and baseline evaluation (with the paths of its kept evidence) and ratchet, the stop detectors, the result commit, open asks, how the sessions were set up (`session`: setting sources, the names of the settings `env` keys passed), and usage — per session (`session_log`: worker and ruler apart, the model each agent reported, `input`/`output`/`cache_write`/`cache_read` tokens, `cost_usd` + `cost_source`) and in total. Schema: [`docs/schemas/report.v5.json`](schemas/report.v5.json) (earlier versions superseded). Field reference: [WORKFLOW_FILES.md](WORKFLOW_FILES.md#the-run-report-rltprivatereportjson). `rlt run <file> --report-json` prints it on stdout. |
| **`rlt run` exit codes** | 0 done · 3 `abort_if` · 4 session cap · 5 stopped · 7 disk below the floor · 1 error. The report's `outcome` is authoritative. |
| **`rlt status --json`** | Where a run stands now, from another process, without re-verifying: `running`, `phase`, `current_step`, `session`, `time`, `sessions`, each evaluator's `last` evaluation and `ratchet` reference, `detectors` (`stalled`, `oscillating`, `rollbacks`, `consecutive_rollbacks`, `ratchet_regressed`), `open_asks` with `options`, running `usage` totals, `waiting` (`{reason, agent, until}` during a rate-limit wait, else `null`). Field names match the report. Schema: [`docs/schemas/status.v3.json`](schemas/status.v3.json). Reference: [WORKFLOW_FILES.md](WORKFLOW_FILES.md#the-live-status-rlt-status---json). |
| **`rlt answer <id> <value> --json`** | `{schema_version, accepted, reason, id, answer}`; exit 0 accepted · 1 refused (unknown id, already answered, a value off the options). The answer reaches the worker's next brief, or the driver waiting on it. Schema: [`docs/schemas/answer.v1.json`](schemas/answer.v1.json). |
| `rlt check <file> --json` | `{schema_version, ok, config, problems: [{path, message}], warnings: [{path, message}]}`. `path` is dotted (`atoms.worker.isolation`, `workflow.do.seq[1].until`; `""` = the whole file). Exit 0 valid · 1 any problem. Runs nothing. |
| `rlt doctor --json` | `{schema_version, rlt_version, ok, config: {path, found, valid, evaluators}, backends: [{name, bin, used, installed, path, version, self_sandboxes, capabilities: {reports_output_tokens, reports_cost_usd, supports_resume, supports_effort, detects_rate_limits, supports_one_shot}}], isolation: {none, sandbox, container: {available, mechanism, requested}}, container_engine, container_images: [{image, clis: {<bin>: <version line> \| null}, invisible, error}], network: {mode: open\|allow, allow, sandbox, container}, problems, warnings}`. Exit 0 ok · 1 otherwise. |
| `rlt schema workflow` | The JSON Schema (draft 2020-12) of a workflow file, generated from the parser's own types; `$comment` names the rlt version. |
| `rlt wiki lint --json` | `{schema_version, ok, wiki, exists, files, concepts, problems: [{file, line, rule, message}], warnings}`. Exit 0 conformant · 1 a violation or a missing path. Schema: [`docs/schemas/wiki_lint.v1.json`](schemas/wiki_lint.v1.json). |
| The evaluator evaluation JSON | One line on stdout: `{"met", "value", "max", "target", "rationale", "error"}` — see [Building evaluators](#evaluators-and-conditions). |

```bash
rlt run svc/rlt/loop.yaml svc --report-json --base-branch release > report.json
case "$(jq -r .outcome report.json)" in
  done) ship ;; aborted|stopped) escalate ;; *) page ;;
esac
```

**Headless runs.** `rlt run` never prompts and never starts the TUI; it needs no TTY. With
`--report-json`, everything rlt and its children print goes to `rlt/private/run.log`, and stdout
carries only the report. SIGTERM is treated like `rlt stop`: the worker is killed, the session ends,
the report says `stopped`, and the exit code is 5. `rlt stop --project <dir>` stops a run from another
process. Runs in different project directories share nothing — pid file, scratch directories and the
report are all per project.

Poll `rlt status --json` to watch a run and read `report.json` once `rlt run` has exited:

```bash
rlt --project ./svc status --json | jq '{running, session, step: .current_step.name, waiting, asks: [.open_asks[].id]}'
rlt --project ./svc answer "$id" sqlite --json | jq .accepted
```

**Not** interfaces — internals that change without notice: `state.json`, the rows of
`evaluations.jsonl` and `calls.jsonl`, `project.json`, `attempt.json`, the bus files, everything else under
`rlt/private/` and `rlt/state/`, and the human-readable text of every command. A report that is
**missing** (SIGKILL, OOM, power loss) must be read as `outcome: error`.

## Configuration

You don't normally write this by hand — `/rlt:new` generates `rlt/loop.yaml` (and the evaluator files
under `rlt/evaluators/`) for your project, and `rlt run rlt/loop.yaml` runs it. A workflow file can have
any name and place; one whose term is a `seq` of phases runs on the runner instead of the loop engine. When you want
to tune it: the `roles:` (see [Choosing an agent](#choosing-an-agent)), the `atoms` / `workflow` term,
token and dollar ceilings, the rolling summary, cross-session memory, mandatory per-session git
isolation with a rollback attempt, lifecycle hooks, watchdog thresholds, evaluators-by-name resolution, and
the condition grammar of `until` / `abort_if` / `notify_if` are all documented in
**[`docs/WORKFLOW_FILES.md`](WORKFLOW_FILES.md)**, the process shape's phases and atoms too.

## Examples

- **[`examples/hello-loop/`](../examples/hello-loop/)** — the smallest possible loop, runnable in a
  minute, plus a walkthrough that drives a project to "all tests pass".
- **[`examples/p-vs-np/`](../examples/p-vs-np/)** — the showcase: every feature aimed at one famous
  problem, with a Lean proof checker as the incorruptible evaluator.
- **[`examples/mixed-agents/`](../examples/mixed-agents/)** — a workflow of the process shape whose worker is a command agent (any CLI, described in YAML)
  and whose reviewer is Claude; plays without tokens.
- **[`examples/parallel/`](../examples/parallel/)** — eight units at four lanes, joined in item order; plays without tokens.
  [`examples/forks.rs`](../examples/forks.rs) is parallel work in a Rust driver, and
  [`examples/remote-session/`](../examples/remote-session/) runs an atom on another machine over ssh.

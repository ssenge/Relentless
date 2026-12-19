---
name: rlt-new
description: Set up Relentless for the current project — read existing plans, then generate the workflow file rlt/loop.yaml (roles/defaults/evaluator/atoms/workflow), the evaluator files under rlt/evaluators/, rlt/RLT.md (stable scope) and rlt/state/STATE.md (forward advice) so `rlt run rlt/loop.yaml` can drive the work to completion. Use when the user wants to turn a plan/spec/roadmap into an autonomous agent loop.
disable-model-invocation: false
---

# /rlt:new — set up an Relentless loop for this project

You are setting up **Relentless** (`rlt`): a loop that runs fresh headless agent workers until a
**Definition of Done** — expressed as evaluators — is met. Your job in this skill is to turn whatever
planning material already exists into the files the loop reads, all under the mandatory `rlt/` folder:

- `rlt/loop.yaml` — the workflow file: `roles` / `defaults` / `evaluator` / `atoms` / `workflow` (the term)
- `rlt/evaluators/<name>.sh` (a script evaluator) or `rlt/evaluators/<name>.md` (an LLM rubric evaluator) — one per
  clause of the Definition of Done. **An evaluator IS a goal.**
- `rlt/RLT.md` — the stable scope/goals/architecture each worker reads for orientation (committed)
- `rlt/state/STATE.md` — the forward "what to do next" advice the worker rewrites each session
  (gitignored; rlt composes it + RLT.md + memory into a per-session `rlt/private/INSTRUCTIONS.md` brief)

**Core principle: do NOT replicate spec tooling.** Read what's already there and *translate* it into
evaluators. Only ask the user for what's genuinely missing.

**The model in one sentence: your evaluators DECIDE the attempt — your Definition of Done, made executable.**
Each evaluator decides one clause; the workflow's `until` composes them into "done"; rlt runs the evaluators, never the
worker, so the loop cannot fake its own completion.

`rlt` can drive **Claude Code, OpenAI Codex, or GitHub Copilot** — chosen by the `roles:` you
write into `rlt/loop.yaml`. They are **not interchangeable**, and `rlt` REFUSES to start a run whose loop
file asks for something the chosen agent cannot do. **Step 0 is therefore not optional: get the agent
right, or the config you generate will not start.**

---

## Step 0 — Pick the agent the loop will drive (do this FIRST)

This decides which agent runs the *inner workers*. **There is no default. Do NOT guess, and in
particular do NOT fall back to `claude` just because it appears first in the examples below** — a
`claude`-shaped config handed to a Copilot user silently drives the wrong agent.

**0a. Identify yourself by RUNNING this — you cannot tell from introspection alone:**

```bash
if [ -n "$COPILOT_CLI" ];      then echo copilot
elif [ -n "$CODEX_THREAD_ID" ]; then echo codex
elif [ -n "$CLAUDECODE" ];      then echo claude
else echo "UNKNOWN — ask the user"; fi
```

(Each agent exports its own marker: `COPILOT_CLI=1`, `CODEX_THREAD_ID=<uuid>`, `CLAUDECODE=1`.
If you are nested inside another agent, more than one may be set — the FIRST match above wins,
innermost first.)

**0b. See what is actually installed:**

```bash
claude --version; codex --version; copilot --version
```

**0c. Decide.** The agent running this skill is the sane default for the loop to drive, so propose
the one Step 0a printed — but they are independent choices (you can drive Codex from Claude Code),
so let the user override. **If 0a printed `UNKNOWN`, ASK. Never assume.**

Write it as the role every atom runs on by default, `roles: { worker: { agent: claude|codex|copilot } }`
in `rlt/loop.yaml`. Then obey the matrix below.

### The capability matrix — VERIFIED, do not re-derive

| | claude | codex | copilot |
|---|---|---|---|
| script evaluators | ✅ | ✅ | ✅ |
| rubric evaluators (an `.md` rubric evaluator) | ✅ | ✅ | ✅ |
| summaries (`summary.enabled`) | ✅ | ✅ | ✅ |
| token budget (`limits.tokens`, `over_budget`) | ✅ | ✅ | ✅ |
| thinking effort (`effort:`) | ✅ | ✅ (clamps `max`→`high`) | ⚠️ **not with `model: auto`** |
| rate-limit backoff | ✅ | ✅ | ❌ |
| **dollar cost (`limits.cost`, `over_cost`)** | ✅ | ❌ | ❌ |

### Four hard rules. Break one and the config you write CANNOT START.

1. **`limits.cost` and `abort_if: over_cost` are CLAUDE-ONLY.** Codex and Copilot cannot
   price a session in dollars, so `rlt` refuses the config outright rather than let a spend guard
   silently never fire. **This is checked per atom:** even one atom on a Codex role in an otherwise
   Claude workflow makes a `cost` guard uncoverable — use **`limits.tokens` (output
   tokens)** instead, which works on all three. (Copilot can additionally cap itself with
   `--max-ai-credits <n>` via `worker_args`.)
2. **Codex: OMIT a role's `model:` entirely** unless the user explicitly names one. Guessing (e.g.
   `gpt-5-codex`) is a hard 400 — *"not supported when using Codex with a ChatGPT account"*. Which
   models exist depends on how the user authenticated, so let `rlt` pick its default.
3. **Copilot: `model: auto` is safe — but then do NOT set `effort:`.** Copilot refuses the pair
   (*"Model `auto` does not support reasoning effort configuration"*) and every worker session dies
   instantly having spent 0 tokens. Use `model: auto` with **no** `effort:` (the default), or name a
   concrete model if the user really wants an effort level.
   Claude: `model: "claude-opus-4-8[1m]"` is the default.
4. **Finish by running `rlt doctor rlt/loop.yaml`** (Step 7). It re-checks every rule above against
   **every agent the workflow file names**. It is a free correctness check — if it passes, the config starts.

> ⚠️ **The failure this ordering exists to prevent:** an early version of this skill said "default
> to the agent you are running in", and Copilot — unable to introspect its own identity — wrote
> `agent: claude` with a `claude-opus` model. `rlt doctor` passed (a Claude config IS valid), and
> the loop would have silently driven **Claude instead of Copilot**. `rlt doctor` cannot catch this
> — it has no way to know which agent you *meant*. **Step 0a is the only thing that catches it.**

## Step 1 — Discover existing plans (read, don't ask yet)

Look for planning artifacts, in this priority order. Read whatever exists:

1. `.planning/` (get-shit-done: PROJECT.md, ROADMAP.md, phase SPEC/PLAN files)
2. `PRD.md`, `SPEC.md`, `ROADMAP.md`, `REQUIREMENTS.md`, `DESIGN.md`
3. `README.md`
4. Recent `git log` (last ~30 commits) for the project's trajectory
5. If a knowledge graph exists (`graphify-out/`), use it to understand structure

If **engram** is available, run `mem_search` for the project to recover prior context.

If you find NOTHING actionable (empty/new repo), go to Step 5 and ask the user to describe
the goal in a few targeted questions — but prefer inference whenever material exists.

## Step 2 — Derive the evaluators (each is one clause of "done")

From the plans, derive a small set of **concrete, checkable evaluators** (aim for 3–8). Each evaluator is a
single clause of the Definition of Done. For each, decide:

- **name**: short snake_case (e.g. `tests_pass`, `modules_migrated`, `api_documented`). **This name
  IS the filename** and how the `until` refers to it — `tests_pass` → `rlt/evaluators/tests_pass.sh`.
- **kind**: `script` (a `.sh` file) when the check is mechanical, or `llm` (a `.md` rubric file) when
  it's qualitative. **The file extension decides** — there is no `kind:` tag any more.
- **the check**: for a script, the command that decides met/not-met; for a rubric, the criteria.
- **numeric or binary**: if it should show partial progress (`18/28`, `82%`), have the script emit
  `value`/`max`/`target` in its evaluation. An evaluator that emits no `value` is treated as binary.

Mark any **soundness/invariant** evaluator (things that must STAY true — "never break the build", "no
wrong results") for the `invariant.conditions:` list you'll write in Step 4 — not with a per-evaluator flag.

**There is no `recheck:` any more.** Every evaluator in the run-set runs after every atom. To skip
verifying on a purely-exploratory atom, that ATOM sets `stage_only: true` (Step 4.5) — the lever is
per-atom, not per-evaluator.

## Step 3 — Write the evaluator files

Every evaluator is a **file whose name is the evaluator name**, emitting an evaluation JSON to stdout:
`{"met": <bool>, "value": <num>, "max": <num>, "target": <num>, "rationale": "<one line>"}`
Only `met` is required. `rlt` reads the **last** JSON object on stdout, so an evaluator can log freely.

Two kinds, chosen by extension:

- **script → `rlt/evaluators/<name>.sh`** (preferred when measurable). Its stdout is the evaluation JSON.
  It runs **from the project root**, with cwd = project root and these env vars set: `RLT_SESSION`,
  `RLT_STEP`, `RLT_EVALUATOR`, `RLT_PROJECT_DIR`. Suggest a real command for THIS project (a test runner,
  a benchmark, a coverage tool, a grep-count) and wrap it:
  ```bash
  #!/usr/bin/env bash
  # rlt/evaluators/tests_pass.sh
  out="$(pytest -q 2>&1)"
  passed=$(printf '%s' "$out" | grep -oE '[0-9]+ passed' | grep -oE '[0-9]+' || echo 0)
  failed=$(printf '%s' "$out" | grep -oE '[0-9]+ failed' | grep -oE '[0-9]+' || echo 0)
  total=$(( passed + failed ))
  met=$([ "$failed" -eq 0 ] && [ "$total" -gt 0 ] && echo true || echo false)
  printf '{"met":%s,"value":%s,"max":%s,"target":%s,"rationale":"%s/%s pass"}\n' \
    "$met" "$passed" "$total" "$total" "$passed" "$total"
  ```
  `chmod +x` it. An evaluator that exits non-zero but prints a valid evaluation is still accepted.
- **llm → `rlt/evaluators/<name>.md`** (for qualitative goals) — **the file IS the rubric.** It declares
  the files it reads in its own YAML **frontmatter**, and its body is the grading criteria. It runs
  tools-off on the RULER (the role `ruler`), so a repo file can't talk the evaluator into a pass.
  ```markdown
  ---
  inputs: ["diff", "log:logs/test.out", "src/main.rs"]
  ---
  Grade the artifact against these criteria: …

  Output ONLY the evaluation JSON on the last line:
  {"met": <bool>, "value": <0..1>, "max": 1, "target": 1, "rationale": "<one line>"}
  ```
  Valid `inputs` tokens: `"diff"`, `"diff:<rev>"`, `"status"`, `"log:<path>"` (tail), or a file path.
  The rubric evaluator's model comes from the **role `ruler`** (Step 6), not the rubric — so it is set once
  for the whole run, on the RULER. (Nothing model-specific goes in the `.md`.)

**Reuse the standard library.** A set of parameterless evaluators ships inside the binary and installs to
`~/.rlt/evaluators/`: `cargo_test`, `build_ok`, `lint_clean`, `git_clean`, `no_regression`, `stalled`,
`cmd_exit`, `grep_count`. If one fits, just name it in the `until` — no file needed. To customise it,
copy it into `rlt/evaluators/<name>.sh` (a project file shadows the library by name). Anything needing an
argument is a three-line project script.

## Step 4 — Compose the Definition of Done (`workflow.until`, `abort_if`, `notify_if`, `invariant`)

The `until` is the top-level condition of the `workflow:` term (Step 6); the others are top-level keys. All use the
same whitelisted condition grammar over evaluator **names** (NOT arbitrary code):

- **`workflow.until`** — the success condition (exit 0). This IS your Definition of Done. A **bare evaluator
  name** is its `met` bool; compose with `AND`/`OR`/`NOT` and parentheses. Aggregates: `all_goals`,
  `count_met`, `total`, `met_fraction`. Default: `all_goals`.
  - **Numeric thresholds use the dotted accessor** — `coverage.value >= 80`, NOT `coverage >= 80`.
    A bare name is a bool; comparing a bool to a number is a **hard error at startup** (rlt tells you
    to use the accessor). `.value` and `.max` are the accessors; `.target` is presentational only.
  - Examples: `"tests_pass"` · `"tests_pass AND coverage.value >= 80"` · `"met_fraction >= 0.75"` ·
    `"count_met >= 3"`.
- **`abort_if`** — the giving-up guard (exit 3). NOT part of the DoD — a ceiling, not a definition of
  done. Terms: `over_budget`, `over_cost` (Claude-only), `over_iterations`, `wall_time`/`work_time`,
  `any_regressed(invariants)`, `any_evaluator_error`. They OR together — the loop aborts the moment any
  trips.
  ```yaml
  # claude:
  abort_if: "any_regressed(invariants) OR over_cost OR over_budget OR over_iterations OR work_time >= 28800"
  # codex / copilot — SAME, minus over_cost (they cannot report dollars):
  abort_if: "any_regressed(invariants) OR over_budget OR over_iterations OR work_time >= 28800"
  ```
- **`notify_if`** — *optional, and the ONLY clause that does not end the run.* Same grammar; when it
  is true rlt runs `notify.cmd` and **the loop keeps running**. A human is a side-channel,
  never an attempt — a loop that halts to ask is exactly the babysitting rlt exists to remove. Detectors
  are ordinary evaluators, so there is nothing new to learn.
  ```yaml
  notify_if: "stalled"                              # `stalled` ships in the binary — nothing to author
  notify:
    cooldown_sessions: 3                            # min sessions between pings (default 3; 0 = every cycle)
    cmd: ["curl -s --max-time 10 -d {{reason}} ntfy.sh/my-topic"]   # hook-like: best-effort, never fatal
  ```
  Delivery is **foreground and untimed**, so every command must bound itself (`curl --max-time 10`,
  or `timeout 10 …`) — an unbounded one hangs the loop, the exact thing `notify_if` exists to avoid.
  `{{reason}}` is the rationale of an evaluator named in the expression (`met` first, then highest
  `value`); `{{project}}` / `{{session}}` / `{{step}}` also work. rlt substitutes them
  **shell-quoted**, so **never wrap a placeholder in quotes of your own** — you would get literal
  quote characters. `notify_if` with an empty `notify.cmd` is refused at startup (nothing would
  fire); `notify:` **without** `notify_if` is valid and means "stop + notify" — a ping only when
  `abort_if` halts, including an `abort_if` already true at launch. The `until` holding never pings;
  for that use `hooks.on_stop`.
  - **⚠ THE MOAT — a WORKER-AUTHORED signal goes in `notify_if`, NEVER in `abort_if`.** A detector
    that reads something the worker wrote (a `blocked` evaluator over `rlt/state/BLOCKED.md`, say) hands
    the agent a way to end its own run by declaring itself stuck — the precise failure the evaluators
    exist to prevent. In `notify_if` the worst case is an annoying ping, rate-limited by the
    cooldown, and the loop keeps going. Keep TERMINATION on the signals the worker genuinely cannot
    reach — the process-internal ones: `over_budget`, `over_cost`, `over_iterations`, `wall_time`/`work_time`,
    `any_regressed(invariants)`, and the attempt's own history — `consecutive_rollbacks`, `oscillating`,
    `consecutive_no_changes` (a worker that believes it is done while an evaluator is unmet changes
    nothing, session after session: `consecutive_no_changes >= 3` ends that run). A `stalled`/`stuck` detector over rlt's own
    `rlt/private/evaluations.jsonl` is a **higher bar, and how much higher depends on the isolation
    tier**: rlt owns that file and a worker touching it is tampering, and under `isolation:
    sandbox`/`container` the ledger sits in `rlt/private/`, carved out of the worker's writable set,
    so the kernel refuses the write. Under the default `isolation: none` it is a protocol boundary
    only — the worker can reach it and the ledger has no integrity check.
  - **Do not reuse one detector across clauses.** `notify_if: "stalled"` next to a
    `{ until: "NOT stalled", max: 3, do: worker }` entry pages the human at the attempt of the session
    that just ran, one full cycle before the recovery atom is dispatched. Either drop the `until:`
    bound, or give `notify_if` the stricter detector (`stuck.value >= 85`).
  - **Only propose a detector that resolves.** `stalled` is shipped; `stuck` and `blocked` are evaluators
    you must WRITE into `rlt/evaluators/` in Step 3 first — naming one that resolves to no file is a hard
    startup error, and `rlt doctor` will refuse the config.
- **`invariant.conditions:`** — a list of evaluator names that must STAY met (the soundness guards). The attempt rolls
  back any session that regresses one, and `any_regressed(invariants)` in `abort_if` gives up on it.

**Never leave an autonomous loop with no ceiling at all.** If you drop `over_cost` for codex/copilot,
you MUST keep `over_budget` (with a real `limits.tokens`) in its place. **Never put an evaluator
that only bounds an entry's `until:` (like `stalled`) into the top-level `until`** — the loop would "succeed" by
getting stuck.

## Step 4.5 — Design the atoms and the term

This is what's new and powerful. An **agent atom** is a role (an agent, a model and an effort, declared under
`roles:`) plus its prompts; the **term** under `workflow:` is a top-level `until` over a `seq` of entries naming those
atoms. Most projects need just one plain `worker` atom. Reach
for more when the run risks going down a rabbit hole.

- **`atoms:`** — the named atoms. Each NAME maps to a body of *overrides* over `defaults:` (keys you'll use:
  `role` (default `worker`), `worker_args`, `state`, `role_prompt`, `prompt`, `stage_only` — an
  unknown key is a hard error). `prompt:` is ADDITIVE to the composed prompt; `role_prompt:` is a
  generic ROLE framing composed *above* `prompt:` (e.g. a red-team "reconsider" atom). `stage_only:
  true` means no evaluators run after that atom, so nothing merges — its work **stages**, and the next
  verified atom attempts the whole span.
- **`workflow: { until: <condition>, do: { seq: [entries] } }`** — the entries, each one of:
  - `NAME` — run that atom once per lap (to run it N times, name it N times)
  - `{ until: <condition>, max: N, do: NAME }` — repeat it until the condition holds, at most N times;
    the condition is the Step-4 grammar (e.g. `until: "NOT stalled"`), checked AFTER each dispatch

  The bound is mandatory — rlt refuses an unbounded or zero repetition at startup. There is **no `when:`** in
  the loop shape: a lap dispatches every entry, in order. Conditional flow is a workflow in Rust (the driver API),
  or the process shape — not this file.

  The `seq` repeats from the top, forever, until the top-level `until` holds (exit 0) or `abort_if` (exit 3).

**The headline pattern — vendor-diverse reconsider.** When a run stalls, an atom-back on a *different
vendor* breaks the local optimum better than the same vendor's stronger model — a Claude rabbit hole
is not necessarily a Codex one. And grunt work on a cheap worker + the step-back on a strong one is
the cost argument. Offer this when the project is open-ended/research-shaped:

```yaml
roles:
  worker: { agent: "claude" }
  reconsider: { agent: "codex" }     # a DIFFERENT vendor — perspective diversity
atoms:
  worker: {}                       # pure defaults, on the role `worker` — the grunt worker
  reconsider:
    role: reconsider
    prompt: >
      Assume the current approach is wrong. Name 2-3 fundamentally different approaches, pick one,
      and write the rejected ones and WHY into your scratch note — rlt will persist them.
    stage_only: true              # stages; the next worker session attempts it
workflow:
  until: all_goals
  do:
    seq:
      - { until: "NOT stalled", max: 4, do: worker }   # up to 4 tries, stop early if it's moving
      - reconsider                                     # reached only when 4 tries stayed stalled
```

`stalled` is the library evaluator (it reads the evaluation history). Naming it in an `until:` puts the
`stalled` evaluator in the run-set automatically — you don't list it anywhere else. **Only propose a
second agent the user actually has installed** (Step 0b) — `rlt doctor` checks every agent named.

## Step 4.7 — Detect the user's tools and offer to wire them in (NO hardcoded tool list)

rlt the binary is tool-agnostic — it only runs generic lifecycle hooks. But the worker runs in THIS
user's environment and inherits whatever tools the session has. A worker that USES those tools (a code
graph instead of grepping, a memory tool to recall state across sessions) is cheaper and smarter. So:
**enumerate the tools that are actually active in this session, then ASK the user which to wire into
the loop.** Do NOT assume any specific tool exists — discover them.

**Enumerate for the agent the loop will DRIVE (Step 0) — not for whichever agent runs this skill.
Report only what's actually present:**

1. **MCP servers** — the worker inherits the live ones; their tools appear as `mcp__<server>__<tool>`.
   - claude: `claude mcp list` (each `✓ Connected` line)
   - codex: `codex mcp list`
   - copilot: `copilot mcp list`
2. **Skills** — each is a capability the worker inherits. Look where THAT agent looks:
   - claude: `~/.claude/skills/` + plugin skill dirs
   - codex: `.agents/skills/`, `~/.agents/skills/`, `~/.codex/skills/`
   - copilot: `copilot skill list` (lists every source at once — and costs no quota)
3. **Hooks** — a global settings hook (e.g. a command-rewrite proxy) is inherited by the headless
   worker automatically. It needs NO rlt wiring — just note it.
   - claude: a `"hooks"` block in `~/.claude/settings.json`

**Then, for each tool that plausibly helps a long autonomous loop, ASK the user (ONE question)
whether to wire it in — and infer HOW from the tool's own purpose:**
- A **code-graph / indexer** tool → offer: `hooks.on_start` to build it, `hooks.on_session_end`
  (or `background`) to keep it fresh, and a `prompt_includes` line telling the worker to query
  it instead of grepping. (Refresh matters: the graph must track code changes between sessions.)
- A **memory tool** (persistent across sessions) → offer a `prompt_includes` line telling the
  worker to recall state at session start and save a handoff note at session end.
- A **token/cost proxy hook** already in global settings → just inform the user it's inherited
  automatically; nothing to configure.
- **Anything else** (a linter, a test-cache warmer, a custom CLI) → ask if they want a hook, and let
  them name the command. The mechanism is identical regardless of the tool.

**Rules:** never invent a tool that isn't present; only offer what you actually detected. Only write
hooks the user confirms. If the user declines all, write no hooks — that's fine. The result goes into
`rlt/loop.yaml` (`hooks:` + `prompt_includes:`) and, for prompt guidance, a small `RLT_TOOLING.md` you
reference from `prompt_includes`.

## Step 5 — Ask ONLY what's missing

Ask (with a structured picker if your agent has one, else plain questions) ONLY for genuine gaps
you couldn't infer, e.g.:
- which agent the loop should drive, if Step 0 didn't settle it
- the test/benchmark command if you couldn't find it
- the numeric threshold for an `evaluator.value >= N` clause
- the token budget and max wall-time, if the user wants guards
- the inner-worker model — but see Step 0 rules 2–3: **never guess one for codex**

Show the user the proposed `rlt/loop.yaml` (and the evaluator files) and let them approve or edit before writing.

## Step 6 — Write the files (all under `rlt/`)

Everything rlt reads as the loop's files lives under `rlt/` (committed). Runtime state is auto-created in two
gitignored dirs beside it: `rlt/state/` (the WORKER writes it) and `rlt/private/` (rlt owns it — the
evaluation ledger, the bus, the scoreboard). You author nothing in either. Write:

### `rlt/loop.yaml`

```yaml
roles:
  worker:                                # the role every atom runs on unless it names `role:`
    agent: "<claude|codex|copilot>"      # from Step 0 — REQUIRED
    # model: "<model>"                   # claude: "claude-opus-4-8[1m]" · copilot: auto · codex: OMIT
    # effort: <low|medium|high|xhigh|max>  # NOT with copilot's model: auto
  ruler:                                 # THE RULER — runs rubric evaluators + the summarizer; immutable
    agent: "<claude|codex|copilot>"      # usually the same as the worker's
    # model: "<cheap model>"             # claude: a haiku · copilot: auto · codex: OMIT

defaults:
  state: "state/STATE.md"                # forward-advice file (under rlt/, gitignored)

evaluator:
  timeout: 300                           # seconds, EVERY evaluator (script + LLM)

atoms:
  worker: {}                             # add more only if Step 4.5 designed them
  # an atom may also carry `prompt:` (its specific ask) and `role_prompt:` (generic role framing,
  # e.g. a "reconsider" red-team atom: { stage_only: true, role_prompt: "...", prompt: "..." })

invariant:
  conditions: [<evaluator names that must STAY met>]
limits:                                  # run ceilings — omit a key or use null for "unlimited"
  tokens: <int or null>                  # output-token ceiling → over_budget. Works on ALL agents.
    # cost: <dollars or null>            # → over_cost. CLAUDE-ONLY, all-Claude workflows only.
  sessions: <int or null>                # worker-session cap → over_iterations (or `rlt run --max-sessions <n>`)
abort_if: "<ceiling expression>"         # see Step 4
  # notify_if: "stalled"                 # optional PING that does NOT stop the loop — see Step 4.
  #                                      # `stalled` is shipped; a `stuck`/`blocked` detector must be
  #                                      # AUTHORED in rlt/evaluators/ first, or startup hard-errors.
  # notify: { cooldown_sessions: 3, cmd: ["curl -s --max-time 10 -d {{reason}} ntfy.sh/my-topic"] }

# Optional top-level survivors — omit if unused:
# heartbeat_secs: 30
# watchdog: { idle_secs: 900, cpu_grace: 180 }
# ratelimit_backoff_secs: 1800           # claude + codex; copilot cannot flag a rate-limit
workflow:
  until: "<expression over evaluator names>"
  do: worker
summary: { enabled: true, min_interval_secs: 300 }     # runs on the role `ruler` (no model: here)
# hooks + prompt_includes: ONLY if Step 4.7 wired tools the user confirmed
```

Agent-specific reminders (Step 0): **codex** — no `model:` in any codex role (`worker` OR `ruler`), no `cost:`.
**copilot** — `model: auto`, no `effort:`, no `cost:`, no `ratelimit_backoff_secs`, optional
`worker_args: ["--max-ai-credits", "50"]`.

### `rlt/evaluators/<name>.sh` and `rlt/evaluators/<name>.md`

Write one file per evaluator you derived in Step 2 (skip any you're reusing from the library). `chmod +x`
the `.sh` scripts. Reference each by its bare name in the `until` / `abort_if` / `invariant.conditions`.

### `rlt/RLT.md` — the stable scope (committed) and `rlt/state/STATE.md` — the forward advice

rlt regenerates a per-session `rlt/private/INSTRUCTIONS.md` brief (the worker's whole `-p` is a tiny
pointer at it) by composing RLT.md + STATE + memory. Split the standing content by change-frequency:

**`rlt/RLT.md`** (committed, rare edits, human-owned) — the STABLE scope: what the project is, the
goal, the architecture (key modules/entry points + the exact build/test commands), and the rules:
- Do ONE self-contained chunk of real, correct work toward the evaluators each session (no stubs).
- Be autonomous — there is NO human in the loop; never pause to ask.
- Inline any workflow content the worker needs — do not assume it can invoke a skill by name in a
  headless session.

**`rlt/state/STATE.md`** (gitignored, the worker REWRITES it each session) — the forward "what to do
next": where things stand + the exact next task. Seed it with a first-session note; the worker keeps
it current for its successor.

(Institutional memory, `rlt/private/LOG.md`, is written by rlt, not the worker — never tell the worker
to maintain it. The worker just edits files and NEVER runs git — rlt commits the work automatically,
runs the session on a throwaway branch, and keeps it only if the evaluators pass; rlt owns all git.)

## Step 7 — Validate: `rlt doctor`, then `rlt plan`

**`rlt doctor` first — it is the check that catches a loop-shaped workflow file the chosen agent(s) cannot honour**
(a cost guard on a codex atom, a model name codex will reject, a stray `effort:`). It verifies every
agent the file names is installed AND that every key you wrote is one that agent can deliver:
```bash
rlt doctor rlt/loop.yaml
```
Fix anything it marks ✗ — a ✗ here means `rlt run` would refuse to start.

Then the dry-run, to confirm the evaluators resolve and work, and show the starting scoreboard:
```bash
rlt plan rlt/loop.yaml
```
If an evaluator errors or fails to resolve, fix its file/name before finishing. (`rlt plan` lists every
available evaluator name on a resolution failure.)

## Step 8 — Tell the user how to launch

```
Setup complete — driving <agent>. Starting scoreboard above.

To run the loop:
  rlt run rlt/loop.yaml            # foreground, watch it live
  rlt run rlt/loop.yaml --detach   # background (pidfile + rlt/private/run.log), survives the terminal

To watch the dashboard (second terminal):
  rlt dashboard

To stop / steer:
  rlt stop               # graceful stop at the next session boundary
  rlt send inject "…"    # high-priority instruction for the next session

The loop stops when:  <until>
```

(If `rlt` is not on PATH, tell them to install it — the install script or GitHub Releases, see
the repo README — since these skills ship without the CLI binary.)

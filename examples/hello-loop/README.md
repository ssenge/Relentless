# hello — the smallest possible workflow

The whole idea in four files: a worker does a task, an **evaluator** (any script that prints one line
of JSON `{"met": …}`) checks it, and the loop repeats until the evaluator says met. **The evaluator IS your
Definition of Done, made executable.**

`add.py` starts WRONG on purpose (prints 3) so you can watch the correction loop happen.

## Layout

Everything rlt reads as config lives under `rlt/` (committed). Runtime state lands in two gitignored
dirs beside it, split by **who may write them**. One workflow file, `rlt/loop.yaml` — an evaluator is
resolved by NAME from `rlt/evaluators/`, the folder beside it.

```
hello-loop/
  add.py                    # the (broken) target the worker fixes  — at the project root
  rlt/
    loop.yaml               # roles / defaults / evaluator / atoms / workflow — the whole loop
    RLT.md                # the stable goal + rules the worker reads for orientation
    evaluators/
      prints_two.sh         # the evaluator — resolved by the NAME `prints_two` in the term's `until`
    state/                  # runtime, gitignored — THE WORKER writes this half:
                            #   STATE.md (forward advice), wiki/, sessions/,
                            #   NOTIFY.log (written by this config's notify.cmd)
    private/                # runtime, gitignored — RLT owns this half; a CONFINED
                            #   worker cannot write it (isolation: sandbox/container):
                            #   INSTRUCTIONS.md (the worker's -p target), LOG.md
                            #   (durable memory), evaluations.jsonl, state.json, bus/
```

Each session the worker's `-p` is a tiny fixed pointer — "read `rlt/private/INSTRUCTIONS.md` and
follow it." rlt regenerates that `INSTRUCTIONS.md` fresh every session, composing it from `RLT.md`,
the worker's own `state/STATE.md`, and the `private/LOG.md` memory tail. The brief is private
because it is the worker's *orders* — it reads the file, it never rewrites it. Reads across the
split always work; only writes are denied. See
[State and memory](../../docs/WORKFLOW_FILES.md#state-and-memory).

## Run it
```bash
rlt plan rlt/loop.yaml   # dry run: evaluate the evaluator once, print the scoreboard. No agent launched.
rlt run rlt/loop.yaml    # run the worker atom until the term's `until` (`prints_two`) holds
```

`rlt plan rlt/loop.yaml` prints:

```
rlt: evaluating 2 evaluator(s) once (dry run)…
Goals: 0/1   until: prints_two
  · prints_two         script     no   — add.py did not print 2
  · stalled            script     no   — no evaluations.jsonl yet — nothing to stall on

→ 0/1 met; loop would continue. Run `rlt run rlt/loop.yaml` to start.
```

Two evaluators run, but the scoreboard says **0/1** — `stalled` is only there to drive the `notify_if`
below. A detector is machinery, not a goal, so it never counts toward your Definition of Done and
can never block it.

The evaluator rejects `3` → the worker edits `add.py` to `print(1 + 1)` → the evaluator sees `2` →
`met:true` → the `until` holds → the run stops. That's the entire model.

## How `until` works

The term's `until` is your Definition of Done, written as a boolean over evaluator names. Here it is a single
evaluator, `prints_two`. A real project composes several — `until: "outputs_two AND tests_pass"` — so
the run only stops when every clause holds. The evaluator NAME in the `until` resolves to
`rlt/evaluators/<name>.sh` (a script evaluator) or `rlt/evaluators/<name>.md` (an LLM rubric evaluator); the file
extension decides.

## Getting told when it's stuck — without stopping it

The `until` ends the run in success, `abort_if` ends it in failure. **`notify_if` ends nothing** — when
it's true, rlt runs `notify.cmd` and the loop *keeps running*. That's the point: an autonomous loop
that halts to ask a human is just the babysitting you were trying to escape, so the human is a
side-channel, never an attempt. This config wires it up:

```yaml
notify_if: "stalled"               # `stalled` ships in the binary — nothing to author
notify:
  cooldown_sessions: 3             # at most one ping per 3 sessions
  cmd: ["echo session {{session}}: {{reason}} >> rlt/state/NOTIFY.log"]
```

Detectors are just evaluators, so there's no new machinery to learn: `stalled` is a library evaluator that
reads `rlt/private/evaluations.jsonl` and reports `met` when no evaluator has moved across the last 3 merged
sessions. Swap in a `curl` to a push service and you get the ping on your phone instead of in a file —
bound it (`curl --max-time 10`), because delivery is foreground and rlt imposes no timeout.

`stalled` is the right detector here because this workflow has no `until: "NOT stalled"` recovery repeat.
Put the same detector in both and the ping lands a cycle *before* the recovery runs; see
[Escalation is composition](../../docs/WORKFLOW_FILES.md#escalation-is-composition-not-a-config-object).

`{{reason}}` becomes the firing evaluator's rationale — *"STALLED — no evaluator moved across the last 3
steps"* — and rlt substitutes it **shell-quoted**, so a reason full of spaces, quotes or `;`
can never break out of the command. Don't add quotes of your own around a placeholder; you'd get
literal quote characters. `{{project}}`, `{{session}}` and `{{step}}` (the atom that just ran) work the same way.

This toy usually finishes in one session, so you won't see a ping — it's here to show the shape. Try
it by watching `rlt/state/NOTIFY.log` on a run that actually grinds. Note the *`state/`* half of the
split: `notify.cmd` runs confined with the atom under `isolation: sandbox`, and `rlt/private/` is
carved out of that writable set, so anything your own hooks write belongs on the `state/` side. Full reference (the three human
policies, authoring a `stuck` detector, the sandbox caveat) → [`docs/WORKFLOW_FILES.md`](../../docs/WORKFLOW_FILES.md).

## Run it on another agent

The evaluator is a shell script, so nothing here is Claude-specific — only the `roles:` in
`rlt/loop.yaml` are. Edit the `worker` (and `ruler`) role and re-run, or let `rlt init --agent <a>`
write a correct workflow file for you:

```yaml
# Claude Code (as shipped)
roles:
  worker: { agent: "claude", model: "claude-haiku-4-5-20251001" }
```
```yaml
# OpenAI Codex — omit `model:` entirely; Codex picks one that fits your account
roles:
  worker: { agent: "codex" }
```
```yaml
# GitHub Copilot CLI
roles:
  worker: { agent: "copilot", model: "auto" }
```

Then `rlt doctor rlt/loop.yaml` (checks the agent is installed and can do what this workflow file asks) and
`rlt run rlt/loop.yaml`.
The workflow, the evaluator and the attempt behave identically on all three.

## Files
- `add.py` — the (broken) target the worker fixes
- `rlt/loop.yaml` — the workflow file: one `worker` atom, `until: prints_two`, and a `notify_if` that pings without stopping
- `rlt/RLT.md` — the stable goal + rules the worker reads for orientation (rlt folds it into `private/INSTRUCTIONS.md` every session)
- `rlt/evaluators/prints_two.sh` — the evaluator; prints `{"met":…}` — a plain script, so it works on any agent

---

## Walked example: drive a project to "all tests pass"

The whole thing end to end on a tiny project — a Python lib with three unimplemented functions
and a failing test suite. `rlt` keeps `RUN`ning fresh agents until `EVALUATE` goes green, then stops.

**1. The project** (`calc.py` has stubs that raise `NotImplementedError`; `test_calc.py` tests them):

```python
# calc.py
def add(a, b):       raise NotImplementedError
def factorial(n):    raise NotImplementedError
def is_prime(n):     raise NotImplementedError
```

**2. An evaluator** (`EVALUATE`) — `rlt/evaluators/tests_pass.sh` runs the suite and prints an evaluation:

```bash
#!/usr/bin/env bash
out="$(python3 -m pytest -q 2>&1)"
passed=$(printf '%s' "$out" | grep -oE '[0-9]+ passed' | grep -oE '[0-9]+' || echo 0)
failed=$(printf '%s' "$out" | grep -oE '[0-9]+ failed' | grep -oE '[0-9]+' || echo 0)
total=$(( ${passed:-0} + ${failed:-0} ))
met=$([ "${failed:-0}" -eq 0 ] && [ "$total" -gt 0 ] && echo true || echo false)
printf '{"met":%s,"value":%s,"max":%s,"target":%s,"rationale":"%s/%s tests pass"}\n' \
  "$met" "${passed:-0}" "$total" "$total" "${passed:-0}" "$total"
```

The evaluator emits `value`/`max` so the dashboard shows partial progress (`18/28`), but `met` is what
decides. There is no `type:` field any more — an evaluator that emits a `value` is displayed as a count;
one that emits only `{"met":…}` is binary.

**3. `rlt/loop.yaml`** — the workflow file, with a Definition of Done and a wall-clock ceiling:

```yaml
roles:
  worker: { agent: "claude", model: "claude-opus-4-8[1m]" }     # ⚠️ CLAUDE-SHAPED — see "Run it on another agent" above
  ruler: { agent: "claude", model: "claude-haiku-4-5-20251001" }   # the cheap RULER model for any rubric evaluators
defaults:
  state: "state/STATE.md"
evaluator:
  timeout: 300
atoms:
  worker: {}
limits: { tokens: 2000000 }          # output-token ceiling → over_budget. Works on ANY agent.
abort_if: "over_budget OR work_time >= 1800"     # give up after 30 min (SECONDS) or the token ceiling
workflow:                          # the Definition of Done: the suite is green
  until: "tests_pass"
  seq: [worker]
```

The three ceilings — tokens, cost, sessions — are unified under **`limits:`** now. A stray
top-level `budget:` (or the retired `budget:`/`cost:`/`max_sessions:` keys) is a hard error at startup
(so a spend ceiling can never silently become decorative). `limits.cost` is Claude-only; on
Codex/Copilot omit it and rely on `limits.tokens`.

**4. `rlt/RLT.md`** — the stable goal + rules rlt folds into every fresh session's `INSTRUCTIONS.md`:

```
# Goal
Make all tests in test_calc.py pass.
calc.py has add(a,b), factorial(n), is_prime(n) stubbed with NotImplementedError.

# Rules
- You are autonomous — do one real chunk of work per session and exit; rlt owns git.
- Implement real, correct functions — no stubs, no placeholders.
```

`RLT.md` is stable and human-owned. The worker's *forward* advice ("what to do next") lives in
`rlt/state/STATE.md`, which the worker rewrites each session (gitignored, so it survives a rollback).
Institutional memory (`rlt/private/LOG.md`, "what we tried and rejected") is written by rlt, never
the worker — which is exactly why it lives on the `private/` side of the split.

**5. Run it:**

```bash
rlt plan rlt/loop.yaml   # dry run: one EVALUATE pass — shows "tests_pass  0/3 — loop would continue"
rlt run rlt/loop.yaml    # the outer loop: RUN real agents until EVALUATE passes, then ATTEMPT stops
rlt dashboard   # (optional, second terminal) live colored TUI
```

What happens: a fresh agent reads its `rlt/private/INSTRUCTIONS.md`, runs pytest, implements the functions,
re-runs pytest → green, exits. `EVALUATE` flips the evaluator `0/3 → 3/3`; `ATTEMPT` sees the `until` hold →
the run ends after one session. A one-line summary records what it did.

### Or let `/rlt:new` write it for you

In a project you've already planned (a PRD, ROADMAP, get-shit-done `.planning/`, or a README),
let the skill do it. First install it (once per project, or `--user` for good):

```bash
rlt skills install        # installs for the agent you run it in — or --agent claude|codex|copilot
```

Then, inside your agent:

```
/rlt-new                                  # Claude Code  (/rlt:new if you installed the plugin)
/rlt-new                                  # GitHub Copilot
$rlt-new                                  # OpenAI Codex — it uses $, not /
```

Or just **ask** on any of them: "set up Relentless for this project".

It **translates** whatever plan exists into the term's `until` plus an evaluator per clause (it doesn't replicate
your spec tooling), asks only about genuine gaps, and writes an `rlt/loop.yaml` shaped for **your** agent —
no cost guard on Codex or Copilot, which cannot report one. Then exit the agent and `rlt run rlt/loop.yaml`.

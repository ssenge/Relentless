# p-vs-np — full-feature showcase

⚠️ **This workflow will NOT solve P ≠ NP. That's the point.** It showcases the whole rlt feature
set on a famous problem: measurable partial progress, a check that can't be faked, a soundness
guard that aborts on cheating, a rubric-verified paper, a **vendor-diverse `reconsider` atom**, hooks,
and a token budget.

The proof is written in **[Lean 4](https://lean-lang.org/)** — the formal proof assistant
mathematicians actually use. Lean's kernel rejects any proof with a gap, so `proof_verified`
literally cannot be faked, and `sorry` (Lean's "gap here" placeholder) trips a soundness
invariant that aborts the loop. The worker won't finish P≠NP — it produces *verified supporting
lemmas* (real progress) and a paper.

## Layout

**An evaluator IS a goal, resolved by NAME** from `rlt/evaluators/<name>.{sh,md}`.
The name an evaluator is referenced by in the term's `until` / `invariant.conditions` **is its filename**.

```
p-vs-np/
  proof/Basic.lean              # the Lean work the worker grows — at the project root (evaluators read it)
  rlt/
    loop.yaml                   # roles / defaults / evaluator / atoms / workflow   — COMMITTED
    RLT.md                    # stable scope / goal / rules the worker reads   — COMMITTED
    evaluators/                     # the moat — an evaluator IS a goal, resolved by name — COMMITTED
      proof_verified.sh         #   → the `proof_verified` name (was verify_proof.sh)
      lemmas_verified.sh        #   → the `lemmas_verified` name (was count_lemmas.sh)
      no_sorry.sh               #   → the `no_sorry` invariant
      paper_written.md          #   an .md evaluator = an LLM rubric; inputs in its own frontmatter
    state/                      # runtime the WORKER writes — GITIGNORED (survives a session rollback)
      STATE.md                  #   worker-curated forward "what to do next" advice
      sessions/                 #   transient per-session worker scratch notes
      wiki/                     #   worker-owned durable knowledge: multi-session plans + dead-ends
    private/                    # runtime RLT owns — GITIGNORED, and a CONFINED worker cannot write it
      INSTRUCTIONS.md           #   rlt regenerates this each session = the worker's entire -p input
      LOG.md                    #   durable institutional memory (rlt-owned; worker never writes it)
      evaluations.jsonl            #   the ATTEMPT record — what `stalled` reads to decide the run is stuck
      state.json  bus/  run.{pid,log}
```

Both runtime dirs are gitignored and regenerated as the loop runs — you ship only `RLT.md` and the
evaluators. They are split by **who may write them**: if the worker writing a file could change when the
loop ends, what it may spend, or what rlt believes happened, it is `private/`. On a run this long
that matters — `stalled` bounds the worker repeat ahead of the `reconsider` atom off `evaluations.jsonl`, and under `isolation:
sandbox` the ledger is carved out of the worker's writable set so it cannot forge its way past the
detector. Under the default `isolation: none` nothing enforces that; see
[State and memory](../../docs/WORKFLOW_FILES.md#state-and-memory).

Each session the worker's `-p` is a tiny fixed pointer — *"read `rlt/private/INSTRUCTIONS.md` and
follow it"* — and rlt COMPOSES that file fresh from the stable `RLT.md`, the forward `STATE.md` the
last worker left, and a recent-tail excerpt of memory (`LOG.md`). Reads cross the split freely; only
writes are denied. On a long run like this one, `rlt/state/wiki/` gives the worker a durable place to
compile what it learns (rejected proof routes, key lemma shapes) that outlives every session rollback
— and it stays worker-writable, because that knowledge base is the worker's to author.

The `.md` evaluator is the rubric evaluator: **the file IS the rubric**, and it declares what it reads in a
YAML frontmatter (`inputs: ["PAPER.md"]`) — one self-contained file, no registry, no `kind:` tag.
The `.sh`/`.md` extension is what decides script-vs-LLM.

## Features demonstrated
- **numeric evaluator** `lemmas_verified` — emits `value`/`max`, so the dashboard shows `N/20` climbing
  (and the `until` could read the number directly with the accessor `lemmas_verified.value >= 20`)
- **binary evaluator** `proof_verified` — the (unreachable) prize
- **rubric evaluator** `paper_written` — an `.md` rubric graded on the cheap RULER model
- **invariant** `no_sorry` + **`abort_if: any_regressed(invariants)`** — aborts the run if it cheats
- **per-atom agents** — an Opus grunt loop bounded by `until: "NOT stalled", max: 4`, falling through
  to `reconsider` on a **different vendor (Codex)**: a Claude rabbit hole is not necessarily a Codex one
- **`stage_only`** on the reconsider atom — nothing merges; its work stages and the next worker attempts it
- **hooks** (`on_start: lake build`) — wires the Lean toolchain (rlt stays tool-agnostic)
- **budget** ceiling — a hopeless run can't run forever

## Run it (needs the Lean toolchain, and Codex for the reconsider atom)
```bash
# 1. install Lean 4 + lake (elan): https://lean-lang.org/  then `lake init` / add Mathlib
# 2. authenticate Codex too (the reconsider atom drives it), or change that atom's role to `claude`
rlt doctor rlt/loop.yaml   # checks BOTH agents the workflow names, and that budget (not cost) is the guard
rlt plan rlt/loop.yaml     # dry run: evaluate every evaluator once, print the scoreboard
rlt run rlt/loop.yaml      # watch lemmas_verified climb; it will not reach proof_verified
```

`rlt plan rlt/loop.yaml` prints a scoreboard even before Lean is installed (the Lean evaluators just report "does not
build yet"):

```
Goals: 1/3   until: proof_verified AND paper_written
  · proof_verified     script     0/1   — Lean does not accept the proof yet …
  · paper_written      llm        0/1   — PAPER.md does not exist …
  ✔ no_sorry           script     1/1   — no gap, no smuggled axiom …
  · stalled            script     no   — no evaluations.jsonl yet — nothing to stall on
```

Note the scoreboard is **1/3** (the Definition-of-Done set: `proof_verified`, `paper_written`,
`no_sorry`) while **4 evaluators** ran — `stalled` is evaluated because it bounds the worker repeat
(`until: "NOT stalled"`), but it is not part of the DoD, so it never counts toward "done".

## The two moats on show

**1. The evaluator is unfakeable.** `proof_verified.sh` requires `lake build` to succeed AND the
soundness check to pass. `no_sorry.sh` forbids gap placeholders (`sorry`/`admit`), hand-declared
`axiom`s, and unsound escape hatches (`native_decide`/`ofReduceBool`) — the loopholes a
"just make the evaluator green" worker will reach for. Because rlt runs the evaluator and the worker never
does, none of it can be gamed from inside a session.

```bash
#!/usr/bin/env bash
# rlt/evaluators/proof_verified.sh (abridged) — lake builds AND the soundness check passes.
here="$(cd "$(dirname "$0")" && pwd)"
out="$(lake build 2>&1)"; rc=$?
sound_met="$("$here/no_sorry.sh" | grep -o '"met":[a-z]*' | head -1 | cut -d: -f2)"
if [ $rc -eq 0 ] && [ "$sound_met" = "true" ]; then
  echo '{"met":true,"rationale":"Lean built the full proof and the soundness check passed"}'
else
  echo "{\"met\":false,\"rationale\":\"Lean does not accept the proof yet (rc=$rc)\"}"
fi
```

**2. When it stalls, a different vendor reconsiders.** Most sessions are grunt work (the repeated `worker` on
Opus). The repeat ends the moment `stalled` clears, so the next entry is reached only when the run
made no evaluation progress across the last few merged sessions for four sessions running — then the
workflow falls through to **Codex**, told to assume the current route is a dead end and name a different
one. Its `stage_only: true` means nothing merges from that atom: the work stages,
and the next worker session attempts the whole span. The rejected routes reach institutional memory
(`rlt/private/LOG.md`, rlt-owned) through the worker's scratch note in `rlt/state/sessions/`, so no
future session repeats them. That indirection is the point of the split: the note is the worker's to
write, the trail rlt reasons from is not.

```yaml
roles:
  diverse: { agent: "codex" }      # a DIFFERENT VENDOR — perspective diversity breaks a local optimum
atoms:
  worker: {}
  reconsider:
    role: diverse
    prompt: "Assume the current strategy is a dead end. Name 2-3 different routes…"
    stage_only: true            # stages; the next worker session attempts it
workflow:
  until: all_goals
  do: { seq: [{ until: "NOT stalled", max: 4, do: worker }, reconsider] }
```

## Porting to another agent

The workflow file names two agents already (the `claude` role `worker`, the `codex` role `diverse` the reconsider
atom runs on). To change either, edit its role under `roles:`. Two rules the capability check enforces at startup:

- **`limits.cost` is Claude-only.** Because this workflow names a `codex` atom, a dollar guard could
  never cover the whole run — so this loop uses **`limits.tokens`**, which works on every agent. Add
  `limits.cost` back only in an all-Claude workflow. `rlt doctor rlt/loop.yaml` refuses the contradiction outright.
- **Codex: omit `model:`** (naming one is a hard 400). **Copilot: `model: auto`** with no `effort:`.

`rlt doctor rlt/loop.yaml` checks **every** agent the workflow names, not just one.

## Files
- `rlt/loop.yaml` — roles/defaults/evaluator/atoms/workflow: two agents, a stall-triggered reconsider, budget
- `rlt/RLT.md` — the stable scope / goal / rules the worker reads for orientation (committed)
- `rlt/evaluators/proof_verified.sh` — Lean compiles + no smuggled assumptions → the real check
- `rlt/evaluators/lemmas_verified.sh` — counts Lean-verified, sorry-free lemmas (partial progress)
- `rlt/evaluators/no_sorry.sh` — the soundness invariant (aborts on sorry/admit/axiom)
- `rlt/evaluators/paper_written.md` — the LLM rubric (honesty is the pass criterion)
- `proof/Basic.lean` — starter Lean file (the worker grows it)

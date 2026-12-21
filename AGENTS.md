# AGENTS.md — Relentless (`rlt`)

Condensed, imperative reference for AI agents. Humans: read `README.md` (short) then `docs/GUIDE.md` (full). Workflow files: `docs/WORKFLOW_FILES.md`.
Rust driver API: `docs/RUST_API.md`.
Design specs: `internal/` (gitignored). This file covers what an agent needs to **use** rlt (drive the
CLI, write evaluators, configure a run) and to **work on** this repo.

## What rlt is
A workflow engine for coding agents (Claude Code / OpenAI Codex / GitHub Copilot). Every workflow is a **term** of
an algebra: **atoms** combined by **combinators**. The engine is deterministic Rust; an agent atom is the one stochastic
part. Each agent atom runs in a **fresh session** on its own git branch, and the agent NEVER decides it is done:
**evaluators** do, run by rlt, which the agent cannot run or edit. **An evaluator IS a goal.**

**The vocabulary** (use these words; the old ones are gone, `tests/names.rs` enforces it):
- **atoms**: `task` (an agent's work: its own fix **rounds**, bounded by `max`), `script`, `gate` (a **human decision**;
  a no ends the run blocked), `condition` (made true by a human outside the run), `exam`, `skip`, `block` (the run ends
  blocked, with a reason). "task" means only this atom.
- **combinators**: `seq` (with `id` + `name`: a phase), `choice` ("or else": ORDERED tries, each an attempt, until one
  holds), `when` (+ `otherwise`), `par` (lanes), `each` (once per item), `attempt` (+ `keep_if`), `import`
  (`<module>.<export>`, dot separator, one word in Rust and YAML). `until` (+ `max`) goes on ANY node: again until the
  condition holds (inside an atom's mapping, `task: { prompt, until, max }`; beside a combinator's head).
- **contract** of an atom: `precondition`, `postcondition`, `invariant` (`conditions`, `ratchet`, `no_regression`,
  `protected`), and its **frame**: `reads`, `writes`.
- **evaluator → evaluation → condition**: an evaluator, run, gives an evaluation (`met`, `value`, `rationale`,
  evidence); a condition is an expression over evaluations (`until`, `when`, `keep_if`, `abort_if`, postconditions).
- **attempt** = keep or roll back a span of work. **repair** = what happens when an atom's rounds are spent (repair in
  place, re-enter an earlier atom with a note, or ask a human). **refresh**: after a re-entry an atom whose reads are
  unchanged is **refreshed** (its postcondition asked, not rerun) or else **stale** (rerun).
- **module** (a folder with `module.yaml`), **export**, **slot** (an export's parameter, filled by the caller).

**Rust is the general case, YAML a special case of it.** ONE type, `Workflow` (`src/algebra/`), is an atom or a term:
constructors `task(prompt)` (a `.md` path is a prompt file, else text), `script(cmd)`, `gate(question)`,
`condition(check)`, `exam(..)`, `skip(id)`, `block(reason)`, `import(name)`, `seq`, `choice`, `par` (lists), `when`, `each`,
`attempt`; `>>` (seq), `|` (choice, "or else"), `&` (par); builder methods named as the YAML keys (`.writes`, `.until`,
`.max` on any workflow, `.role`, …; `KEYS`/`HEADS`/`ARGS` in `src/algebra/keys.rs`, held to the schema by
`tests/symmetry.rs`). Conditions are TYPED in Rust: `evaluator(name_or_path)` (a value with `/` or an extension is a path
in the workflow's folder) `&`/`|`/`!` and `.at_least(n)`/`.at_most(n)` build a `Condition` (`src/algebra/conditions.rs`),
the same type a file's `until: "tests AND readability >= 80"` reads into; nothing is evaluated until it runs. `w.run()`
runs any workflow on the thread's run (`driver::current`: the one `Relentless::enter` made current, else the cwd); it
returns `Outcome` (`Result<(), Fatal>`, `Fatal::Unmet` when not met, `Fatal::Blocked` when a `block` or a gate's no
ended it, exit 3). `#[relentless::main]` (the `macros/` crate) on `fn main() -> Workflow` (rlt runs it) or `fn main() ->
Outcome` (direct style) ends the run with the exit code. Direct style: `evaluator(name).met()?`/`.value()?`,
`gate(q).choose(&opts)?`/`.input()?`; a direct-style `fn() -> Outcome` joins a term as `f.into()` (an opaque Rust atom).
A workflow `x.rs` / `x.yaml` finds its prompts and evaluators in the folder of its name, `x/`, beside it
(`paths::workflow_folder`), then the project's `rlt/evaluators/`. Every atom is an attempt of its own (`term_atom`),
unless a `choice`/`attempt` spans it. A YAML **workflow file** is run-level settings +
`workflow:`, the same term (`src/workflow/term/`). `rlt run <file>` LOWERS a top-level `until` on a `seq` of atom names (the **loop
shape**, `{ seq: [worker], until: "tests" }`) onto **the loop engine** (`crate::loop_engine`), a `seq` of phases (the **process shape**) onto **the runner**
(`crate::workflow::runner`), and runs every other term on **the Rust interpreter** (`driver::file`); a key its engine
can't run is a `rlt check` error "not interpretable yet" at its path. A workflow file has any name and place
(`rlt/loop.yaml`, `release_v3.yaml`).

The loop engine runs an agent atom in four stages: **INJECT** (compose the worker's brief) → **RUN** (one fresh worker
on its own git branch) → **EVALUATE** (rlt runs the evaluators itself) → **ATTEMPT** (merge the branch if the evaluators
are met, else roll back). It repeats until the workflow's `until` holds (exit 0) or `abort_if` fires (exit 3).

**The three ideas everything here follows from**, IN THIS ORDER — Loop Engineering · Graph
Engineering · Agentic Workflows as Code. Each generalises the last. If a
change violates one, it is the CHANGE that is wrong:
- **Loop Engineering.** A FRESH session each cycle beats one long conversation, and the agent NEVER
  decides it is done. Evaluators do, and the worker cannot run them. (The Ralph loop, made deterministic.)
- **Graph Engineering.** A loop laps in a FIXED order; a graph CHOOSES — a loop is the degenerate
  graph (one node, one back-edge). Generalising it buys conditional work, cost control (order checks
  cheap-to-expensive and short-circuit), recovery paths, and bounds that respond to what the run
  learned. In rlt that is Rust: `cheap.met()? && slow.met()?` is a
  real cost cut, not a style choice. ⚠ It is about TOPOLOGY, not memory.
  · **Second sense, different level:** durable knowledge is a graph too — `rlt/state/wiki/` is an OKF
  wiki (one concept per file, typed frontmatter, cross-linked), so a fresh session enters at the right
  node. `STATE.md` is rewritten every session; a multi-session PLAN parked there is LOST. It belongs
  in the wiki, which also survives rollbacks.
- **Agentic Workflows as Code.** A graph is a program, so write it in a language built for control
  flow. The whole orchestration is committed source — a Rust program you can unit-test, or a workflow file
  (`rlt/loop.yaml`) + `rlt/evaluators/*`, diffable and reviewable. This is also why the moat holds: evaluators
  are committed, so a tampered evaluator is restored by a rollback. ⚠ NOT "Agents as Code" — the agents
  stay agents; it is the WORKFLOW around them that becomes code.

**The bus.** `rlt send` steers a RUNNING workflow; with none running it is an ERROR, and stale
commands are purged at start — a queue does not outlive the workflow it was meant for. The rule lives
in `bus::queue_command`, which every channel goes through; it used to be decided separately by the
CLI and the web API, and they disagreed. An ANSWER is not a send: it is a durable fact written to
`rlt/private/asks.jsonl` (`rlt answer` / `POST /api/answer`), so it works with nothing running.
The loop drains the bus at each session boundary AND every second during a RATE-LIMIT WAIT
(`features/backoff.rs`) — a waiting loop is a running workflow: `wake`/`resume` end the wait (no sooner
than `ratelimit_min_gap_secs`, default 60, after the limited attempt), `stop` ends the run (exit 5), every
other command is re-queued for the next boundary. `wake` outside a wait is a no-op.

## CLI (run from the project root)
`<file>` is a workflow file, any name and place; its term's shape picks the interpreter (the loop engine or the runner).
- `rlt init [--agent claude|codex|copilot] [--force]` — scaffold `rlt/loop.yaml` + `RLT.md` + `state/STATE.md` + a starter evaluator.
- `rlt plan <file>` — dry run of a loop-shaped workflow: evaluate every evaluator once, print the starting scoreboard.
- `rlt run <file> [<project>]` — run it on the project (default: the current directory); a flag of the other
  engine is an error. Both: `--resume`. The loop engine: `--max-sessions N`, `--detach`, `--report-json`, `--base-branch <ref>`;
  it runs until the top-level `until`/`abort_if`. The runner: `--from <step>`, `--until <step>`, `--note <text>` / `--note-file <f>`
  (`--decided`), `--reset`, `--reentries <n>`, `--scenario <s.yaml>… --projects <dir>` (scripted agents, no tokens).
  `--resume` continues the last interrupted run: same `run_id`, session counter (next session = n+1),
  ratchet state and call ledger — truncated back to the last KEPT attempt (`features/resume.rs`). The run record names the
  file; `--resume` refuses a different file.
  Every ending writes `rlt/private/report.json` (`outcome` done|aborted|stopped|error — authoritative;
  schema `docs/schemas/report.v5.json`; older versions superseded). `--report-json`: logs → `rlt/private/run.log`, stdout = the report only.
  The report carries usage per session (`session_log`: worker and ruler apart, the model the agent REPORTED,
  tokens `input`/`output`/`cache_write`/`cache_read`, `cost_usd` + `cost_source` reported|partial|unknown) and totals.
  Exit codes of the loop engine: 0 done · 3 abort_if · 4 max-sessions · 5 stopped (rlt stop / SIGTERM / SIGINT) · 7 disk below
  `min_free_disk` · 1 error. Precedence at one session end: error > stopped > done > aborted. The runner: 0 done · 3 halted ·
  6 an atom's repair limit is spent · 1 error. `--project <dir>` = `--dir <dir>` (global).
  THE RUNNER'S SHAPES (a `seq` of phases of atoms: script, agent with its postcondition + critic, gate, `each` over a list,
  `par`, `choice`, exam; `docs/WORKFLOW_FILES.md`, `examples/process/`): an atom is its id; numbers and `G<k>` names are
  computed from position. One round of an agent atom's work (bounded by its `max:`) is recorded as kind `round`
  (`rounds`, `why_rounds`); `retry:` is only the policy for a session that failed for an infrastructure reason.
  `rlt cached -- <cmd>` is the evaluator cache it wraps script checks in.
- `rlt show <file> --list | --overview | --brief <step> <project> | --report map|timeline|profile <project>` — the
  runner's read-only views: the numbered steps (positions) as JSON, a Markdown table per phase, what an atom's worker and critic
  get, what a run left. Runs nothing.
- `rlt observed [--json]` — what the observe-only evaluators (`observe: true`) said: per evaluator how often each would have blocked. Reads `rlt/private/evaluations.jsonl`.
- `rlt inline-hook --spec <file>` (hidden) — the Stop hook of a Claude Code session with inline evaluators (`evaluators.<name>.inline`, `Atom::inline`): prints the
  block decision when an inline evaluator is not met. rlt writes the spec and the settings under `rlt/private/inline/`; nobody runs it by hand.
- `rlt status [--json]` — live scoreboard (reads `state.json`; cheap, does NOT re-verify). `--json` = the STABLE
  live document (`docs/schemas/status.v3.json`, `src/report/status.rs`): `running`, `current_step`, `session`,
  evaluators' `last` + `ratchet`, `detectors`, `open_asks`, `usage`, `waiting` — field names match the report.
  ⚠ `state.json` itself is INTERNAL; a new live field goes into `DashboardState` AND the status document + schema.
- `rlt dashboard [--once]` — live TUI (or one-shot snapshot).
- `rlt doctor [<file>] [--json]` — check the agents the file names are installed and the file is valid for them. `--json`: a
  versioned report (every backend's path/version/capability flags, isolation tiers available, problems).
- `rlt check <file> [--json]` — validate a workflow file of any shape EXACTLY as `rlt run` startup does, listing ALL problems
  at once, each with a dotted path into the file (`atoms.w.isolation`). Runs no evaluator/agent. Exit 1 on any problem.
- `rlt schema workflow` — print the JSON Schema of a workflow file (generated from the types; cannot drift).
- `rlt evaluate <file> <name>` — run ONE evaluator of a workflow file and print its evaluation (author/debug an evaluator).
- `rlt history [--json]` — run history + lifetime totals (`--json`: each run with its `usage` totals).
- `rlt send inject "<text>" | pause | resume | wake | budget <n> | stop | note "<text>"` — steer a RUNNING workflow.
  `wake` ends a rate-limit wait now (`resume` does too while waiting).
- `rlt answer <id> <value> [--json]` — answer an open ask (works with nothing running). `--json`:
  `{schema_version, accepted, reason, id, answer}` (`docs/schemas/answer.v1.json`); refused ⇒ exit 1.
- `rlt stop` — graceful stop (alias of `send stop`).
- `rlt spawn --name <n> --reason "<why>" -- <cmd…>` — a long task that outlives one worker session.
- `rlt skills install [--agent <a>] [--user]` — install the `/rlt:*` skills where the agent finds them.
- `rlt serve` — JSON HTTP API for the web UI.
- `rlt wiki lint [path] [--json]` — OKF v0.2 conformance of `rlt/state/wiki/` (or `path`): frontmatter + non-empty
  `type` on every concept, reserved `index.md` (§8) / `log.md` (§9). READ-ONLY — rlt never writes the worker's wiki
  (no frontmatter, never `verified`). Problems ⇒ exit 1; §5 family issues only warn. `docs/schemas/wiki_lint.v1.json`.

## A workflow file: `rlt/loop.yaml` (full reference in `docs/WORKFLOW_FILES.md`)
**RULE: quote every string scalar** — `agent: "claude"`, never `agent: claude`. Bare bools/ints stay unquoted.
The file does not name the project: the project is the folder `rlt run <file> [<project>]` runs it on.
ONE form; files with the old top-level `steps:`/`sequence:`/`phases:`/`kind:` keys are refused (no compatibility).

```yaml
roles:                           # inline (role → agent, model, effort) or { file: "<path in the project>", names: [...] }
  worker:                        # the role an agent atom runs on unless it names `role:`
    agent: "claude"              # claude | codex | copilot
    model: "claude-opus-4-8[1m]" # codex: OMIT the key (naming a model is a hard 400); copilot: "auto"
    effort: "max"                # low|medium|high|xhigh|max. DEFAULTS: claude max, codex high, copilot none.
  ruler:                         # THE RULER — runs .md evaluators + the summarizer. Immutable across a run.
    agent: "claude"
    model: "haiku"
defaults:                        # inherited by every agent atom; an atom may override any of these
  state: "state/STATE.md"        # worker-curated forward-advice file (under gitignored rlt/state/)
context:                         # READ-ONLY dirs from OUTSIDE the project; every atom must be sandbox/container
  - { path: "~/kb/brain", as: "brain", mode: "ro" }   # container: /context/brain · env RLT_CONTEXT_BRAIN
isolation_policy:                # run-level confinement beyond the tier
  network: { allow: ["api.anthropic.com"] }   # egress allow-list (default "open"); the agent's endpoint MUST be listed
  pass_env: ["NPM_TOKEN"]        # env NAMES into a container, never values · credentials: ["~/.config/x"] = ro mounts
evaluator:                       # the evaluators' run settings: timeout, image, evidence_max_mb
  timeout: 300
atoms:                           # named agent atoms. loop-engine keys: role worker_args state role_prompt prompt stage_only
                                 #   isolation image readonly writable retry timeout invariant.protected
                                 # prompt/role_prompt: ONE word ending in `.md` = a file (next to the workflow file, or
                                 # absolute), read at EVERY session start, hash → private/prompts.jsonl; else the text
  worker: {}                     # role: "worker" (the default)
invariant:
  conditions: []                 # evaluator names that must STAY met
  ratchet: {}                    # NUMERIC no-regression, e.g. { cc: { direction: "down", tolerance: 0.5, baseline: 12 } }
  no_regression: true            # roll back a session that makes a met evaluator unmet (false = annotate)
  protected: ["tests/oracles/**"]  # PROTECTED: readable, never changed — attempt-checked on EVERY tier
limits: { tokens: null, cost: null, sessions: null }   # null = unlimited
groups: {}                       # named evaluator lists, e.g. { quality: ["sonar", "lizard", "codescene"] } → count_met(quality) >= 2
merge_requires_improvement: false  # true ⇒ merge only if a DoD evaluator / group / ratchet IMPROVED, else `no_improvement`
abort_if: "over_budget OR over_iterations OR work_time >= 14400"  # GIVE UP (exit 3). SECONDS.
notify_if: "stalled"             # OPTIONAL, NON-TERMINAL: fire notify.cmd, KEEP RUNNING
notify: { cooldown_sessions: 3, cmd: ["curl -s --max-time 10 -d {{reason}} ntfy.sh/my-topic"] }
workflow:                        # THE TERM. A top-level `until` = the loop engine; its condition = SUCCESS (exit 0)
  until: "tests_pass"
  seq: ["worker"]              # entries: an atom's name, or { seq: [w], until: X, max: 4 }
```
The runner's shapes (`workflow: { seq: [ { id, name, seq: [atoms…] } ] }` and the other combinators) use the same
spelling for what both interpreters need: `roles:`, `evaluators:`, `defaults:`, and the run settings at the top level
(`memory: { enabled }`, `min_free_disk`, `agents`, `evaluator: { timeout }`, `invariant: { no_regression }`, plus
`user_settings`, `user_env`, `preflight`, `run`, `deny`, `repair`, `tools`, `ui`, `vars`, `dirs`, `settings`,
`modules`); there `roles: { file, names }` defaults to `names: [worker, critic]`, and no `roles:` at all to the agents
installed (`Roles::defaults`). What the workflow reads from outside is the `reads` of its outermost `seq`. A task (`task:`) takes `prompt` (a file: one word ending in `.md`; else the text),
`postcondition` (evaluators, or conditions), `review`, `max` (rounds; with `until`, the repeats), `until`, `reads`/`writes`,
`worker`, `critic`, `sections`, …; a gate is `gate: { id, question, doc, owner }`; a condition made true outside the run is
`condition:`, planned work `skip:`, the run's end with a reason `block: "<reason>"`, ordered tries `choice:`; an export of a module `import: <module>.<export>` with
`with:` and `slots:`.

### Condition grammar (`until` / `abort_if` / `notify_if`)
Bare evaluator names (met) combined with `AND` / `OR` / parens, an evaluator compared to a number (its value:
`coverage >= 80`; `.value` is refused), plus these terms: `all_goals`, `count_met >= N`,
`over_budget` (tokens), `over_cost` (**claude-only**), `over_iterations`, `stalled`,
`any_regressed(invariants)`, `count_regressed >= N`, a GROUP subset on any aggregate —
`count_met(<group>) >= k` (k of n), `all_goals(<group>)`, `any_regressed(<group>)` …, the attempt's own
history — `rollbacks >= N`, `consecutive_rollbacks >= N`, `no_improvements >= N`,
`consecutive_no_improvements >= N`, `no_changes >= N`, `consecutive_no_changes >= N`, `oscillating` (A→B→A over the unmet DoD-set, window
`oscillation_window`, default 4), `ratchet_regressed`, `<evaluator>.ref` (a ratcheted evaluator's
reference) — and the three clock terms — all **SECONDS**:
`wall_time` (e2e, human waiting included — a deadline), `human_wait_time`, `work_time`
(`wall_time − human_wait_time` — an effort ceiling, and what a run with humans in it wants).
⚠ `wall_hours` was REMOVED, not renamed: the unit changed by 3600×, so rlt hard-errors on the old key
rather than aliasing `wall_hours: 8` into an eight-SECOND ceiling.

`notify_if` is the NON-TERMINAL twin of `abort_if` — same grammar, but true ⇒ run `notify.cmd` (like a
hook: best-effort, non-fatal, in the current atom's isolation tier, and FOREGROUND + UNTIMED — so bound
every command, `curl --max-time 10`) and
the loop CONTINUES. Its evaluators join the run-set, never the DoD-set. `{{reason}}` (the rationale of a
evaluator named in the expression: `met` first, then highest `value`) / `{{project}}` / `{{session}}` /
`{{step}}` (the atom running) are substituted **shell-quoted by rlt** — never quote a placeholder yourself.
`cooldown_sessions` (default 3) debounces; an `abort_if` halt pings once ignoring it — including an
`abort_if` already true at launch; the `until` holding never pings (that is `hooks.on_stop`). `notify_if`
with an empty `notify.cmd` is a hard startup error; `notify:` alone is valid and means "ping only when
`abort_if` halts". **THE MOAT: put WORKER-AUTHORED signals (a `blocked` evaluator over a worker-written
file) in `notify_if`, never `abort_if` — otherwise the agent can end its own run.** `stalled`/`stuck`
read rlt's `evaluations.jsonl`, which is a PROTOCOL boundary, not a permission one — it sits in the
worker's writable cwd on every isolation tier. Only the process-internal terms (`over_budget`,
`over_cost`, `over_iterations`, `wall_time`/`human_wait_time`/`work_time`, `any_regressed(invariants)`,
`rollbacks`, `consecutive_rollbacks`, `no_improvements`, `consecutive_no_improvements`, `no_changes`,
`consecutive_no_changes`, `oscillating`,
`ratchet_regressed`, `<evaluator>.ref`) are unfakeable —
the attempt's history is computed in rlt's memory and only persisted (`rlt/private/attempt.json`) for resume.

**The ratchet** (`invariant.ratchet.<evaluator>: { direction: up|down, tolerance, tolerance_pct?, baseline? }`):
a ratcheted evaluator's `value` may not get worse than at the last KEPT attempt beyond tolerance, else the
session is an attempt regression (rolled back). Reference before the first keep: the `baseline:` seed, else
the baseline pass. A ratcheted evaluator with no `value` refuses at startup; one that errors never passes.
It joins the run-set, never the DoD-set. Driver: `Relentless::ratchet(name, Ratchet::down(0.5))`, read with
`rlt.attempt_state()`.
**Groups** (`groups.<name>: [evaluators]`): a NAME for an evaluator list, usable only as an aggregate
subset. A group is its members — all join the run-set; a group in the top-level `until` puts them in the DoD-set.
At the attempt an evaluator held ONLY through a group in the top-level `until` is verified with the group, NET (more members
met→unmet than unmet→met = regression), so a swap inside k-of-n is not a rollback. Refused at startup:
unknown member, empty group, duplicate member, reserved name, unknown group in a condition, literal k > n.
Code: `src/core/groups.rs` (`assess` = the one rule both attempts call). Driver: `Group::new` + `rlt.group(&g)`.
**`merge_requires_improvement: true`**: a staged session merges only if a DoD evaluator went unmet→met (a
group in the `until`: net gain) or a ratchet improved beyond tolerance; else ledger outcome `no_improvement`
— NOT a rollback (never `rollbacks`), counts for `stalled` and `consecutive_no_improvements`. Attempt
precedence: protected path > `red_file` > `stage_only` > regression > improvement.
**A session that changes nothing git-visible** (`StagedSession::NoChanges`): nothing to merge, base IS
what was verified, so the evaluations stay (no restore); ledger outcome `no_changes` — not a rollback, not
"was met"; counts for `stalled` (with its own readings) and `no_changes`/`consecutive_no_changes`, and
`sessions.no_changes` in the report. It is what bounds an idle worker that thinks it is done.
Do NOT name the SAME detector in `notify_if` and an entry's `until:`: the `until:` is resolved at the
start of the next session, so the human is paged before the recovery atom runs.

## Writing an evaluator (an evaluator IS a goal)
An evaluator lives at `rlt/evaluators/<name>.{sh,md}` (or in `evaluators/` next to the workflow file) and is referenced by its **bare NAME** in
the top-level `until`/`abort_if`/`notify_if`/`invariant.conditions`/an entry's `until:`.
- **`.sh`** = SCRIPT evaluator — runs and prints ONE line of evaluation JSON to stdout. Runs from the PROJECT
  ROOT (sees the worker's files). `chmod +x` it.
- **`.md`** = LLM RUBRIC evaluator — rlt sends it to the ruler as a READ-ONLY one-shot; it must return the same JSON.
- **Declared in `evaluators:` — a METRIC or SCORE evaluator over swe-metrics** (optional external tool):
  `evaluators: { cc_p95: { metric: { id: "complexity.cyclomatic", stat: "p95", tool: "lizard" }, max: 10 },
  quality: { score: { definition: "swe-default", version: "2" }, min: 80 } }`. No file. All such evaluators of a
  session share ONE `swe-metrics measure` (cache keyed on the tree, `metrics::measure`); a skipped/failed
  analyzer or absent metric ⇒ the evaluator ERRORS with the analyzer's reason (never met); several tools ⇒
  `tool:` or `combine: strictest|all|majority`; `scope: changed` ⇒ `--changed-since <base>`, and with
  no changed file its analyzer applies to the evaluator is VACUOUSLY met (`vacuous: true`, no value — moves
  nothing at the attempt: `groups::assess` and `landed_met` skip it). A score is
  computed with the INCUMBENT's report (`rlt/private/metrics/incumbent/`, replaced on every kept attempt) as
  `--baseline`; definition/version mismatch refuses; `null` ⇒ error. Their ratchet may omit `direction`
  (`max:` ⇒ down, `min:` ⇒ up, score ⇒ up; checked against the report). Declared + a file of the same
  name, or no `swe-metrics` where it runs / wrong schema ⇒ startup refusal. WHERE: the host's PATH, or on
  a container run `evaluator.image` (`metrics::probe::Site`; measured there by `metrics::contained` — project
  ro, fresh HOME per call, `TMPDIR=/tmp`, no persistent cache, the host's trivy DB mounted ro with updates
  off; `rlt evaluate`/`rlt plan` too, via `RunPolicy::evaluator_tier`). Code: `src/metrics/`.
- **Evidence:** files named in an evaluation's `evidence` (relative → `$RLT_EVALUATOR_SCRATCH` first, then the
  project) are COPIED after verifying to `rlt/private/evidence/<run_id>/<session>/<evaluator>/`
  (`core::evidence`, `features::evidence`), recorded on the ledger row (`evidence_saved`/
  `evidence_skipped`) and in the report. A path that resolves (symlinks included) outside the scratch
  and the project is REFUSED. Run-wide cap: `evaluator.evidence_max_mb` (default 100) — skip + record, never abort.

Evaluation contract (to stdout):
```json
{"met": true, "value": 3, "max": 3, "target": 3, "rationale": "3/3 tests pass"}
```
Optional `"mixed": true` = the evaluator's own measurements moved in different directions — a ratchet does
not count that evaluation as an improvement (`merge_requires_improvement`).
Optional `"vacuous": true` = met because there was nothing to measure — neither improvement nor
regression, and not a "was met" reading for the next attempt.
Optional `"blocked_by": "<path or atom>"` = unmet because of another atom's result: an atom gets no
repair round for it and goes to the repair at once.
`met` (bool) decides the attempt. `value`/`max`/`target` are numeric progress (used by `count_met`, deltas, the
scoreboard). `rationale` is a short human string.

Env rlt sets when running an evaluator: `RLT_SESSION`, `RLT_STEP`, `RLT_EVALUATOR`, `RLT_PROJECT_DIR`.

Name resolution: `evaluators/<name>` next to the workflow file first, then `<project>/rlt/evaluators/<name>`, then
`~/.rlt/evaluators/<name>`, the standard library rlt installs from its binary (which ships `cargo_test`, `build_ok`, `lint_clean`,
`git_clean`, `no_regression`, `stalled`, `cmd_exit`, `grep_count`). Runtime state stays in `<project>/rlt/{state,private}`.

Example — `rlt/evaluators/tests_pass.sh`:
```sh
#!/usr/bin/env bash
n="$(pytest -q 2>/dev/null | grep -oE '[0-9]+ passed' | grep -oE '[0-9]+' || echo 0)"
[ "$n" -ge 1 ] \
  && printf '{"met":true,"value":%s,"max":%s,"target":1,"rationale":"%s pass"}\n' "$n" "$n" "$n" \
  || printf '{"met":false,"value":0,"max":1,"target":1,"rationale":"none pass"}\n'
```

## File layout
```
rlt/RLT.md                   COMMITTED  standing project instructions the worker reads (the CLAUDE.md-analog)
rlt/loop.yaml                COMMITTED  the workflow file (any name and place; `rlt init` writes this one)
rlt/evaluators/<name>.{sh,md}    COMMITTED  the Definition of Done  ← THE MOAT: evaluators MUST stay committed
rlt/state/                   GITIGNORED runtime state THE WORKER WRITES (rlt reads it as untrusted input)
  STATE.md                     worker-curated forward advice (rewritten wholesale each session)
  wiki/                        worker-owned OKF knowledge base — durable; MULTI-SESSION PLANS live here
  sessions/  spawns.json  spawns/  BLOCKED.md
rlt/private/                 GITIGNORED runtime state RLT OWNS — carved OUT of the sandbox's writable set
  INSTRUCTIONS.md              the worker's whole `-p` (rlt REGENERATES it every session; the worker's ORDERS)
  LOG.md                       durable institutional memory (worker's input arrives sanitized via sessions/)
  evaluations.jsonl  attempt.json  calls.jsonl  clock.json  state.json  project.json  bus/  run.{pid,log}
  waits.jsonl                  every rate-limit wait: start (agent, until, partial ref) + how it ended
  report.json                  the end-of-run report — the STABLE interface for embedders (src/report/)
  violations.jsonl  protected/   write_deny: the rollback record + rlt's copies to restore from
  evidence/<run>/<session>/<evaluator>/  the files each evaluation cited, kept after its evaluator ran
  prompts.jsonl                per session: sha256 of every prompt/role_prompt file its brief read
  container/                   `isolation: container` runtime: a fresh worker HOME per session, the
                               evaluators' homes, a containerized evaluator's scratch + cache (engine-visible)
```
**`isolation: container` runs the AGENT in the atom's `image:`** (image contract + reference images in
`docker/`): as the project owner, never root; fresh `HOME`; credentials by NAME (`-e NAME`) or read-only
mount — never on argv, never in a ledger. Evaluators run in `evaluator.image` (the strongest tier, NO opt-out)
on a read-only project; hooks stay host tooling. Startup probes each image for its CLI and refuses a
mounted path the engine cannot see (colima shares only `$HOME`). Code: `src/isolation/{runtime,probe}.rs`.
**`isolation_policy.network: { allow: [...] }`** — ONE enforcement point, rlt's own proxy
(`src/isolation/egress/`): container = `--internal` network + a relay to the proxy (the reference);
macOS sandbox = Seatbelt outbound only to the proxy port, no DNS; Linux sandbox / podman / `none` are
REFUSED at startup, never silently open. Each agent's `api_hosts()` must be on the list.
**The split rule:** if the worker writing it could change *when the loop ends, what it may spend, or what
rlt believes happened*, it is private. `evaluations.jsonl` is why: forged `merged` rows make `stalled` report
met, so a project with `abort_if: "stalled"` has its worker end its own run. `src/paths.rs` is the
authority — the classification IS a test there. Binds only under `isolation: sandbox`/`container`; under
the default `none` the worker has the whole filesystem and no layout changes that.

**Protected paths (`invariant.protected`)** — `invariant.protected` ∪ each atom's own; globs `*` `?` `**`,
project-relative. UNION ONLY: `writable:` never subtracts from it. Two layers, and the SECOND is the
guarantee: (1) the kernel denies the write under `sandbox` (Seatbelt regex on macOS; bwrap `--ro-bind`
on Linux) and `container` (`:ro` mounts); (2) on EVERY tier, `none` included, `features/protect.rs`
hashes every covered entry (tracked, untracked AND gitignored) right before the worker and compares the
moment it exits — a difference is restored before verifying, recorded as `protected_path_violation` in
`rlt/private/violations.jsonl`, and the attempt rolls the span back regardless of evaluations or
`invariant.no_regression`. A bind tier (Linux sandbox, container) REFUSES any pattern but a literal path or
`dir/**` at startup; `none` warns that only the attempt applies. Platform matrix: `docs/WORKFLOW_FILES.md`.
Code: `src/protect/` (glob, snapshot, sha256, the matrix), `src/features/protect.rs` (the bracket).

## The interpreters (`src/` map)
One engine, several front ends, and no second execution model: adding one is the thing to refuse. An agent atom's
session (`Relentless::run(&Atom)`, the engine's call; `Atom` is the lowered session, never built by a program) and the
loop shape's walk dispatch through the **same** primitive; the runner is built on the `relentless::workflow` blocks
(`src/workflow/`), which are Rust on the same calls. A workflow file is parsed and lowered in `src/workflow/term/`
(`node.rs` the term and its parser, `atoms.rs` the atoms and their contract, `file.rs` the top-level keys, `import.rs`
imports; `to_loop.rs` lowers the loop shape onto `core::config::RelentlessConfig`, the other lowering targets
`workflow::runner::format::Program`; both are lowering targets, not file formats). A shape neither runs is a located
`not interpretable yet`; a file of neither shape runs on the Rust interpreter (`src/driver/file.rs`). Modules: `src/workflow/modules/` (load, resolve, rebase; `Modules::lookup` is an exact name).
The Rust interpreter of a term is `src/driver/facade/interpret.rs` (+ `interpret/atoms.rs`): `Workflow::run` (via
`driver::current`) runs every shape on the engine's calls (`run`, `evaluate`, `attempt`/`rollback`, `fork`/`merge`,
`gate_bool`); `src/algebra/` builds terms in Rust.
`rlt check` on a term: `src/check/term/` (wiring, parallel safety, conditions); contracts at run time: `src/core/contract.rs`;
refresh: `src/workflow/refresh.rs`.

**Internal names** (the two interpreters and their lowered types):
- `crate::loop_engine` — **the loop engine**: runs the loop shape (a top-level `until` over atom names); `core::walk`
  laps its entries (`WalkEntry`: an atom's name + `until`/`max`), each atom an `AtomBody` resolved into a `ResolvedAtom`.
- `crate::workflow::runner` — **the runner**: every other shape (named `seq`s as phases, `each`, `par` lanes, gates,
  `choice`, the repair, re-entry, refresh). Its lowered unit is `runner::format::Node` with
  `Kind::{Script, Agent, Gate, Each, Par, Exam, Condition, Skip}` (`each`/`par` hold others); `AtomSettings` are an
  agent atom's run settings; `runner::choice` builds a `choice`'s tries, `runner::tries` runs them.
- `core::contract::AtomContract` — an atom's contract beyond the run's.
- `runner::format::Program` — the runner's lowered program (phases of `Node`s), built by `term::to_runner` (`term::program`
  parses a file's text into one); `runner::tries::Tries` is one agent atom's tries while they run.
- Atom-meaning API names: `Roles::atom(role, name, prompt_file)`, `Flow::log()` (the run's history), `Flow::script_atom`,
  `EvaluatorCtx::atom()`; `workflow_file::Type::{Loop, Runner}`; `rlt run --help` groups its flags under "Loop engine"
  and "Runner".

**Where "step" stays** (and only there): a step is one position or move of a run, not an atom. The step key and number
(`2.5`, what `--from`/`--until`/`--brief` name, `rlt show --list`), the `{{ step.<id> }}` template variable (a position's
number), the notify placeholder `{{step}}` and the env `RLT_STEP` (the atom running now), and record and JSON fields named
`step`/`current_step` (state.json, status.v3, evaluations, activity, usage: which atom made that move), the runner's history file `rlt/private/steps.jsonl` (one row per move), the project settings' `steps.<id>` and the hooks file's `step:`/`steps:` (keyed by position), and the loop engine's one lap move (`step_once`, "failed to evaluate this step").

```
src/core/walk.rs      the WHOLE of the loop shape's flow (~30 lines): lap the entries, honour until+max.
                      Exhausting `max` without the condition holding is an ERROR, not an advance.
src/driver/facade.rs  `Relentless`, a run: the engine's calls the interpreter runs atoms on, lazy+memoized evaluators.
src/core/evaluator.rs     runs an evaluator (script/rubric/native) and confines it AS AN EVALUATOR. The tier is the
                      STRONGEST any atom declared — ⚠ NOT `cfg.run_isolation()`, which reads
                      the file's atoms and so returns `none` for every driver (they build atoms in code).
                      Then: run-level tier,
                      project READ-ONLY, writes relocated to a shared per-session `$RLT_EVALUATOR_SCRATCH`.
src/core/evaluations.rs  `rlt/private/evaluations.jsonl` — one row per evaluator per ATTEMPT, never per atom.
src/metrics/          metric/score evaluators over swe-metrics: `declare` (startup: kinds, ratchet directions,
                      shared `--only` sets, the probe), `report`+`combine` (pure selection), `measure`
                      (ONE measurement per session tree — a process cache; the incumbent, promoted on a
                      kept attempt and by the baseline pass), `score`, `contained` (the container tier:
                      swe-metrics in `evaluator.image`). swe-metrics is OPTIONAL: nothing here
                      runs unless an evaluator is declared with `metric:`/`score:`.
src/core/ratchet.rs   the numeric ratchet + the attempt's own history (rollbacks, oscillation). Engine
                      state (`eng.attempt`), moved ONLY in `features::attempt::keep_or_rollback` — the body
                      both front ends share — and persisted to `rlt/private/attempt.json` + driver
                      `Attempt` call records (what `--resume` restores).
src/usage.rs          what every agent call REPORTED (model, 4 token kinds, cost) → `usage::Ledger` per session.
                      Charge through `LoopState::charge_usage`/`charge_ruler` ONLY — they feed the ceilings,
                      the per-agent tally and the report's `session_log` together. A kind an agent does not
                      report stays `None`; never fold one kind into another (cache writes are NOT output).
src/driver/facade/fork.rs  parallel work for a driver: `fork(&mut self)` (an instance in a worktree of its own),
                      `merge(&mut self, fork)`, drop = discard. `Relentless` is `Send + Sync`; parallelism is plain
                      Rust (rayon, `std::thread`). A fork shares the run's bus, asks, views and spend through
                      `lanes::Shared`. The runner's parallel `each` / `par` run on `workflow/runner/lanes.rs`.
src/core/calls.rs     `rlt/private/calls.jsonl` — the CALL ledger that makes `--resume` work (the driver's
                      calls; on the YAML path one `run` row per session + one `attempt` row per verified one,
                      the atom's label carrying the walk position — `features/resume.rs`).
                      Fast-forward is sound only back to the last KEPT attempt (OD-12): everything after
                      it is parked on per-run span branches the ledger cannot carry.
src/assembly.rs       builds the run-set: `until ∪ abort_if ∪ invariant.conditions ∪ every entry's until ∪ ratchet keys
                      ∪ every group member` (a group named in the top-level `until` joins the DoD-set too).
                      An evaluator named by NO expression never runs, however many files sit in rlt/evaluators/.
                      `build` COLLECTS every problem (a `Problem {path, message}`); `assemble` is
                      its startup face. `src/check.rs` (`rlt check`) runs parse → build →
                      `capability::assess` → agent preflight with the same functions — add a new
                      startup refusal THERE (as a located `Problem`), never as a bare `bail!`, or
                      `rlt check` stops seeing it.
src/schema.rs         `rlt schema workflow` = schemars over the file types (`WorkflowFile`). A new file struct needs
                      `JsonSchema` beside `Deserialize`; `tests/schema.rs` validates every shipped
                      example + the scaffold against it with an independent validator.
```
Driver-path traps: `Relentless` boots **lazily** (a `cycles=0` driver publishes nothing and is invisible to
both readers); `eng.evaluators` is **empty** on that path, so anything reading it sees no evaluators — the
facade publishes its own into `dash.evaluators`. Tests: `tests/driver_api.rs`, `tests/samples.rs`.

## The three "agent" surfaces — do NOT conflate
- **The worker** (rlt's inner agent) reads `rlt/RLT.md` + the rlt-composed `rlt/private/INSTRUCTIONS.md`.
- **An agent OPERATING rlt** uses the CLI above + the `/rlt:*` skills (`rlt:new` / `rlt:status` / `rlt:supervise`).
- **This file** is the condensed reference for an agent working in/with this repo.

## Working ON this repo (contributing to rlt itself)
- **Before any commit:** `cargo build` (0 warnings) · `cargo test` · `cargo clippy --all-targets -- -D warnings` · `bash scripts/e2e.sh` (~12 min).
- **Run `cargo test` / e2e OUTSIDE the sandbox** (they SIGKILL processes + bind sockets; a sandboxed e2e gives false failures). If `rtk` rewrites cargo output, use `rtk proxy cargo …`.
- **THE MOAT — never break it:** gitignore ONLY `rlt/state/` + `rlt/private/`, NEVER all of `rlt/`. The evaluators must stay committed so a rollback can restore a grader a worker tampered with.
  The same entries go to `.git/info/exclude` (`git::ensure_rlt_excluded`): a rollback can delete an
  uncommitted-on-base `.gitignore`, never `info/exclude`.
- **A session cut short (rate limit, Ctrl-C, `rlt stop` mid-session) is INCOMPLETE — never verified, never
  lost:** its work goes to `refs/rlt/partial/<run>/<session>` and the tree is reset (`features/partial.rs`,
  `git/partial.rs`). A rate-limit wait publishes `waiting: {reason, agent, until}` in `state.json`
  and the report, and its seconds are excluded from `work_time`.
- **rlt owns ALL git; the worker NEVER runs git** — the worker just edits files. rlt auto-commits its work on the session branch (a `GitAutoCommit` handler on `on_evaluate`), then merges/keeps or rolls back. The worker never adds/commits/merges/pushes. (GIT_REDESIGN.)
- **Verify agent behavior on the WIRE** (`scripts/e2e_real.sh`), never from docs — agent CLIs differ (Codex's `-p` is `--profile`; only Claude reports dollar cost; etc.).
- **Adding a backend:** `docs/BACKENDS.md` (contract, capability flags = refuse rather than degrade, recorded fixtures
  in `tests/fixtures/agent-streams/`, required tests, checklist). Kiro: investigated, not implemented (`docs/backends/kiro.md`).
- **Design specs live in `internal/`** (gitignored): `SEQUENCES.md`, `STATE_REDESIGN.md`.

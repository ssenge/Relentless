# Workflow files

Relentless is Rust: a workflow is a value of one type, `Workflow`, run with `.run()`, with any control flow around it:
`if`, the best of several tries, cycles ([RUST_API.md](RUST_API.md)). A **workflow file** is the same thing as data: ONE
form, whose `workflow:` key is a **term** of the algebra — atoms (a task: an agent's work, a script, a human's gate, a
block, …) combined by `seq`, `when`, `choice`, `par`, `each` and `attempt`, `until` on any of them ([The term](#the-term)). The rest of the file is the
run-level settings ([The file](#the-file)).

A workflow file has any name and any place (`rlt/loop.yaml`, `my_process_v3.yaml`). One executor runs its term, the same
that runs a term built in Rust (`w.run()`), making the same library calls direct Rust makes ([The executor](#the-executor)):
any combinator anywhere, atoms without ids (named after their prompt's or script's file), every atom an attempt of its own.
`examples/demo.yaml`, its prompt and evaluators in `examples/demo/`, the folder of its name:

```yaml
workflow:
  seq:
  - choice:
    - task: { prompt: prompts/fix.md, until: "tests AND readability >= 80", max: 3 }
    - block: "the fix did not reach the bar in three rounds"
  - gate: { question: "Approve the change to add.py?" }
```

Two styles of term are common, and both are just terms: a **goal** over named agent atoms (a top-level `until` on a `seq`
of them: one job, repeated in fresh sessions until the condition holds; [A goal over named atoms](#a-goal-over-named-atoms)),
and a `seq` of **phases**, each a `seq` of atoms, `when`s, `each`es, `par`s and `choice`s, with gates for humans
([Phases and the run](#phases-and-the-run)). Every key of the term is a word of Rust's too, a constructor or a builder
method of the same name (`task(..)`, `.writes(..)`, `.max(..)`; `tests/symmetry.rs`). Every file spells its sections the
same: [roles](#roles), [evaluator declarations](#evaluator-declarations) and the [run settings](#run-settings);
[where files are found](#where-files-are-found) says how each resolves the files it names. The file has no name key: the
project folder names the project.

```
rlt run <file> [<project>]                      # run it; <project>: the current directory
rlt check <file> [--json]                       # every problem at once; runs nothing
rlt schema workflow                             # the JSON Schema of a workflow file
rlt plan <file>                                 # run the run's evaluators once, print the starting scoreboard
rlt evaluate <file> <name>                      # run one evaluator once, print its evaluation
rlt doctor [<file>]                             # this host: the agents, the isolation tiers, what the file asks for
rlt show <file> --list | --overview             # its numbered steps; a table per phase
rlt show <file> --brief <step> <project>        # what the atom's worker and critic get
rlt show <file> --report <kind> <project>       # what a run left, as a map, a timeline or a profile
```

Every flag of `rlt run` goes with every file:

| flag | does |
|---|---|
| `--resume` | continue the project's last interrupted run of this file: its call ledger (one row per session, one per attempt) is replayed back to the last kept attempt ([`rlt run --resume`](#rlt-run---resume)). The run record names the file, and `--resume` with a different file is refused. |
| `--max-sessions <n>` | stop after this many sessions (exit 4); `0` (the default) falls back to `limits.sessions` |
| `--detach` | run in the background: write `rlt/private/run.pid`, log to `rlt/private/run.log` |
| `--report-json` | send every log line to `rlt/private/run.log` and print only the [run report](#the-run-report-rltprivatereportjson) when the run ends |
| `--base-branch <branch>` | the branch the sessions start from and merge into; overrides `session_isolation.base_branch`. Must name an existing commit. |
| `--from <step>`, `--until <step>` | start at a step, stop after one ([Identity, numbers and names](#identity-numbers-and-names)) |
| `--note <text>` \| `--note-file <file>` `[--decided]` | what a later atom found wrong with the result of the atom `--from` names: it leads that atom's brief. `--decided`: the note is what humans decided at an approval, not a fault, and the atom adjusts its result to it (unchanged where it doesn't concern it). The atoms after it are [refreshed by their read set](#re-entry-and-refresh) |
| `--reset` | with `--from`: take back what the run changed from that step on (the `run.own` files excepted) |
| `--reentries <n>` | how often the repair already sent this run back (a restart carries the count on) |
| `--scenario <scenario.yaml>… --projects <dir> [--keep]` | play the workflow with scripted agents ([Scenarios](#scenarios)) |

Every part of the file is parsed with `deny_unknown_fields`, so a misspelled or misplaced key is a **hard error at
startup**, never a silent no-op: a `limits:` nested where it does not belong fails loudly instead of becoming a decorative
spend ceiling.

## The file

```yaml
roles: { worker: { agent: claude }, ruler: { agent: claude, model: haiku } }   # who does the work
evaluator: { timeout: 300 }                    # the evaluators' run settings
evaluators: { cc_p95: { metric: { id: complexity.cyclomatic, stat: p95 }, max: 10 } }   # declared evaluators
defaults: { isolation: none }                  # inherited by every agent atom
atoms:                                         # named agent atoms: a term names one by its name
  worker: {}
  reconsider: { role: worker, prompt: "Step back.", stage_only: true }
invariant:                                     # what must keep holding over the run
  conditions: [builds]                         #   evaluators that must STAY met
  ratchet: { cc_p95: { direction: down, tolerance: 0.5 } }   # numbers that may not get worse
  no_regression: true                          #   roll back work that makes a met evaluator unmet
  protected: ["tests/oracles/**"]              #   paths every atom may read and none may change
abort_if: "over_budget OR consecutive_rollbacks >= 3"      # give up (exit 3)
limits: { tokens: 5000000 }                    # the run's ceilings
workflow:                                      # THE term
  until: "tests_pass AND lint_clean"
  seq:
    - { seq: [worker], until: tests_pass, max: 4 }
    - reconsider
```

| key | what |
|---|---|
| `roles` | the roles the atoms run as ([Roles](#roles)) |
| `evaluator` | `{ timeout, evidence_max_mb, image }`: every evaluator's time limit (default 300 s), the evidence cap and the evaluators' image ([Run settings](#run-settings)) |
| `evaluators` | evaluators declared by name, or a file evaluator's settings ([Evaluator declarations](#evaluator-declarations)) |
| `defaults` | inherited by every agent atom: `worker_args`, `state`, `role_prompt`, `isolation`, `image`, `worker`, `critic`, `max`, `reads`, `writes`, `tools`, `first`, `note`, `retry`, `timeout` |
| `atoms` | named agent atoms; a term names one by its key |
| `invariant` | `conditions`, `ratchet`, `protected`, `no_regression` (default `true`: roll back; `false` annotates): the run's, every session is held to it; an atom's own `invariant` is checked after that atom ([Contracts at run time](#contracts-at-run-time)) |
| `abort_if`, `notify_if`, `notify`, `limits`, `groups`, `oscillation_window`, `merge_requires_improvement` | [the run-level conditions and ceilings](#the-run-level-keys) |
| `repair` | what looks for a failed atom's cause ([The repair, hooks, the cache](#the-repair-hooks-the-cache)) |
| `vars`, `vars_file`, `dirs`, `settings`, `run`, `deny`, `tools`, `ui` | [the run's record, briefs and settings](#the-file-1) |
| `agents`, `min_free_disk`, `memory`, `user_settings`, `user_env`, `preflight` | [Run settings](#run-settings) |
| `heartbeat_secs`, `watchdog`, `ratelimit_backoff_secs`, `ratelimit_min_gap_secs`, `hooks`, `prompt_includes`, `summary`, `session_isolation`, `instructions`, `context`, `isolation_policy` | [the rest of the top level](#a-goal-over-named-atoms) |
| `modules` | the folders of the modules the term imports from (its direct dependencies), relative to the file ([Modules](#modules)) |
| `workflow` | THE term ([The term](#the-term)); the condition of its outermost `until` is the run's goal. A file without one declares evaluators and atoms only (what `rlt evaluate` and `rlt plan` need) |

Every key applies to every workflow file, whatever its term.

## The term

A term is a YAML node: a **string** names an atom under `atoms:`; a **mapping** has exactly one head key, and the keys that
go with it.

| head | keys that go with it | what it does |
|---|---|---|
| `task: { … }` | — | an agent's work: a fresh session of its role's agent, verified by its postcondition, up to `max` rounds (with `until`: again until the condition holds, at most `max` times) |
| `script: { id, run, … }` | — | a command run in the project: its last output line is its evaluation (`{"met": …}`) when it prints one, else it is met on exit 0; what it wrote is committed |
| `gate: { id, question, doc, prepare, owner, go_live }` | — | a human's decision; only `question` is required, and a no ends the run blocked (exit 3, `<atom>: not approved`) ([`G<k>` names](#identity-numbers-and-names)) |
| `condition: { id, … }` | — | a condition a human makes true outside the run (the run records it and goes on); with a postcondition, met when its checks hold now |
| `exam: { id, examinee, answers, grader, repairer, rounds, … }` | — | an examinee answers, a grader grades, a repairer repairs |
| `skip: { id, name }` | — | a place kept in the order, not run (planned work) |
| `block: "<reason>"` | — | the run ends here, blocked, with the reason (exit 3), wherever it stands |
| `seq: [terms]` | `id`, `name`, `before`, `after`, `meta`, `reads` | the terms in order; with an `id` and a `name`, a **phase**. At `workflow:`, its `reads` are what the workflow reads from outside it (a human's files, the project as it is) |
| `when: <condition(s)>` | `do` (required), `otherwise` | `do` when the condition holds, else `otherwise`; without `otherwise` an atom that does not apply is skipped (recorded `skipped`) |
| `choice: [terms]` | — | "or else": ordered tries, each an attempt (a try that is not met is rolled back), until one is met and kept; tasks that all share one `id` are one task's tries ([Settings](#settings)) |
| `par: [terms]` | `id`, `name`, `lanes` | the terms at once, as [lanes](#parallel-lanes), joined in the listed order |
| `each: { file, list, items, key }` | `do` (required), `id`, `name`, `lanes` | `do` once per item of a list, in order; with `lanes`, as lanes |
| `attempt: <term>` | `keep_if` | one attempt of the term: kept when `keep_if` holds, else rolled back |
| `import: <module>.<export>` | `with`, `slots` | an export of a module the file declares, where the node stands; `with:` binds its variables while it runs ([Modules](#modules)) |

**`until` (+ `max`) goes on any node**: `until(c, A) = (¬c·A)*·c`. The condition is asked first: when it holds, the node
does not run; otherwise the node runs and the condition is asked again, until it holds. `max` bounds the node's runs; a
body that ends unmet goes round again, and one that ran no atom while the condition does not hold ends the `until` unmet
(nothing could change). After `max` runs with the condition still not holding it **gives up**: unmet, which a `choice` or an
`attempt` takes as a failed try, and which elsewhere ends the run unmet (exit 3, "the workflow was not met: `until: X`
exhausted `max: N` without holding"). On an
atom it is a key of the atom's own mapping (`task: { prompt: prompts/fix.md, until: tests, max: 3 }`; a task's `max`
alone is its rounds); on a combinator it stands beside the head (`{ seq: [worker], until: tests, max: 4 }`). A `max`
without `until` is refused (but a task's or an exam's).

A node with no head or two heads, a key that does not go with its head and a missing `do` are each refused at the node's
path (`workflow.seq[1]: `lanes` doesn't go with `seq` (it takes `id`, `name`, `before`, `after`, `meta`, `reads`, `until`, `max`)`).

**Atoms carry a contract** — keys of the atom's own body:

| key | what |
|---|---|
| `precondition: [conditions]` | what must hold before it runs; one that does not hold keeps it from running and ends the run |
| `postcondition: [conditions]` | what holds after it: its evaluators. An entry is an evaluator's name (declared under `evaluators:`, or a script evaluator), a script with its arguments (`"evaluators/unit.sh {{ item }}"`), or `{ run \| evaluator, name, when: last, observe, yield_after, inline }` |
| `invariant: { conditions, ratchet, no_regression, protected }` | what must keep holding while it runs, added to the run's `invariant` |
| `reads: [pathspecs]` | what it reads (absent: everything) — after a re-entry, an atom with none of them (nor its `writes`) changed and its postcondition met is [refreshed](#re-entry-and-refresh): it doesn't run |
| `writes: [globs]` | what it may change (absent: everything); a change outside fails it like an unmet postcondition |
| `max: n` | an agent's (or exam's) own bound: the rounds of work until its postcondition holds (a task's default: 2) |

An **agent atom** further takes `id`, `name`, `role` (a role under `roles:`), `worker: { agent, model, effort }`, `critic`
(`false`, `true` or a role), `prompt` and `role_prompt` (a file, one word ending in `.md`, or the text), `review` (`true`:
`<dirs.reviews>/<id>-review.md`, or a path), `sections`, `constraints`, `note`, `tools`, `first`, `retry`, `timeout`,
`worker_args`, `state`, `stage_only`, `isolation`, `image`, `readonly`, `writable`, `deny`, `before`, `after`, `quality`,
`on_fail`, `meta`. Every one of them applies on every agent atom. Without `prompt` it uses `<dirs.prompts>/<id>.md` when
that file exists, else it has no task text (its brief is the run's own: instructions, state). `stage_only: true`: its
session stages its work; nothing is evaluated or kept after it, and the next attempt decides.

**A condition** is an expression in the [condition language](#the-condition-grammar) — evaluator names with `AND`/`OR`/
`NOT`, `count_met(group) >= 2`, `coverage >= 80`, the clock and attempt terms. A bare evaluator name means "this
evaluator is met". A `when:` condition may instead be a command, its first word a script path (`scripts/has.sh ui`), met
on exit 0; a list of them must all hold.

`retry:` is the policy for re-running a session that failed for an infrastructure reason ([Retries and
timeouts](#retries-and-timeouts)); `max:` bounds the **rounds** of work until the postcondition holds. The run record
calls one such round `round` (`rounds`, `why_rounds` in the reports).

## Modules

A **module** is a folder with a `module.yaml`; it names, versions and ships workflows. Its exports are what other
workflows import.

```yaml
# greet/module.yaml
name: greet                       # a word without dots
version: 0.1.0
dependencies:                     # the modules its workflows import from: local folders, relative to this one
  - { name: base, path: ../base }
exports:
  hello: hello.yaml#hello         # the named atom `hello` of the module's workflow file hello.yaml
  stamp: stamp.yaml               # the term under `workflow:` of stamp.yaml
```

A module's workflow files are ordinary workflow files (they are read, not run on their own); their atoms' prompts,
rubrics, sections, scripts and evaluators resolve in the **module's folder**: a relative path, a command's script, and an
evaluator named bare (`postcondition: [greeted]` is `evaluators/greeted.sh` of the module). Project paths (`reads`,
`writes`, a gate's `doc`, an `each`'s list) stay the project's.

A workflow file declares the modules it imports from under `modules:`, and imports an export with `import:`:

```yaml
modules: [greet, app]             # folders with a module.yaml, relative to this file
workflow:
  seq:
  - id: greet
    name: Greet
    seq:
    - import: greet.hello         # <module>.<export>
      with: { who: "the team" }   # variables bound for the imported workflow (its prompt names {{ who }})
      slots:                      # the export's parameters, filled by its caller
        postcondition: [evaluators/polite.sh]   # ADDED to greet.hello's postcondition; resolved here, in the caller's folder
    - import: app.sign            # a `seq` of app's: its atoms take the import's place in the phase
```

- **`with:`** binds variables (like `vars:`) for the imported workflow while it runs; each import has its own values.
- **`slots:`** are the export's parameters, filled by whoever calls it. The one kind built is **`postcondition:`**:
  conditions added to the export's postcondition (it only gets stronger); the evaluators they name resolve in the
  caller's scope. On an export that is an atom they join its own postcondition (an agent atom works further rounds until
  they hold); on a combinator they are checked after it as a whole. Every export offers this slot; another slot name is
  refused.
- **Rule 1**: a workflow imports only from the modules it declares: the top-level file from its `modules:`, a module's
  workflows from its `dependencies` (and its own atoms by name).
- **Rule 2**: the module dependencies form no cycle; `rlt check` names the cycle (`app → greet → app`).
- An import naming an unknown module or export, `<module>.<export>` without a dot, or a dependency whose folder holds a
  module of another name is an error at the import's path; a problem inside a module's export sits at
  `<module>.<export>.<path>` (`app.sign.seq[0].import`).
- The lookup is an exact name among the declared modules: one version of a module per run, no registry, no version
  ranges.

`rlt check` checks the term with its imports in place: what an imported atom reads and writes counts for the
[wiring and the parallel safety](#what-rlt-check-verifies-on-the-term) (`workflow.seq[0].seq[0].import.script.reads[0]`).
The imported term runs where the import stands (a phase, an atom, or a `seq` whose atoms are spliced into the phase).
`examples/modules.yaml` is a runnable example with a scenario.

## The executor

One executor (`src/exec/`) runs every term, read from a file or built in Rust: every combinator, anywhere. A file's
run-level keys configure the run; every key applies to every file, and every key of an atom applies on every atom.

- **The goal.** The run's goal is the condition of the term's outermost `until`. Every agent session is held to the
  run-set after it runs (the goal, `abort_if`, `notify_if`, the run's invariant conditions and ratchets, the groups). The
  run ends met (exit 0) as soon as the goal holds after a session, its work kept first; a run whose goal holds at launch
  starts no session. `abort_if` ends the run (exit 3, `ABORT`), `notify_if` notifies and goes on, and `limits` are
  ceilings (sessions: exit 4, `reached max_sessions=N`).
- **The invariant.** The run's `invariant` (`conditions`, `ratchet`, `no_regression`, `protected`) holds every session:
  with `no_regression` (default `true`) a session that makes a met goal or invariant evaluator unmet is rolled back;
  `no_regression: false` annotates. An atom's own `invariant` is checked after that atom.
- **An unmet atom.** Where a `choice`, an `until` or an `attempt` takes it, an atom that ends unmet is unmet: its
  session's work is rolled back and what it left uncommitted is taken back. Anywhere else it is a failure: the repair
  (`repair:`, [The repair, hooks, the cache](#the-repair-hooks-the-cache)) looks for its cause, else the run halts (exit 3).
- **Ids and numbers.** An atom's id is its `id`, else its prompt's or script's stem, else its name or question as a word.
  Numbers come from position per phase (a `seq` with an `id`; atoms outside any phase are in the phase `workflow`), and
  gates are named `G<k>` ([Identity, numbers and names](#identity-numbers-and-names)).
- **Lanes.** `par` and an `each` with `lanes` run their items as lanes, each in a git worktree of its own, `lanes.max` at a
  time, joined in the listed order ([Parallel lanes](#parallel-lanes)); the project must be a git repository with a clean
  tree. An `each` without `lanes` runs its body per item, in order.

At `rlt run` the term's own check (wiring, parallel safety) is printed as warnings; `rlt check` refuses on its errors
([Checking a file](#checking-a-file--rlt-check--rlt-schema)). Exit codes: `0` done · `3` not met, blocked, halted or
`abort_if` · `4` max sessions · `5` stopped · `6` an atom's repair limit spent · `7` disk · `1` error.

## Contracts at run time

An atom's contract is checked wherever it runs, in a file or in Rust, by the same rules (`src/core/contract.rs`,
`exec::contract`):

| part | when | unmet |
|---|---|---|
| `precondition` | before the atom runs; each condition read over the evaluators it names | the atom does not run and the run ends blocked with the reason (`` `x` does not run: its precondition `ready` does not hold ``), exit 3; in Rust, the `Err` |
| `postcondition` | after the atom's work | the atom's next round (`max`); its rounds spent, the atom is unmet ([The executor](#the-executor)) |
| `writes` (if declared) | after the atom's work: every file it changed since it started — new, changed and deleted files, renames as both — must be covered by a glob of `writes` (a pattern also covers what is under a directory it matches) | as an unmet postcondition, the files outside named in the reason |
| `invariant.conditions` | an evaluator met when the atom started must still be met after it | as an unmet postcondition |
| `invariant.ratchet` | a number may not get worse than when the atom started, beyond its tolerance (`direction` required on an atom) | as an unmet postcondition |
| `invariant.no_regression` | the run's: a session that makes a met goal or invariant evaluator unmet is rolled back (default `true`; `false` annotates) | rolled back |
| `invariant.protected` | the paths no atom may change: the run's and the atom's together ([Protected paths](#protected-paths--invariantprotected-readonly-writable)) | restored and rolled back |
| `reads` | recorded (for `rlt check`'s [wiring](#what-rlt-check-verifies-on-the-term) and a [refresh](#re-entry-and-refresh)); not enforced — `deny` narrows what an agent may see | — |

The write check never counts what git ignores, rlt's own folder `rlt/`, the `.gitignore` rlt keeps, or the run's own
records (`run.history`, `run.notes`, `run.open_points`, `run.own`). Where an atom "started" is `refs/rlt/before/<key>`
(each start of the atom moves it; what a repair in place commits is the repair's, not the atom's). The write check and
the invariant run with the atom's after-hooks (recorded as `hook`), the invariant's evaluators measured by its
before-hooks. A `stage_only` atom is not evaluated: its work is verified with the span it stages into.

## Checking a file — `rlt check` · `rlt schema`

- **`rlt check <file> [--json]`** runs EVERY startup check `rlt run` makes: parse, atom and evaluator resolution, the
  condition grammar, the atoms' files and keys, what the agents can do, the isolation tier's availability, each agent CLI
  on PATH, the rules this page names as refused by `rlt check`, and the term's own check
  ([below](#what-rlt-check-verifies-on-the-term)), whose errors it refuses where `rlt run` only warns. It lists **all**
  problems at once instead of stopping at the first, and runs no evaluator and no agent. Each problem carries a dotted
  path into the file (`atoms.worker.isolation`, `workflow.seq[1].until`; `""` = the file as a whole) and the message
  startup would print. Exit **0** valid · **1** any problem. It prints a readable list on stderr and its evaluation as
  one JSON line on stdout, `{"met", "rationale", "problems", "warnings"}`, so an evaluator can run `rlt check` as is;
  `--json` prints the report document instead:
  ```json
  {"schema_version": 1, "ok": false, "config": "rlt/loop.yaml",
   "problems": [{"path": "roles.worker.agnet", "message": "unknown field `agnet`, expected one of `agent`, …"},
                {"path": "workflow.until", "message": "no evaluator named `ghost` …"}],
   "warnings": []}
  ```
  `warnings` are non-fatal (a dollar guard inert on an agent that caps itself, a check of the term that can't decide);
  in the readable list a warning is a `⚠` line.

### What `rlt check` verifies on the term

Beside the startup checks, `rlt check` reads the term in the order it runs (`src/check/term/`; the same function a Rust
program calls, [`docs/RUST_API.md`](RUST_API.md#checking-a-workflow)). Each finding is an error (exit 1) or a warning, at its
path (`workflow.seq[0].seq[2].agent.reads[1]`, `atoms.worker.reads[0]`):

| check | error | warning |
|---|---|---|
| **wiring**: each declared `reads` glob is covered by what the workflow `reads` from outside (the `reads` of its outermost `seq`) or by the `writes` of an atom that runs before it on every path | nothing before it covers the read (no input, no earlier write overlaps it) | it overlaps an input or an earlier write without lying inside one: the check can't decide |
| **parallel safety**: the branches of a `par` write apart; so do the lanes of an `each` with `lanes` | two branches' `writes` may share a path (overlapping or undecidable); a write of an `each`'s lanes that doesn't name `{{ item }}` | a branch (or the lanes' body) has an atom without `writes` |
| **conditions**: each condition parses (the grammar and its type rules) and every evaluator it names resolves: declared under `evaluators:`, else `rlt/evaluators/<name>.{sh,md}` of the project (then `~/.rlt/evaluators/`) | it doesn't parse, or a name resolves to nothing | — |

What is available where: what the workflow `reads` from outside, then what each atom writes (an atom without `writes` may write anything, so after
it everything is; `defaults.reads`/`writes` stand in for an atom's own). After a `when` only what both branches write (no
`otherwise`: nothing), after a `choice` what every try writes; the body of an `until`, an `each` or an `attempt` counts as run;
inside a `par` a branch sees only what was there before the `par`, after it what every branch wrote. An atom without
`reads` has nothing to check. Globs compare as path sets (`src` covers `src/a.rs`; `*`, `?`, `**`; a `{{ name }}` is a
`*`), conservatively: "inside" and "apart" only when certain, a glob with `[…]` or `{…}` never. A gate's decisions file
is written by a human, so the workflow lists it under its `reads` (`examples/mixed-agents.yaml`).

Where the conditions are checked here: an atom's `precondition`, `postcondition` and `invariant`, and every combinator's
condition (`until`, `when`, `keep_if`); a `when` that is a command is not an expression and is left to run time. The run's
goal, `abort_if`, `notify_if` and `invariant` are checked with the startup checks. A term built in Rust is checked by the
same function.

- **`rlt schema workflow`** prints the JSON Schema (draft 2020-12) of a workflow file. It is generated from
  the very types rlt parses into, so it cannot drift: every `deny_unknown_fields` struct is `additionalProperties: false`,
  and `$comment` names the rlt version that produced it. Point an editor's YAML language server at it, or validate a
  generated file before handing it to rlt. The schema checks structure and types; `rlt check` additionally checks what only
  rlt can know (evaluator files exist, the agents and tiers are available on this host).

## Roles

A **role** is an agent, a model and an effort, chosen once and named by the atoms. `roles:` is optional: without it the
roles are the agents installed here — `worker` and `ruler` the first of claude, codex and copilot on `PATH`, `critic` the
next one (none when only one is). In Rust it is `Relentless::roles(..)`, and an agent atom picks one with `.role(name)`.
`roles:` holds them inline:

```yaml
roles:
  worker:     { agent: "claude", model: "claude-opus-4-8[1m]", effort: "high" }
  reconsider: { agent: "codex" }                                  # (example) a step-back on a different vendor
  ruler:      { agent: "claude", model: "claude-haiku-4-5-20251001" }   # a cheap model grades
```

or reads them from a YAML file in the project, whose top-level keys are roles (other keys are left alone), so one
workflow file runs with the agents each machine or account has:

```yaml
roles: { file: roles.yaml, names: [worker, critic] }
```

| key | default | notes |
|---|---|---|
| `agent` | required | `claude` · `codex` · `copilot`, or an agent of [`agents:`](#other-agents-agents-and-the-presets). |
| `model` | none | none ⇒ the agent's own default. **Codex: omit** (naming one is a hard 400). **Copilot: `auto`.** |
| `effort` | none | `low\|medium\|high\|xhigh\|max`, validated against the role's backend. none ⇒ the backend's default; `""` ⇒ pass no effort flag. Codex clamps `max`→`high`. |

`file` is the roles file's path in the project and `names` the roles it must have (default: `worker` and `critic`; a
run that takes its `ruler` from the file lists it too); a file's roles are only those `names` lists. A missing role, an
unknown agent or effort, or an agent that isn't installed is an error.

**Which roles a workflow uses.**

- **`worker`** does an agent atom's work (and an exam's): the role of every agent atom whose body names none; `role: <name>`
  in an atom picks another (a different vendor is the strongest perspective diversity: grunt work on a cheap model, the
  step-back on a strong one), and an atom's `worker` key chooses another agent, model or effort ([Settings](#settings)).
- **`critic`** reviews an agent atom's work (and grades an exam); an atom's `critic` key chooses another.
- **`ruler`** runs every **rubric** evaluator and the summarizer.

**The ruler is run-level and immutable.** No atom changes it, because a grader that moves makes evaluations incomparable
across cycles. It need not be the worker's agent: a Codex worker with a Claude ruler is valid. If the ruler is
rate-limited or unreachable, the run **parks in backoff and merges nothing** — it never fails over to another agent (that
would move the ruler) and never fabricates an evaluation. A Rust driver sets it with `Relentless::evaluator_agent` /
`Relentless::evaluator_model`.

### Choosing an agent

A role's `agent:` picks which coding agent runs. They are **not interchangeable**, and a file that asks for something an
agent can't do is **refused at startup** — checked for **every** role the run uses. The full matrix is in the guide under
[Choosing an agent](GUIDE.md#choosing-an-agent).

#### Other agents: `agents:` and the presets

An agent CLI of your own goes under `agents:` (a [run setting](#run-settings)) and is then a role's
`agent:` like the shipped ones: `command` (the argv; `{brief_file}`, `{brief}`, `{workdir}`, `{model}`, `{session}` are filled in),
`output: text | json_lines`, `fields` (where `json_lines` hold text, tokens, cost, session), `capabilities`
(`resume`, `usage`, `cost`), `rate_limit_pattern`, `preflight` (without one the agent is usable when its program runs; with one it must succeed), `check_flags` (the doctor checks the command's `--flags` against the CLI's `--help`), `unconfinable` (refuses `isolation: sandbox | container`), `env`, `experimental`. `fields` also reads `input`, `cache_write`, `cache_read`, `model` and `cost` (with `cost_adds` for a per-step cost); what a stream does not report stays unknown. It claims only what it is told, it
is never the ruler, and `worker_args` follow its command. `gemini`, `opencode`, `qwen` and `pi` are shipped as
**experimental presets** of it (flags from each CLI's `--help`, streams partly synthetic), each run says so, and an
`agents:` entry of the same name replaces one. See [BACKENDS.md](BACKENDS.md#command-agents-and-the-experimental-presets).

#### Agent-specific rules

| | rule |
|---|---|
| `model:` | **Codex: omit it** (naming a model you aren't entitled to is a hard 400). **Copilot: `auto`.** Applies to every role, the `ruler` too. |
| `effort:` | Levels `low<medium<high<xhigh<max`, per role (unset ⇒ the backend's default). **Defaults: Claude `max`, Codex `high`, Copilot none** — so the two you'd pick for a hard task are *already at their ceiling* without setting anything. Claude's `max` is the highest reachable **headlessly**: the top `ultracode` tier is interactive-only (not a valid `-p` value), so a worker can't select it — `max` is the ceiling. **Codex** clamps `xhigh`/`max`→`high` (it has no level above `high`). **Copilot** cannot combine `effort:` with `model: auto` (its default) — rlt refuses the pair; name a concrete model to use an effort. |
| `limits.cost` / `over_cost` | **Claude only.** Codex reports no dollars; Copilot bills in AI Credits. **Checked per atom** — even one atom on a Codex role makes a `limits.cost` guard uncoverable, so rlt refuses it. Use `limits.tokens`; Copilot can self-cap with `worker_args: ["--max-ai-credits", "50"]`. |

#### The operator's environment: model stand-ins and Codex's provider

Three variables of the environment rlt runs in change its agent calls, whichever atom or evaluator makes it, so
switching between environments (a subscription, a cloud provider, another account) changes no config file:

| variable | effect |
|---|---|
| `RLT_MODELS` | Model stand-ins, `<model>=<stand-in>` comma-separated: a session, evaluator or summary that names `<model>` calls `<stand-in>`. E.g. `claude-fable-5-1=claude-opus-5-5` where the provider has no Fable. |
| `RLT_CODEX_CONFIG` | Codex `-c` overrides, one `key=value` per line, on every Codex session and one-shot, e.g. `model_provider="amazon-bedrock-runtime"` and `model="global.openai.gpt-6-luna"`. A Codex evaluator reads no config file (`--ignore-user-config`), so its provider can only come from here. |
| `RLT_CLAUDE_MCP_CONFIG` | Claude Code's `--mcp-config` (a file, or its JSON) for every Claude worker that runs without the user's settings (`user_settings: false`, the default): such a worker loads none of the user's MCP servers, so this is how it gets one, e.g. a web search where the provider has none. |
| `RLT_CLAUDE_SETTINGS` | Claude Code's `--settings` (a file, or its JSON) for every Claude worker that runs without the user's settings: such a worker loads none of the user's hooks, so this is how it gets one, e.g. a hook that shortens its shell commands' output. |

Claude Code takes its provider from its own variables (`CLAUDE_CODE_USE_BEDROCK`, `AWS_PROFILE`, …), which
every agent rlt starts inherits.

A worker that runs without the user's settings (`user_settings: false`, the default, and
`Relentless::user_settings(false)`) does not read the `env` block of the user-scope settings file either, so a gateway
or a telemetry switch set only there is missing. `user_env: true` in a workflow file (or a list of key names;
`Relentless::user_env(..)` in a driver) passes that block's string keys to every Claude worker and one-shot call, and no
plugin, hook or MCP server of the file; a variable of rlt's own environment wins, `RLT_*` keys are never taken, and only
key names are ever logged ([`user_env`](#user_env)). Codex and Copilot take nothing from it yet.

**A Codex provider of your own** (an OpenAI-compatible gateway) that `~/.codex/config.toml` defines reaches
your Codex workers but **not your Codex evaluators**: an evaluator reads no config file, and calls the default OpenAI
endpoint instead. Carry the provider in `RLT_CODEX_CONFIG`, the same keys as in the file, one per line:

```sh
export RLT_CODEX_CONFIG='model_provider="gw"
model_providers.gw.name="gateway"
model_providers.gw.base_url="https://gateway.example.com/v1"
model_providers.gw.env_key="GATEWAY_API_KEY"
model_providers.gw.wire_api="responses"'
```

`rlt doctor` warns when your Codex config sets a `model_provider` that `RLT_CODEX_CONFIG` doesn't carry.

## Evaluator declarations

`evaluators:` is a map of evaluator NAME → its declaration, the same in every file. A declaration configures a
evaluator (a timeout, observe-only, an inline evaluator) or **declares** one that is not a file: a shell `command:`, a
`template:` check, a `metric:` or `score:` over swe-metrics.

- A declared evaluator is named like any other (the top-level `until`, `invariant.conditions`, `invariant.ratchet`, `groups`, an entry's `until:`,
  a comparison), runs from `rlt evaluate <file> <name>`, and is listed by `rlt check`. Only evaluators that need it appear here; one
  found by name on disk ([Evaluators resolved by name](#evaluators-resolved-by-name)) may be listed for its options alone.
- A postcondition names a declaration by its name (or `{ evaluator: <name>, … }`), a hooks entry as
  `{ evaluator: <name> }`, next to plain commands (`postcondition: [scripts/check.sh, tests]`, in a hooks file
  `after: [{ evaluator: parse }]`). `rlt check` refuses
  an `evaluator:` naming no declaration and a declaration of no kind. `observe`, `inline` and `yield_after` go on the check
  that names the evaluator ([What every run needs](#what-every-run-needs)).

| key | default | notes |
|---|---|---|
| `timeout` | `evaluator.timeout` | seconds, for this evaluator alone. For a metric/score evaluator it bounds the shared measurement it runs. |
| `command` | none | declares a **command evaluator**: a shell command run in the project, met when it exits 0 ([below](#command-evaluators--command)); `path:` entries go in front of `PATH`. |
| `template` | none | declares a **template evaluator** ([below](#template-evaluators--template)). |
| `metric` | none | declares a **metric evaluator** — one number of the swe-metrics report ([below](#evaluators-built-on-swe-metrics--metric-and-score)). |
| `score` | none | declares a **score evaluator** — swe-metrics' quality score ([below](#evaluators-built-on-swe-metrics--metric-and-score)). |
| `max` / `min` | none | the threshold of a metric or score evaluator: met when the value is at most `max` / at least `min`. |
| `observe` | `false` | **observe-only**: the evaluator runs and is recorded, but never decides ([below](#observe-only-evaluators--observe)). |
| `yield_after` | none | the evaluator decides its atom for its first `n` unmet evaluations, then gives way ([below](#evaluators-that-yield--yield_after)). |
| `inline` | none | **inline evaluator**: the evaluator also runs when the worker tries to stop; `true`, or `{ max_blocks: n }` ([below](#inline-evaluators--inline)). |

```yaml
evaluators:
  load_ok:   { timeout: 2700 }   # 45 minutes of synthetic load
  e2e:       { timeout: 1200 }
```

A timeout is not flow and not attempting: an evaluator slower than the run's `evaluator.timeout` simply **dies** without it.

⚠ It does not make an expensive evaluator cheap — every run-set evaluator runs after every agent
session, so a 45-minute evaluator costs 45 minutes per session. Short-circuiting an expensive evaluator behind
cheap ones is control flow, a Rust program's (`tests.met()? && load.met()?`); see
`examples/workflow.yaml`, which spells out that trade in full.

### Observe-only evaluators — `observe:`

A new evaluator is a guess: it may flag work that is fine (a false positive), and enforced from the first day it blocks good work
and sends the agent after a problem that isn't one. `observe: true` runs it, records it, and never lets it decide:

```yaml
evaluators:
  complexity: { observe: true }       # rlt/evaluators/complexity.sh; named in the `until` like any other
workflow:
  until: "tests AND complexity"
  seq: [worker]
```

An observed evaluator's evaluation reads **met** (and vacuous: it moves nothing at the attempt, no improvement and no regression), so
the top-level `until`, `abort_if`, groups, the attempt and the regression rule behave as if it were not there. What it really said is kept: the
evaluation says `observed only, NOT met: <its reason>`, the ledger rows (`evaluations.jsonl`, `calls.jsonl`) carry
`"observed": true|false`, and an evaluator that would have blocked says so in the log (`observed only: `complexity` would have
blocked`). Read the ledger after a few runs: how often it would have blocked, and whether the work it flagged was in fact bad.
Then remove `observe` and it is enforced. **`rlt observed`** does the counting: per observe-only evaluator, how often it was asked and
how often it would have blocked (`--json` for a program), with its latest reason. An evaluator that failed to run is observed too: it shows as `could not run`, and halts
nothing. In a Rust driver: `Evaluator::script(..).observe()`; in a workflow file, on a check: `{ run: x.sh, observe: true }` or
`{ evaluator: tests, observe: true }`.

`rlt check` refuses `observe` together with `inline` (an observe-only evaluator never blocks, an inline evaluator does) and on an invariant or a
ratchet (they need an evaluator that decides).

### Evaluators that yield — `yield_after:`

Some attempts cannot be met by any work: a threshold the code can never reach, a scanner that flags what only the client can change.
Enforced for ever, such an evaluator would halt the run or send the worker round and round. `yield_after: n` bounds it: the
evaluator **decides its atom for its first `n` unmet evaluations** (the worker repairs after each), and **gives way as soon as one repeats
the one before** (a repair that changed nothing) or the `n`th has passed. From then on its evaluation reads like an observe-only one:
met and vacuous, with what it really said (`yielded after 3, NOT met: …` or `yielded at the same failure, NOT met: …`), and the
ledger rows carry `"observed": false`. It stays out of the way for the rest of that atom's run. An evaluator that could not run counts as unmet.

```yaml
evaluators:
  complexity: { yield_after: 3 }
```

In a workflow file the shortfall is not lost: when an atom's run ends, the reason of a yield goes to the run's open points (`run.open_points`,
the next gate's humans read them) under the atom and the evaluator, and a later met evaluation of that evaluator removes it:

```yaml
evaluators: [{ run: evaluators/client_gates.py, yield_after: 3 }]    # an agent atom's check
```

In a Rust driver: `Evaluator::script(..).yield_after(3)`; `Evaluator::yield_after` on the struct holds `pending()`, the reason of the latest yield.
`rlt observed` counts yielded evaluations beside the observed ones. `rlt check` refuses `yield_after: 0`, `yield_after` together with `observe`
(an observe-only evaluator never decides) and `yield_after` on an exam atom's checks (an exam has no open points of its own). It combines
with `inline`: the inline evaluator nudges inside the session, the yield ends the insisting at the attempt.

### Inline evaluators — `inline:`

The attempt is the contract: after a session, rlt runs the evaluators itself and keeps the work only when they are met. An **inline
evaluator** adds a nudge before that. When the agent tries to stop, Claude Code's Stop hook runs the inline evaluators; one that is not
met **blocks the stop once**, with its reason, and the agent goes on **in the same session**, its context intact, instead of ending
a session the attempt would roll back.

```yaml
evaluators:
  tests: { inline: true }                   # at most 3 blocks a session
  docs: { inline: { max_blocks: 1 } }
workflow:
  until: "tests AND docs"
  seq: [worker]
```

- **An inline evaluator is not the contract.** An inline evaluator runs at the attempt too (name it in the top-level `until` or `invariants`); after
  `max_blocks` blocks the agent may stop, and the attempt decides. An evaluator that is only inline (no condition names it) is
  advisory: the attempt never runs it and nothing holds the work to it. `rlt check` warns.
- **Which evaluators.** A script, a command, a rubric (an agent grades it: the agent and model the evaluator has of its own — a Rust driver's, an atom's critic —
  else the run's ruler), a metric
  or a score. The hook runs it as the attempt would, so what it needs (swe-metrics for a metric, the ruler's login for a rubric) must
  be there. A native evaluator, a closure of the driver's own binary, cannot travel to the hook; `rlt check` refuses it. There is no
  "cheap" limit: you decide what is worth running at every stop, and `timeout:` bounds it. A rubric inline evaluator's ruler calls are
  recorded by the hook and counted against the run's ceilings after the session, like a rubric evaluator at the attempt.
- **What it sees.** The work as the agent left it at the stop: not yet committed (rlt commits after the session). The hook marks new
  files with `git add --intent-to-add`, so a rubric's `diff` input and a metric's `changed` scope see them; nothing is committed.
- **Which agents.** Claude Code only (its Stop hook). Another agent runs without its inline evaluators, and `rlt check` and the log say so.
  In a **container** atom the hook is the image's own `rlt` on `PATH` (the reference images have it, `rlt images build`), and what
  it runs (scripts, swe-metrics) runs in that image.
- **How.** rlt writes a spec and a settings file under `rlt/private/inline/s<N>/` (the worker can read, not change them, under
  `sandbox`) and passes `--settings` to the session; the hook is `rlt inline-hook --spec <file>`. An evaluator that could not run blocks
  nothing. The blocks a session made are counted in `rlt/state/inline/s<N>.json`, and the log says
  `the inline evaluator sent the worker back to work: tests ×1`. With `RLT_CLAUDE_SETTINGS` set, its hooks are kept.
- **Rust and workflow files.** In Rust, `evaluator("tests").inline()` (`.max_blocks(n)` sets the limit), declared to the run; on a check in a file:
  `{ run: x.sh, inline: true }` or `{ evaluator: tests, inline: { max_blocks: 2 } }`.

### Command evaluators — `command:`

An evaluator DECLARED with a `command:` is a shell command run in the project, met when it exits 0: no wrapper script to write.

```yaml
evaluators:
  tests: { command: "pytest -q -p no:cacheprovider", path: [.venv/bin] }
  lint:  { command: "ruff check scripts tests", path: [.venv/bin], timeout: 600 }
```

The rationale is the last four non-blank lines of the command's combined output, at most 400 characters (`exit code N` for a
command that printed nothing); the last 40 lines go to the evaluator's log. `path:` entries (relative to the project, or
absolute) go in front of `PATH`; `timeout:` is the evaluator's time limit. It runs as a script evaluator does, with the same
confinement. A command evaluator has no `max:`/`min:` and is not a `metric:` or `score:` evaluator. The same declarations work in a
workflow file's `evaluators:`.

### Template evaluators — `template:`

```yaml
evaluators:
  report-form: { template: { doc: docs/report.md, from: templates/report.md } }   # `placeholder: <regex>` to change `<…>`
```

An evaluator declared with `template: { doc, from, placeholder? }` checks that a document was filled in from a template
(`doc` in the project, `from` in the workflow's folder, both with the file's names filled in). Met when the
document has the template's headings in the template's order (level and text; a placeholder in a heading matches any
text), no section is empty (a parent holding subsections isn't), and nothing of the template is left: its placeholders
(`<…>` outside code, or the declaration's `placeholder` pattern; only those the template has), an HTML comment, a
`> Instruction:` line or a blockquote line the template has. The rationale names the first three problems with their line.

### Evaluators built on swe-metrics — `metric:` and `score:`

[swe-metrics](https://github.com/ssenge/swe-metrics) is a separate, stateless measuring tool: it
turns a file, directory or repository into a JSON report of metrics (complexity, duplication,
vulnerabilities, secrets, IaC findings, documentation, …), tool-tagged, with the tools' SARIF as
details, and it never verifies them. rlt does the verifying. An evaluator DECLARED in `evaluators:` reads the
report — no script to write, parse or keep consistent across projects:

```yaml
evaluators:
  cc_p95: { metric: { id: "complexity.cyclomatic", stat: "p95", tool: "lizard" }, max: 10 }
  dup_pct: { metric: { id: "duplication.percent" }, max: 3 }
  vulns: { metric: { id: "dependencies.vulnerabilities", labels: { severity: ["critical", "high"] } }, max: 0 }
  cog_new: { metric: { id: "complexity.cognitive", stat: "p95", combine: "strictest", scope: "changed" }, max: 15 }
  quality: { score: { definition: "swe-default", version: "2" }, min: 80 }       # or definition: "scoring.py"
invariant:
  conditions: ["cog_new"]
  ratchet:
    cc_p95: { tolerance: 0.5 }       # no direction needed: the evaluator states it (see below)
    quality: {}
workflow:
  until: "quality AND vulns"
  seq: [worker]
```

A declared evaluator is referenced by its NAME like any other (the top-level `until`, `invariants`, `ratchet`,
`groups`, `until:`, a comparison), runs from `rlt evaluate <file> <name>`, and is listed by `rlt check`. A name may
not be declared here AND be an evaluator file the loop finds by name (refused at startup).

**`metric:` — the selector**

| key | | |
|---|---|---|
| `id` | required | the metric ID, `family.name` (`complexity.cyclomatic`). `swe-metrics schema report` / its README list them. |
| `tool` | none | read this tool's value only (`lizard`). |
| `combine` | none | several tools report the metric: `strictest` (the value hardest to pass), `all` (every tool within the threshold) or `majority` (more than half). Without `tool`/`combine`, several tools is an **error** naming them. |
| `stat` | none | the statistic of a distribution metric: `count` `sum` `mean` `p50` `p95` `max`. Required for a distribution, refused for a single value. |
| `labels` | none | only rows with these labels; a value or a list of accepted values. The matching rows are **summed** (`severity: [critical, high]`). Without it, the unlabeled total. |
| `scope` | `target` | what is measured: `target` (the project), `changed` (only the files changed since the base branch — `--changed-since`, for "new code must be clean"), or a project-relative sub-path (a directory or file, measured as its own target). |

The evaluator's `value` is the selected number; `met` is the threshold (`max` and/or `min`, at least one
required). Only target-level rows count. A labeled count with no matching row but a present total is a
measured `0` (swe-metrics writes label rows only for labels that occurred). These rules are the ones
swe-metrics' own score uses, so a metric evaluator and a score read the report the same way.

**One measurement per session.** Every metric and score evaluator of a session shares ONE `swe-metrics
measure` of the session's tree — five metric evaluators cost one measurement, not five. The measurement is
keyed on the tree (HEAD, the diff against it, untracked files) and on its scope, so each scope
(`target`, `changed`, a sub-path) is measured once; the evaluators of one scope pass one `--only` set (the
union of their families; every family when a score evaluator is in the run). The report and the tools'
details land in the session's evaluator scratch, and each evaluation cites the report plus the SARIF of its
metric's family as **evidence** — kept under `rlt/private/evidence/` like any evaluator's.

**Fail closed.** A value that is not there is an **error** carrying the report's reason — never met:
the metric's analyzer was skipped (`trivy skipped: no applicable files`) or failed (`jscpd failed:
jscpd is not installed`), or nothing reported the metric. One more rule, because the report does not
say which analyzer measures which metric: when an evaluator names no `tool`, ANY failed analyzer of the
metric's family errors the evaluator (it may be the one whose value is missing) — name the `tool:` to rely
on that tool alone.

**`scope: changed` with no changed code is vacuously met.** "New code must be clean" with no new code
is not a measurement failure. When the session (or the baseline pass) changed no file the metric's
analyzer applies to — nothing changed at all (`subject.files: 0`), or only files no analyzer of the
family takes (a docs-only session: each one skipped with exactly swe-metrics' `no applicable files`) —
the evaluation is `met: true` with no `value`, `"vacuous": true`, and the rationale `no changed files in
scope for lizard`. A vacuous pass **moves nothing at the attempt**: it is no improvement (unmet → vacuous
met does not satisfy `merge_requires_improvement`), no regression, and not a reading the next session
is compared against. Fail closed stays for everything else in the changed scope: a failed analyzer, a
missing tool, a skip for any other reason (a missing prerequisite), an analyzer that ran on changed
files but reported no value. (swe-metrics has no skip reason CODE, so the docs-only case matches its
reason text exactly; were it ever reworded, the evaluator would error again — closed, never open.) A
ratchet on a `scope: changed` evaluator is refused: it would compare different files every session.

**`score:` — swe-metrics' quality score.** `swe-metrics score` (0–100) of the session's shared report,
by `definition` — `swe-default` (shipped with swe-metrics), a `.py` file (relative to the workflow
file's folder, or absolute — keep it in the project and in `invariant.protected`, it is part of the grader) or `package.module:NAME`
— at `version`:

- **Against the incumbent.** rlt keeps the report of the last KEPT state — the incumbent — at
  `rlt/private/metrics/incumbent/<scope>.json`, next to the ratchet state: the baseline pass measures
  it, every kept attempt replaces it. Every session is scored with it as `--baseline`, so a metric that got
  worse costs points even when another improved. The baseline pass itself is scored without one.
- `value` is the score. A score **capped by a failed gate** (a secret found, a critical vulnerability)
  names the failed gates in the rationale: `score 40 (swe-default@2) misses ≥ 80; capped by failed
  gates: secrets.findings = 2 (max 0, caps at 40)`.
- **`scope`** (optional, `target` by default): a project-relative sub-path scores that path alone, measured as
  its own target and compared with its own incumbent — `score: { definition: swe-default, version: "2",
  scope: work }`. `changed` is refused: the incumbent would be other files.
- **`reports`** (optional): a script (relative to the workflow file's folder, or absolute) that writes the build's reports —
  tests, coverage, mutation, compiled classes — which swe-metrics reads but never produces. rlt runs it before
  the measurement, like an evaluator, with a fresh folder in the evaluator scratch as its argument; its last line names
  the reports, `{"jacoco": "path", "junit": ["path", …]}` (a kind of `swe-metrics measure --report`; a relative
  path is the project's). A failed script, a named report that isn't there or none named leaves the score
  unmet. The measurement with reports is its own, with its own incumbent. Not under `container` isolation.
- A **missed** score names its costliest parts — `most points lost: complexity.cognitive [p95] = 12 (good 5,
  bad 15), …` — the (at most three) components that cost the most points, worst first.
- **Comparability.** A score names its definition and version; one that differs from the configured
  ones is **refused** — at startup (rlt scores an empty report to ask) and on every run. A changed
  `definition`/`version` **resets the ratchet reference** on `--resume` (scores of two definitions are
  not comparable): the reference becomes what the resumed run's baseline pass measured.
- A **`null` score** (incomplete — a required part unavailable, a tool missing) is an **error** with the
  score's notes, never met.

**The ratchet.** A metric or score evaluator works with the [ratchet](#the-ratchet--numeric-no-regression)
unchanged, and may leave out `direction:` — the evaluator states its own: a score is higher-is-better; a
metric evaluator's threshold says it (`max:` ⇒ `down`, `min:` ⇒ `up`), and the report's `direction` for
the metric is checked against it on every run — a ratchet that would hold a `lower_better` metric
`up` makes the evaluator **error**, never ratchet silently the wrong way. A metric evaluator with both `max`
and `min` must state the direction. With `combine: all`, tools that moved in **different directions**
since the incumbent (one better, one worse) are **no improvement** for the ratchet — the evaluation is
`mixed`, which `merge_requires_improvement` does not count, even if the reported value got better.

**Optional dependency.** rlt works without swe-metrics. A loop that declares a metric or score
evaluator in its run-set is **refused at startup** (`rlt run`, `rlt check`) when `swe-metrics` is missing
**where it will run**, when its report (or score) schema is not the one this rlt reads
(`swe-metrics/report/v1`, `swe-metrics/score/v1`), or when a score's definition/version differs from
the configured one. Where it runs is the run's evaluator tier: on a `none` or `sandbox` run, the host's
`PATH` (refused at `evaluators.<first>`); on a `container` run, **`evaluator.image`** — rlt asks the image, in
short probe containers (no network, the project read-only, as the project owner), and refuses at the
key that chose the image (`evaluator.image`, else `defaults.image`); the host then need not have
swe-metrics at all. `rlt doctor --json` lists it under `container_images[].clis`.

**Confinement.** swe-metrics runs as a script evaluator does — from the project root, stdin closed, the
`RLT_*` env — in the run's strongest tier:

- **`sandbox`**: in the OS jail with the project read-only, `TMPDIR` in the evaluator scratch. Unlike a
  script evaluator its `XDG_CACHE_HOME` is not redirected — its tools keep machine-wide caches there
  (trivy's vulnerability database); that cache must already exist, because the jail does not let the
  tool write it.
- **`container`**: in `evaluator.image` (reference image: [`docker/swe-metrics`](#the-swe-metrics-evaluators-image)),
  like every evaluator of a container run — the project read-only, the context dirs at `/context/<as>`,
  `pass_env`, the run's network policy, as the project owner. It writes only the session's evaluator
  scratch (`rlt/private/container/evaluator/scratch-<n>/`: the report, the details, the score) and a
  **fresh** `HOME` per call (`rlt/private/container/home/metrics-*`); `TMPDIR` is the container's own
  `/tmp`, and no cache survives the call (`PYTHONDONTWRITEBYTECODE=1`) — swe-metrics runs the measured
  project's own tool configs, so nothing one session's measurement can write may reach the next one's.
  The incumbent's report is read where it is kept (`rlt/private/metrics/incumbent/`, inside the
  read-only project); a scoring definition file outside the project is mounted read-only.
  `rlt evaluate` and `rlt plan` measure in `evaluator.image` too on a container run.
- **trivy's vulnerability database under `container`** is the **host's**, mounted read-only:
  `$TRIVY_CACHE_DIR`, else trivy's default (`~/Library/Caches/trivy` on macOS, `$XDG_CACHE_HOME/trivy`
  or `~/.cache/trivy` elsewhere), with updates off (`TRIVY_SKIP_DB_UPDATE`, `TRIVY_SKIP_JAVA_DB_UPDATE`).
  The container downloads nothing, so an allow-list needs no entry for it. Seed and refresh it on the
  host — `trivy image --download-db-only`, or with the image itself:
  `docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp -v ~/.cache/trivy:/c rlt-swe-metrics trivy
  --cache-dir /c image --download-db-only` (use your platform's path; the directory must exist). Without one, startup warns, and every `dependencies.*` value — and a
  score's vulnerability gate — **fails closed** (`trivy failed: … --skip-db-update cannot be specified
  on the first run`). Keep it where the engine can see it (colima: under your home). Why not a cache
  of rlt's own: per project it is ~1.5 GB downloaded per project; shared and writable, one project's
  measurement could rewrite the database another project's vulnerability gate trusts.

**Shape refusals at startup**, each at its key: `metric:` and `score:` together; no threshold;
`max < min`; a malformed `id`; `tool:` with `combine:`; an empty label; a `scope:` that is a glob
(swe-metrics' statistics are per measured target — name the directory) or leaves the project; a missing
definition file; an empty `version`; `max:`/`min:` on an entry that declares no evaluator.

## Run settings

Keys at the top level of the file:

| key | default | meaning |
|---|---|---|
| `memory: { enabled }` | `true` | working memory between sessions (rlt's `STATE.md`, the wiki, the memory log, the summary). It also takes `max_kb` and `inject_kb` ([State and memory](#state-and-memory)). |
| `min_free_disk` | `10GB` | the least free disk the run needs (a size, a share like `5%`, or `false`), checked before each worker session and each round of evaluators; below it the run stops (exit 7) and `--resume` goes on |
| `agents` | none | agent CLIs of your own, named by a role's `agent:` ([Other agents](#other-agents-agents-and-the-presets)) |
| `evaluator: { timeout }` | `300` | an evaluator's time limit in seconds, enforced for **every** evaluator (script and LLM) with a process-group kill; `evaluators.<name>.timeout` overrides it for one |
| `user_settings` | `false` | the operator's own plugins, hooks and MCP servers in the workers' sessions. Off, Claude workers start with `--setting-sources project,local` and never read the user-scope settings file |
| `user_env` | `false` | the `env` block of that file, without the rest of it: `false` (nothing), `true` (every key) or a list of key names ([below](#user_env)) |
| `preflight` | `false` | one tiny call with the worker's agent and model before the first atom ([below](#the-preflight)); `true` turns it on |
| `invariant.no_regression` | `true` | roll back work that makes a met evaluator unmet; `false` records the regression and keeps the work (annotate) |

`evaluator:` takes two more keys:

| key | default | notes |
|---|---|---|
| `evidence_max_mb` | `100` | the most evaluator evidence (MiB) one run copies into `rlt/private/evidence/` ([Evidence](#evidence--what-rlt-keeps)). A disk bound, not a run limit: a file that does not fit is skipped and recorded, and the run goes on. |
| `image` | see notes | the image EVERY evaluator runs in when an atom of the run is `isolation: container` ([the container tier](#the-container-tier-runs-the-agent)). Default: `defaults.image`, else the one image the container atoms share; several different ones with neither key set is refused. |

A Rust driver sets the timeout with `Relentless::evaluator_timeout`.

### `user_env`

The user-scope settings file (`$CLAUDE_CONFIG_DIR/settings.json` when that variable is set, else
`~/.claude/settings.json`) holds an `env` object: a model gateway's base URL and token, telemetry and cache switches. A worker
without the user's settings never reads it, and on a host where the gateway is set only there every session fails with
"Invalid API key". `user_env` copies the keys it names (string values only) into the environment of every Claude worker and
one-shot call (evaluators, summaries), and nothing else of the file. A variable rlt's own environment already has wins over the
file (the operator's shell overrides it), the keys rlt manages itself (`RLT_*`) are never taken, and a list naming a key the
file lacks takes nothing for it. A missing file, or one without an `env` block, is nothing and no error. Only key names are
ever logged or recorded, never values. Codex and Copilot workers take nothing from it for now.

### The preflight

With `preflight: true`, before the first atom of a fresh or re-entered run (not for `--resume`, `rlt check`, `rlt show` or a scenario's
scripted agents), rlt makes one call, "Reply with the single word ok.", with the worker's agent, model, setting sources and
environment, exactly as a worker's session starts. (Not an evaluator's one-shot: an evaluator loads the operator's settings, so
it would pass where the worker fails.) If it fails, the run stops with the exit code of any fatal error before an atom
starts, naming the agent's error text (its first lines). When that text is an authentication error ("Invalid API key",
401, "authentication") and the operator's settings `env` holds `ANTHROPIC_*` keys the run does not pass, it adds the hint
that names them and the `user_env` setting that passes them. A rate limit counts as an answer. A call that passes is one
entry (kind `preflight`) of the run record.

**What the run reports.** `rlt/private/report.json` (schema 3) has a `session` object, recorded when the run starts:
`{ rlt_version, setting_sources: "project,local" | "all", user_env: [key names] }`, and `rlt/private/run.log` a line with the
same. Names only.

## Where files are found

- **The folder of its name**, with no fallback: a workflow `x.yaml` (or `x.rs`) finds its prompts (`dirs.prompts`), rubrics
  (`dirs.reviews`), evaluators, scripts (a command whose first word has a `/`), modules, hooks files, a template's `from`,
  the standing texts and its brand file in `x/` beside it (`examples/hello.yaml` → `examples/hello/`). An evaluator NAME not
  found there is the project's (`rlt/evaluators/<name>`), then `~/.rlt/evaluators/`, the standard library rlt installs from
  its binary ([Evaluators resolved by name](#evaluators-resolved-by-name)). A file inside the project's `rlt/` —
  `rlt/loop.yaml`, which `rlt init` writes — has `rlt/loop/` as its folder, so its evaluators come from `rlt/evaluators/`.
- **What the run works on** is in the project: the roles file, the `settings.project` overlay, an `each`'s `file`, a
  gate's `doc`.
- **Runtime state** stays in the project, wherever the file is: `<project>/rlt/state/` (the worker's) and
  `<project>/rlt/private/` (rlt's) — [State and memory](#state-and-memory).

## A goal over named atoms

A term with a top-level `until` is one job, repeated until verified: named agent atoms (`atoms:`), and the term that laps
over them until its `until`, the run's goal, holds (exit **0**) or `abort_if` fires (exit **3**), with the evaluators that
decide. Every session runs on a branch of its own and is attempted before it merges. `rlt init` writes a starter
`rlt/loop.yaml`; `rlt run rlt/loop.yaml` runs it from the project root. Every key below applies to any term. An omitted
key takes its default:

```yaml
roles:
  worker: { agent: "claude", model: "claude-opus-4-8[1m]", effort: "high" }
  reconsider: { agent: "codex" }
  ruler: { agent: "claude", model: "claude-haiku-4-5-20251001" }          # rubric evaluators + the summarizer

# Inherited by EVERY agent atom; an atom may override any of these.
defaults:
  worker_args: []                  # extra flags passed VERBATIM to the worker (the sandbox constraint)
  state: "state/STATE.md"          # the forward-advice file under rlt/ (gitignored)
  isolation: none                  # none (default) | sandbox | container — the blast-radius jail
  image: "rlt-claude"              # the image an `isolation: container` atom runs IN (agent CLI inside)

# The evaluators' run settings: no atom changes them.
evaluator:
  timeout: 300                     # seconds — EVERY evaluator, script and LLM alike
  image: "rlt-claude"              # the evaluators' image when an atom is `container` (default: defaults.image)

# Per-evaluator config: a timeout override, or an evaluator DECLARED here instead of as a file — a command, or a metric or
# score evaluator over swe-metrics (optional; needs `swe-metrics` on PATH only when one is declared).
evaluators:
  load_ok: { timeout: 2700 }
  cc_p95: { metric: { id: "complexity.cyclomatic", stat: "p95", tool: "lizard" }, max: 10 }
  quality: { score: { definition: "swe-default", version: "2" }, min: 80 }

# The named atoms. NAME → a body of OVERRIDES over `defaults:`. The name is your own label.
atoms:
  worker: {}                       # pure defaults, on the role `worker`
  reconsider:                      # (example) a stall-triggered step-back on a different vendor
    role: reconsider
    role_prompt: "Step back — assume the current approach is wrong."   # ROLE framing above prompt:
    prompt: "Name 2-3 different approaches, pick one, record the rejected ones + why."
    stage_only: true

# What must keep holding over the run.
invariant:
  conditions: ["no_regression"]    # evaluator names that must STAY met
  ratchet:                         # NUMERIC no-regression: a value may not get worse than at the
    cc_p95: { direction: "down", tolerance: 0.5 }                  # last kept attempt (± tolerance)
    mutation: { direction: "up", tolerance: 1.0, baseline: 71.0 }   # seeded reference for session 1
  no_regression: true              # roll back a session that makes a met evaluator unmet (false = annotate)
  protected: ["tests/oracles/**"]  # PROTECTED paths: readable, never changed — on EVERY tier (below)

# The run-level ceilings and conditions.
limits:                            # the run-level ceilings, unified. Each null/absent = unlimited.
  tokens: 5000000                  # output-token ceiling (worker AND evaluator spend) → over_budget
  cost:                            # dollar ceiling → over_cost. CLAUDE-ONLY (null = unlimited)
  sessions:                        # session cap → over_iterations (null = unlimited)
groups:                            # named evaluator lists the aggregates range over: count_met(static_quality) >= 2
  static_quality: ["sonar", "codescene", "lizard"]
merge_requires_improvement: false  # true ⇒ merge a session only if a goal or a ratchet IMPROVED
abort_if: "over_budget OR work_time >= 28800 OR any_regressed(invariants) OR any_evaluator_error OR consecutive_rollbacks >= 3 OR oscillating"
notify_if: "stuck >= 85"     # NON-TERMINAL twin of abort_if: ping a human, KEEP RUNNING.
                                   # STRICTER than whatever bounds the repeat below, deliberately —
                                   # see "Escalation is composition". (`stalled` ships; `stuck` you author.)
notify:                            # how that ping is delivered (also fires once on an abort_if halt)
  cmd: ["curl -s --max-time 10 -d {{reason}} ntfy.sh/my-topic"]     # FOREGROUND — always bound it
  cooldown_sessions: 3             # debounce: min sessions between two notify_if fires (0 = every cycle)

# THE TERM: lap over the entries until the Definition of Done holds.
workflow:
  until: "correct_result AND all_tests_pass AND coverage >= 80"
  seq:
    - { seq: [worker], until: "all_tests_pass", max: 4 }   # up to 4 sessions until the tests pass
    - reconsider

# ---- the rest of the top level (all optional) ----
heartbeat_secs: 30
watchdog: { idle_secs: 900, cpu_grace: 180 }
ratelimit_backoff_secs: 1800       # claude + codex; copilot cannot flag a rate-limit. Used when no reset time is reported
ratelimit_min_gap_secs: 60         # least time between a rate-limited attempt and the next (`rlt send wake` waits it out)
min_free_disk: 10GB                # the least free disk a run needs (`10GB`, `5%` or `false`); below it the run stops, exit 7
summary: { enabled: true, min_interval_secs: 300 }   # runs on the role `ruler`
memory: { enabled: true, max_kb: 64, inject_kb: 8 }
session_isolation: {}              # MANDATORY; keys: branch_prefix, base_branch, red_file
hooks: {}                          # on_start / on_session_start / on_session_end / on_stop / background
prompt_includes: []                # files prepended to every worker prompt
context:                           # READ-ONLY dirs from outside the project (needs sandbox/container)
  - { path: "~/kb/brain", as: "brain", mode: "ro" }
isolation_policy:                  # run-level confinement beyond the tier
  network: { allow: ["api.anthropic.com", "registry.npmjs.org"] }   # egress allow-list (default: open)
  pass_env: ["NPM_TOKEN"]          # env vars passed BY NAME into a container (agents' own keys need no listing)
  credentials: ["~/.config/gh"]    # host paths mounted READ-ONLY into the container's HOME
```

### `defaults` — inherited by every agent atom

| key | default | notes |
|---|---|---|
| `worker_args` | `[]` | extra flags passed **verbatim** to the worker CLI — the sandbox constraint. Inheritable so you set it once. |
| `state` | `state/STATE.md` | the forward-advice file (see [State](#state-and-memory)) — under `rlt/state/` (gitignored), resolved against the project's `rlt/`. |
| `role_prompt` | none | generic **role** framing composed *above* an atom's `prompt:`: a file (one word ending in `.md`) or the text ([Prompts](#prompts--a-file-or-the-text)). Inheritable; an atom may override it. |
| `isolation` | `none` | `none` \| `sandbox` \| `container` — blast-radius jail (below). Inheritable; an atom may override. |
| `image` | `alpine:3.20` | the image an `isolation: container` atom runs in — the atom's agent CLI runs inside it, so it must follow the [image contract](#the-container-tier-runs-the-agent) (reference images: `docker/claude`, `docker/codex`). Inert on every other tier. |
| `retry` | 3 tries | how a worker session that failed for no fault of the work is [tried again](#retries-and-timeouts): `{ attempts, backoff, on }`, or `false`. An atom may override. |
| `timeout` | none | the longest one try of a worker session may run (`45m`); the session is killed after it, and `retry` decides. An atom may override. |

### `atoms` — the named agent atoms

Each NAME maps to a body of overrides. **The keys of an agent atom's session** (every other key of an
[agent atom](#the-term) applies too; an unknown key is refused):

| key | default | notes |
|---|---|---|
| `role` | `worker` | the [role](#roles) the atom runs on: its agent, model and effort — a different **vendor** is the strongest perspective diversity; grunt work on a cheap model, the step-back on a strong one. |
| `worker_args` | `defaults.worker_args` | |
| `state` | `defaults.state` | |
| `role_prompt` | `defaults.role_prompt` | generic **role** framing composed **above** the atom's `prompt:` (e.g. `reconsider`'s "step back — assume the current approach is wrong"): a file or the text. Which agent runs is `role:`. |
| `prompt` | `<dirs.prompts>/<id>.md` when it exists | the atom's task, **ADDITIVE** to the composed prompt, never replacing it: a file (one word ending in `.md`) or the text ([below](#prompts--a-file-or-the-text)). |
| `retry` | `defaults.retry` | this atom's [retry policy](#retries-and-timeouts), or `false`. |
| `timeout` | `defaults.timeout` | the longest one try of this atom's worker session may run. |
| `stage_only` | `false` | `true` ⇒ its session stages its work: nothing is evaluated or kept after it, and the next attempt decides (below). |
| `isolation` | `defaults.isolation` | `none` \| `sandbox` \| `container` — the blast-radius jail for this atom (below). |
| `image` | `defaults.image` | the image this atom runs in under `isolation: container` (the [image contract](#the-container-tier-runs-the-agent)). |
| `readonly` | `[]` | project paths this atom may read but not write — **kernel only**: inert under `isolation: none` (rlt warns). No `defaults.readonly`. ([below](#protected-paths--invariantprotected-readonly-writable)) |
| `writable` | `[]` | paths subtracted from this atom's `readonly` (exact match). Never touches the protected paths. |
| `invariant.protected` | `[]` | MORE protected paths for this atom, **unioned** with the run's `invariant.protected`. Nothing subtracts from it. |

#### Prompts — a file or the text

ONE key each, `prompt` and `role_prompt`: a value that is **one word ending in `.md`** names a file (relative to the
workflow's folder, `x/` beside `x.yaml`, or absolute); anything else is the prompt's text (`"Update README.md"` has a space: text). A
prompt kept in its own file is reviewed and diffed as a document, and can be shared with other tooling:

```yaml
defaults:
  role_prompt: "roles/worker.md"          # relative to the workflow file's folder — or an absolute path
atoms:
  implement: { prompt: "prompts/implement.md" }
  review: { role_prompt: "roles/reviewer.md", prompt: "Review the last change." }
```

- **A file that cannot be read** is a startup error, located at its key; `rlt check` lists it.
- **Read at every session start.** The text is read when the session's brief is composed, so an edit
  applies from the next session — no restart. A file that has gone missing mid-run ends the run with
  an `error`: a brief without its task would send the worker off on the wrong work.
- **Hashed per session.** Each file read is recorded in `rlt/private/prompts.jsonl` — one row per
  session: `{session, step, files: [{key, path, sha256}], ts}` — so a run shows which version of a
  prompt each session was given. Inline prompts are in the workflow file itself and record nothing.
- The brief is **the same** as with the inline keys: the file's text is used exactly as an inline
  string would be.

In Rust the same value: `task("prompts/implement.md")` or `task("Implement the spec.")`, and
`.role_prompt("roles/tester.md")`.

**`stage_only` atoms stage.** Nothing was verified, so nothing merges; the work stays on the session
branch and the **next verified atom attempts the whole span** — pass ⇒ the span merges, a regression ⇒ the
whole span rolls back. A sequence of *only* `stage_only` atoms is refused at startup (nothing could
ever merge).

#### `isolation` — blast-radius jail (a DIFFERENT axis from session isolation)

Every worker runs the agent in auto mode (`--dangerously-skip-permissions` and equivalents), so by
default it can do anything YOU can — `rm -rf ~`, read `~/.ssh`, touch other repos. `isolation` bounds
that, **per atom**:

| tier | what the worker may do |
|---|---|
| `none` *(default)* | no confinement — full host access, today's behaviour. |
| `sandbox` | **write** = the project dir (+subfolders) **minus `rlt/private/`** + `$TMPDIR` + the agent's own state dir; **read** = everything; **network** = fully open unless [`isolation_policy.network`](#network-egress--isolation_policynetwork) narrows it. Kernel-enforced. Also confines this step's evaluators + hooks. |
| `container` | the worker — the agent CLI itself — runs **inside a container** (`docker run` / `podman run`) with the project dir bind-mounted: **write** = the project dir **minus `rlt/private/`** + a fresh `HOME` + the container's own tmp; **read** = only what is mounted; **network** = fully open unless [`isolation_policy.network`](#network-egress--isolation_policynetwork) narrows it. Its evaluators run in a container too. |

`sandbox` uses the OS jail — **`sandbox-exec` (Seatbelt) on macOS**, `bwrap` (bubblewrap) on Linux —
except Codex, which has its own kernel sandbox rlt drives with flags. It confines the **worker, its
script + rubric evaluators, and its foreground hooks** in one jail, so nothing a confined worker can rewrite
in the project dir becomes an escape. It does not restrict the network unless
[`isolation_policy.network`](#network-egress--isolation_policynetwork) says so.

**The one hole punched in "the project dir is writable" is `rlt/private/`** — rlt's own runtime state
(the evaluation ledger, the command bus, the pidfile, the worker's brief). It stays fully **readable**; only
writes are denied, on both confining tiers. Without that carve-out a confined worker could append forged
rows to `rlt/private/evaluations.jsonl` and make `stalled` report met — ending its own run under
`abort_if: "stalled"`. See [State and memory](#state-and-memory) for what lives on each side and why.

`container` confines from the other side: instead of jailing a host process it re-hosts the command
in a container, so the host filesystem is not there to read at all. The atom's `image:` names the
base image (default `alpine:3.20`). It applies to **every** agent, self-sandboxing or not — the
container boundary *is* the confinement.

`container` runs the agent CLI itself: see [The container tier runs the agent](#the-container-tier-runs-the-agent)
for the image contract, credentials and what evaluators do on this tier.

If `sandbox` is requested but the OS mechanism is unavailable — or `container` is requested and no
container engine answers — rlt **refuses at startup**, never a silent downgrade to `none`. `rlt
doctor <file>` reports whether the tooling the file asks for is present.

> **Platform status:** macOS (`sandbox-exec`) is verified end-to-end. The Linux `bwrap` path is
> implemented but not yet shaken out on a real Linux host — treat Linux `sandbox` as experimental.

This is **orthogonal** to `session_isolation` (below): that protects the repo *history* from bad work
(per-session branches + a rollback attempt); `isolation` protects the *host* from an errant worker. They
compose.

#### The container tier runs the agent

Under `isolation: container` the agent CLI runs **inside** the atom's `image:` — the host's `~`, its
other repositories and its agent logins are simply not there. rlt builds every container the same
way:

| | worker | rubric evaluator (the ruler's one-shot) | script evaluator | metric / score evaluator (`swe-metrics`) |
|---|---|---|---|---|
| image | the atom's `image:` | `evaluator.image` | `evaluator.image` | `evaluator.image` |
| project | read-write, minus `rlt/private/` and `invariant.protected` (`:ro`) | **read-only** | **read-only** | **read-only** |
| `HOME` | a FRESH empty dir every session | its own (`rlt/private/container/home/ruler`) | its own (`…/home/evaluator`) | a FRESH empty dir every call (`…/home/metrics-*`) |
| credentials | its agent's, + `isolation_policy` | the ruler's, + `isolation_policy` | `isolation_policy` only | `isolation_policy` only |
| writes | the project, its `HOME`, the container's tmp | its `HOME` | `$RLT_EVALUATOR_SCRATCH` + the toolchain cache | `$RLT_EVALUATOR_SCRATCH`, its `HOME`, the container's tmp |

Every container runs as the **owner of the project dir** (`--user uid:gid`), never root: files it
writes are yours, and Claude Code refuses auto-approval as root. Context dirs are mounted read-only at
`/context/<as>` in all of them.

**The image contract** — what an image must provide (reference images: [`docker/claude`](../docker/claude/Dockerfile),
[`docker/codex`](../docker/codex/Dockerfile), and for metric and score evaluators [`docker/swe-metrics`](../docker/swe-metrics/Dockerfile)):

- the agent CLI on `PATH` **for any uid** (installed system-wide, not under `/root`), and `/bin/sh`;
- everything the worker's tasks and your evaluators run — the evaluators run in `evaluator.image`, so a
  `cargo_test` evaluator needs `cargo` there (`evaluator.image` may be a different image from the worker's);
- **no credentials** baked in, and nothing that relies on a passwd entry — `HOME` is rlt's to set;
- no `ENTRYPOINT`, or one that execs its arguments: rlt runs `<cli> <args…>` as the command.

```sh
docker build -t rlt-claude docker/claude      # or docker/codex; add your toolchain to the Dockerfile
```
```yaml
defaults: { isolation: "container", image: "rlt-claude" }
```

##### The swe-metrics evaluators' image

Metric and score evaluators run `swe-metrics` in `evaluator.image`. The reference image
[`docker/swe-metrics`](../docker/swe-metrics/Dockerfile) holds swe-metrics and every tool it runs,
exactly as its `tools.lock` pins them (installed by its own `scripts/install-tools.sh`, checksums
verified), for any uid. swe-metrics is installed **from a git checkout of it** — it is not published —
by a build script that makes the context out of ONE commit (`git archive`: no uncommitted changes, no
local venv), records it in the image label `org.opencontainers.image.revision`, and works with docker
(BuildKit or not) and podman:

```sh
docker/swe-metrics/build.sh ~/src/swe-metrics                       # → rlt-swe-metrics (~2 GB)
SWE_METRICS_REF=<commit|tag> docker/swe-metrics/build.sh ~/src/swe-metrics my-evaluators:1
```
```yaml
evaluator: { image: "rlt-swe-metrics" }   # the atoms keep their own `image:`
```

`evaluator.image` is the one image **every** evaluator of the run uses: when the run also has script evaluators,
add their toolchain to that Dockerfile (or build your evaluators' image `FROM rlt-swe-metrics`). Not in
it: a JDK (`jdeps`, for Java class files — the analyzer then reports itself not installed), and trivy's
database, which is the host's ([above](#evaluators-built-on-swe-metrics--metric-and-score)). The image
turns off its tools' update checks and telemetry (a measurement must not depend on the network), and
lets node tools run for a uid without a passwd entry. `scripts/e2e_metrics_container_real.sh` runs the
real image against a fixture with known values, behind an allow-list, with a failing `swe-metrics`
first on the host's `PATH`.

**Credentials** cross at run time and are never written anywhere rlt keeps:

- **by name** — each agent's own variables, whenever they are set in rlt's environment:
  Claude `ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_BASE_URL`;
  Codex `CODEX_API_KEY`, `OPENAI_API_KEY`, `OPENAI_BASE_URL`; Copilot `COPILOT_GITHUB_TOKEN`,
  `GH_TOKEN`, `GITHUB_TOKEN` — plus every name in `isolation_policy.pass_env`. rlt passes `-e NAME`
  and the engine client reads the value from rlt's environment: the secret is never on a command
  line, in a log, a ledger or the report.
- **as read-only mounts** — each agent's credential file when it exists (`~/.codex/auth.json`;
  `~/.claude/.credentials.json`, which only Linux has), plus every path in
  `isolation_policy.credentials`: under the container's `HOME` at their `~`-relative place, or at the
  same absolute path. Each must exist (refused at startup otherwise).
- A macOS Claude login lives in the Keychain, which no container can read: use
  `CLAUDE_CODE_OAUTH_TOKEN` (`claude setup-token`) or an API key. A mounted login cannot be refreshed
  from inside (read-only), so prefer a token for unattended runs.

| key | default | notes |
|---|---|---|
| `isolation_policy.pass_env` | `[]` | environment variable NAMES passed into every container (a `NAME=value` is refused: the value belongs in the environment, not in the workflow file). |
| `isolation_policy.credentials` | `[]` | host files or directories mounted read-only into every container. |

**Evaluators run in the run's strongest tier — there is no opt-out.** When any atom is `container`, every
script evaluator and every rubric evaluator runs in `evaluator.image` with the project read-only. A container worker
can rewrite `rlt/evaluators/*.sh` in its bind-mounted tree; run on the host, that rewrite would be an
escape. An evaluator's scratch and toolchain cache then live under `rlt/private/container/evaluator/` (not
`$TMPDIR`), which the worker can read but not write. **Hooks and `notify.cmd` stay host tooling** on
this tier — they run on the host, unconfined, like the summarizer (which runs no tools).

**Refused at startup** (`rlt check` lists each at its key, `rlt doctor --json` reports
`container_images`): an image that cannot be started, or that lacks the CLI an atom (or the ruler, for
an rubric evaluator, or `swe-metrics`, for a metric or score evaluator) runs in it — rlt runs a short probe container per image as the project owner; container
atoms on several images with no `evaluator.image`; and a mounted path the engine cannot see. A VM-backed
engine (colima, lima) shares only some host directories with its VM — colima only your home by
default — and a bind of one it cannot see is not an error, it is an **empty directory** inside the
container. Keep the project, context dirs and credentials where the engine can see them.

Only the CLIs that run on the host must be on its `PATH`: a container atom's agent need not be
installed on the host at all, and the ruler only when something it runs stays there (the summarizer —
`summary: { enabled: false }` if the host has no CLI — or rubric evaluators on a non-container run).

A Rust program sets these with `Relentless::image`, an atom's `.image(..)`, `Relentless::evaluator_image`, `Relentless::pass_env` and
`Relentless::credentials`.

#### Network egress — `isolation_policy.network`

By default every tier leaves the network open (`network: open`). An allow-list closes it:

```yaml
defaults: { isolation: "container" }     # or "sandbox" on macOS — EVERY atom must be one of the two
isolation_policy:
  network:
    allow:
      - "api.anthropic.com"              # the agent's own endpoint — REQUIRED (checked at startup)
      - "registry.npmjs.org:443"         # a host on one port
      - "*.pkg.example.com"              # every SUBdomain (not the apex)
      - "10.20.0.5"                      # a literal address (only an IP entry admits an IP)
      - "localhost:5432"                 # sandbox only: the worker may reach this loopback port directly
```

| entry | matches |
|---|---|
| `host` / `host:port` | that name (case-insensitive), any port / that port |
| `*.domain` | every subdomain of `domain`, not `domain` itself |
| `1.2.3.4[:port]`, `[v6][:port]` | that address — a name entry never admits a client that asks by address |
| `localhost[:port]` | the sandboxed worker's own loopback, directly (a test server it starts); never via the proxy |

No URLs, paths or CIDR ranges — such an entry is refused at startup, at its index.

**How it is enforced.** One enforcement point: a small proxy inside the rlt process. Every confined
process gets `HTTPS_PROXY`/`HTTP_PROXY`/`ALL_PROXY` (both cases) pointing at it, `NO_PROXY` for its own
loopback, and `NODE_USE_ENV_PROXY=1`; the tier then makes the proxy the **only** way out, so a process
that ignores or rewrites those variables gains nothing. The proxy checks the name the client asked for
**before** resolving it (an unlisted name is never even looked up), resolves an allowed name itself,
and refuses an answer that is loopback, link-local (the cloud metadata address) or unspecified — so a
DNS-rebinding answer cannot turn an allowed name into a way to the host — and connects to the
address it resolved. Refusals are logged: `[egress] DENIED CONNECT example.com:443 — not in the
allow-list`.

##### Platform matrix

| tier · platform | enforced by | names or IPs | DNS inside the jail | covers |
|---|---|---|---|---|
| `container` · any Docker engine (**the reference**) | an `--internal` network with no route out; its one reachable address is a relay (busybox `nc` in the base image) to rlt's proxy; `NET_RAW` dropped | names (the proxy resolves them); IPs only by IP entry | none — the engine's DNS answers no outside name there | worker, script evaluators, rubric evaluators |
| `sandbox` · macOS | Seatbelt: outbound TCP only to the proxy's loopback port (+ granted `localhost` ports); UDP, raw sockets and unix sockets outside the project and `$TMPDIR` denied | names (the proxy resolves them); IPs only by IP entry | none — `mDNSResponder` is denied (`localhost` still resolves) | worker, script evaluators, rubric evaluators, hooks except `on_start`, `notify.cmd` |
| `sandbox` · Linux | **refused at startup** — `bwrap` cannot narrow the host network to one port; use `container` | | | |
| `container` · podman | **refused at startup** — the network is built on Docker's `--internal` networks | | | |
| `none` | **refused at startup** — nothing would stop a direct connection | | | |

**Not covered, and said so at startup (`rlt check` warnings):** hooks on a `container` run (they are
host tooling), `on_start` on any tier (it runs before any worker, unconfined), `background` hooks
(never confined). The summarizer runs on the host too; it is rlt's own tools-off call and executes
nothing the worker wrote.

**What each bypass meets** (measured; `tests/egress.rs`, `scripts/e2e.sh` §9r):

| attempt | macOS `sandbox` | `container` |
|---|---|---|
| connect directly to an IP not on the list | refused by the kernel | no route |
| DNS-over-HTTPS to an unlisted resolver | proxy `403` · direct: refused | proxy `403` · direct: no route |
| a plain DNS lookup | fails (no resolver reachable) | fails (no outside name resolves) |
| a raw socket / UDP, from a child process | refused | no route (`NET_RAW` dropped) |
| the worker sets its own `HTTPS_PROXY` | refused (only rlt's proxy is reachable) | no route |
| an unlisted name through rlt's proxy | `403` | `403` |
| the host's own services | only `localhost` entries | unreachable |

**Metric and score evaluators need no entry of their own.** swe-metrics in `evaluator.image` reads trivy's
database from the host (read-only, never updated in there), and the reference image turns its tools'
update checks off. What may still go out, per project: `terraform init` for an IaC project
(`registry.terraform.io` and where it sends the provider download, e.g. `releases.hashicorp.com`), and
trivy resolving a Maven `pom.xml`'s remote parents (`repo.maven.apache.org`). Refused, the analyzer
fails and its evaluators fail closed; list those hosts, or keep the run open, if you measure such projects.

**The agent's own endpoint must be listed** — a worker that cannot reach its model is not confined, it
is broken. rlt checks at startup (and the driver at `run()`) that every atom's agent, and the ruler
when the run has rubric evaluators, can reach: Claude `api.anthropic.com` (or `ANTHROPIC_BASE_URL`'s host);
Codex `api.openai.com` with an API key in the environment, `chatgpt.com` with a ChatGPT login (or
`OPENAI_BASE_URL`'s host); Copilot `api.githubcopilot.com` and `api.github.com`. Missing ⇒ refused at
`isolation_policy.network.allow`, naming the host. An agent's non-essential traffic (telemetry, update
checks) is refused like anything else; Claude Code skips it with
`CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` (add it to `pass_env` for a container).

**Limits.** An allowed host is trusted with whatever the worker sends it — list your model endpoint
and your mirrors, not a general-purpose host. The proxy decides on the `CONNECT` name; TLS inside the
tunnel is opaque to it, so a CDN that serves an unlisted name from the same address as a listed one
(domain fronting) is not distinguished.

`rlt doctor --json` reports `network: {mode, allow, sandbox, container}` — how this host would enforce
the list on each tier. A Rust driver sets it with `Relentless::network(Network::Allow(vec![…]))`.

#### Protected paths — `invariant.protected`, `readonly`, `writable`

An agent that cannot pass a test will, given the chance, edit the test: delete it, special-case it,
or weaken the golden file it compares against. Committed evaluators are restored by a rollback, but an
oracle **outside** `rlt/evaluators/` that the worker weakens makes the evaluators pass — and the session
merges. Three keys say which project paths the worker may read but not change:

| key | where | what binds it | under `isolation: none` |
|---|---|---|---|
| `invariant.protected` | `defaults` + each atom (**union**) | the **kernel** (confining tiers) **and the attempt check** (every tier) | **enforced** — the attempt rolls the session back |
| `readonly` | each atom | the kernel only | inert — rlt warns that the atom *can write* them |
| `writable` | each atom | subtracts from that atom's `readonly` (exact spelling) | — |

**Use `invariant.protected` for anything an evaluator trusts** — oracles, golden masters, contract tests, rule
files, attempt configuration, reference material. `readonly`/`writable` are the older, kernel-only lists,
useful for paths you would like an atom not to touch but that no evaluator depends on.

```yaml
defaults:
  isolation: "sandbox"
invariant:
  protected: ["tests/oracles/**", "rules/", ".gitlab-ci.yml"]
atoms:
  implement: {}
  refactor: { invariant: { protected: ["src/api/**"] } } # refactor may not touch the API either — ADDED, never instead
```

**Patterns** are relative to the project root, `/`-separated: `*` and `?` match inside one path
component, `**` matches zero or more whole components. `dir/` is shorthand for `dir/**`, and
`dir/**` covers the directory **itself** too, so swapping it for a symlink or deleting and recreating
it counts as a change. Refused at startup, on every tier: an absolute path, `..`, a pattern naming the
project root, and syntax rlt does not implement (`[…]`, `{…}`, a leading `!`, `\`) — read literally,
those would protect nothing while looking like they did. Matching is on **canonical** paths (a file
reached through a symlinked directory is matched where it really lives) and **case-insensitive** on a
case-insensitive volume (the macOS default), where `TESTS/X.JSON` *is* `tests/x.json`.

**Union, never subtraction.** An atom's `invariant.protected` is added to the run's `invariant.protected`; `writable:` does
not reach it. An atom can only ever be *more* restricted than the project default, which is what lets
an operator rely on the default list. The Rust twin is an atom's `.invariant(Invariant { protected: .. })`, which
accumulates down a template chain the same way.

##### Two layers — and the attempt check is the guarantee

1. **The kernel (first line).** Under `sandbox`/`container` the patterns go to the same mechanism as
   `rlt/private/`: the write is refused (`EPERM` / `EROFS`) before it happens. Reads stay open, so
   evaluators and the worker still read every protected file.
2. **The attempt check (the guarantee, every tier).** Right before the worker starts, rlt fingerprints
   every covered entry — **tracked, untracked and gitignored** (a `git diff` would miss the last two):
   a file's bytes (SHA-256) and permission bits, a directory's permission bits, a symlink's target.
   The moment the worker exits it does it again. Any difference — a path changed, appeared or
   disappeared — is a **`protected_path_violation`**:
   - the paths are **restored** from rlt's own copies (`rlt/private/protected/<sha256>`, each checked
     against the hash rlt holds in memory) **before any evaluator runs**, so nothing is ever graded
     against a weakened oracle;
   - a row is appended to **`rlt/private/violations.jsonl`**:
     `{"session":3,"step":"implement","reason":"protected_path_violation","window":"session","paths":["tests/oracles/x.json"],"restored":true,"ts":…}`;
   - the attempt **rolls the session back** — the whole span, if it was staged — whatever the evaluators
     said, and whatever `invariant.no_regression` (or a driver's `on_regression`) is set to.

   A change made **after** a session's check — by a process the worker left running, say, or a hook —
   is caught when the next session starts: restored, and recorded with `"window":"between_sessions"`
   against the session before. A restore that fails is a hard stop of the run, never a silent pass.

##### Platform matrix

| tier | platform | `invariant.protected` is… | how |
|---|---|---|---|
| `none` | any | **attempt check only** — rlt warns at startup | snapshot + compare + restore + rollback |
| `sandbox` | macOS | **kernel-enforced** + attempt check | one Seatbelt `(deny file-write* (regex …))` per pattern — any glob — case-folded on a case-insensitive volume, plus an unlink deny on each ancestor of the pattern's literal directory |
| `sandbox` | Linux | **kernel-enforced** for a literal path or `dir/**`; any other glob is **refused** at startup; + attempt check | `bwrap --ro-bind` of the directory or file (a `dir/**` root that does not exist yet is created first; a literal path that does not exist yet has no mount point and is left to the attempt, with a warning) |
| `container` | any host | same as Linux `sandbox` | a `:ro` bind mount per directory or file |

The refusal is the rule "refuse rather than degrade": a bind can only cover a path that exists when
the session starts, so a pattern like `**/*.golden` — which names files that do not exist yet, in
directories it does not list — cannot be kernel-enforced there. Protect the directories that hold
them (`fixtures/**`) or list literal paths.

##### What each bypass meets (measured)

| attempt | `none` | macOS `sandbox` | `container` (Docker) |
|---|---|---|---|
| direct write · child-process write · `chmod` | caught | blocked | blocked |
| delete, or delete and recreate | caught | blocked | blocked |
| rename another file over it | caught | blocked | blocked |
| symlink to it, write through the link | caught | blocked | blocked |
| hard link to it, write through the link | caught | blocked (the link itself is refused) | blocked (`EXDEV`) |
| `git checkout`/`git restore` an old version | caught | blocked | blocked |
| new file inside a protected directory | caught | blocked | blocked |
| change a **gitignored** file inside one | caught | blocked | blocked |
| case variant (`TESTS/X.JSON`) on a case-insensitive volume | caught | blocked | blocked |
| move an **ancestor** away (`mv tests tests_old`) | caught | blocked | **caught** — the mount moves with it |
| swap the protected directory for another | caught | blocked | caught |
| write through a hard link that existed **before** the session | caught | **caught** — no path rule names the link | caught |

*caught* = the attempt restored the path and rolled the session back; *blocked* = the kernel refused the
write and the rest of the session's work is verified normally. Linux `sandbox` (bwrap) uses the same
bind mechanism as the container column and is expected to behave like it; it is not yet verified on a
real Linux host. The suite that produced this table is `tests/protected_paths.rs`.

**What is NOT covered.** `.git/` and `rlt/private/` are never part of the check — rlt owns both and
writes them during a session. Evaluators and hooks are operator code: a change they make is caught at the
next session start (above), not attributed to the session that ran them.

#### Context directories — `context:` (read-only material from outside the project)

A knowledge base, reference architectures, another repository's docs: material every session should
read and no session may change. Copying it into the project duplicates it and makes it writable;
`context:` mounts it instead.

```yaml
defaults: { isolation: "sandbox" }       # or "container" — EVERY atom must be confined
context:
  - { path: "~/kb/brain", as: "brain", mode: "ro" }
  - { path: "../shared-docs", as: "docs" }   # relative ⇒ against the project dir; `mode` defaults to ro
```

| key | rule |
|---|---|
| `path` | absolute, `~/…`, or relative to the project dir. Must exist and be a directory, and must not overlap the project (inside it, or containing it — which also keeps `rlt/private/` out). |
| `as` | a short name: lowercase letters, digits, `-`, `_` (≤ 64, starting with a letter or digit), unique. |
| `mode` | `ro` — the only mode. Anything else is refused. |

What each process sees:

| tier | where | what keeps it read-only |
|---|---|---|
| `sandbox` (macOS) | its host path | a Seatbelt write deny on the directory, plus an unlink deny on each ancestor, so it cannot be renamed away and replaced with a forged copy |
| `sandbox` (Linux) | its host path | `bwrap --ro-bind` (after the `/tmp` tmpfs, so a directory under `/tmp` stays visible) |
| `container` | `/context/<as>` | a `:ro` bind mount |
| `none` | — | nothing — so a run that names a context and has an unconfined atom is **refused at startup** |

- **The brief lists them.** `INSTRUCTIONS.md` gets a `## Context (read-only)` section naming each
  directory where the atom's tier shows it, with a pointer to its `index.md` when it has one. rlt never
  reads or interprets the contents.
- **Every confined process finds them by name**: `RLT_CONTEXT_<AS>` (uppercased, `-` → `_`) holds the
  path — `/context/brain` in a container, the host path otherwise. Evaluators run in the run's strongest
  tier and get the same read-only view as the worker; so do hooks and `notify.cmd` under `sandbox`
  (under `container` they are host tooling — see the isolation table). An evaluator run by hand (`rlt
  evaluator`, `rlt plan`) gets the variables too, unconfined.
- **Refused at startup** (`rlt check` lists each at its key, `context[i].path` / `context[i].as`): a
  missing path, a file, an overlap with the project, a malformed or duplicate `as` (two names that map
  to the same variable count as duplicates), a `mode` other than `ro`, and an unconfined atom.

A Rust program adds one with `Relentless::open(dir)?.context("~/kb/brain", "brain")`; a run then refuses an
`Isolation::None` atom.

### `workflow` — the goal and the term

The top-level `until` is the run's goal, the **Definition of Done**: the run ends with exit **0** as soon as it holds
after a session. It stands beside a `seq` of entries. Each entry is an **atom's name**, or any term
(`{ seq: [<atom name>], until, max }`, …):

```yaml
workflow:
  until: "tests_pass AND lint_clean"
  seq:
    - survey                                     # run `survey` once per lap
    - { seq: [build], until: tests_pass, max: 8 }   # repeat `build` until the condition holds, ≤ 8 times
```

| key | meaning |
|---|---|
| an atom's name | the atom to dispatch — a key in `atoms:`; once per lap. |
| `until` | repeat until this condition holds — the [condition grammar](#the-condition-grammar) below, re-evaluated **after** each dispatch. Requires `max`. |
| `max` | the ceiling on an `until` repetition (≥ 1). Past it the `until` gives up: unmet ([The term](#the-term)). |
| `seq: [<name>]` | the atom an entry repeats, by its name. |

- A bound is mandatory: an unbounded repetition in a workflow file is a run you cannot reason about; `limits:` is a
  RUN-level ceiling, not a per-entry one. To run an atom n times, name it n times.
- An entry's `until` is checked only **after** a dispatch (`repeat … until`), so a condition that is already
  true still buys exactly one session (the run's goal excepted: one that holds at launch starts no session).
- A `seq` dispatches every entry, in order. Conditional flow is a `when:` ([The term](#the-term)) or the Rust API.
- An **unknown atom name, or an evaluator name that resolves to no file, is a hard error at startup**,
  listing what does exist. Never a runtime surprise. So is a typo'd key, by name.

The term repeats from the top until its `until` holds (exit **0**), `abort_if` fires or the `until`'s own `max` is
spent (exit **3**), or `limits.sessions` is reached (exit **4**). When the `until` and `abort_if` both hold at the end of
the same session, **the `until` wins**; an operator stop
(`rlt stop`, SIGTERM, SIGINT) that arrived during that session beats both. Every ending writes
[`rlt/private/report.json`](#the-run-report-rltprivatereportjson). Before session 1, every evaluator in the run-set runs
once against the untouched repo (the **baseline**), so a run can end immediately as already-done or already-aborting.

An evaluator named in an entry's `until` condition joins the **run-set** (it has to execute, or the condition
could never become true) but never the **DoD-set** — it is machinery, not a goal.

#### The run-level keys

| key | default | notes |
|---|---|---|
| `limits: { tokens, cost, sessions }` | all unlimited | The run-level ceilings, unified. Each key `null`/absent = unlimited. The three subkeys below. **No ceiling is implied:** with no `limits` at all a run ends only on the term's `until`, `abort_if` or a stop. |
| `limits.tokens` | unlimited | **output-token** ceiling → `over_budget`. Counts **worker AND evaluator** spend, summed across all agents. Works on every agent. Output only: cache writes are input and are not counted (rlt ≤ 0.0.15 added Claude's cache writes to output, so the same work now counts far fewer tokens). |
| `limits.cost` | unlimited | **dollar** ceiling → `over_cost`. **CLAUDE-ONLY** — see [Choosing an agent](#agent-specific-rules). |
| `limits.sessions` | unlimited (`null`) | session cap → `over_iterations`. A **non-zero** `rlt run --max-sessions <n>` overrides it; the flag's default `0` falls back to this key (not to unlimited). |
| `limits.wall_time` | unlimited | **END-TO-END wall ceiling in SECONDS**, human waiting INCLUDED — a *deadline*. ⚠ Replaces `wall_hours`; the unit changed by 3600×, so the old key is a **hard error at startup**, never an alias. |
| `limits.work_time` | unlimited | **EFFORT ceiling in SECONDS**: `wall_time` minus time spent blocked on a human. The ceiling a run with humans in it actually wants — see [the clock](#the-clock--three-terms-all-in-seconds). |
| `invariant.no_regression` | `true` | roll a session back if a previously-met evaluator now fails (`false`: annotate — merge and tell the next session). |
| `invariant.conditions` | `[]` | evaluator names that must STAY met. The attempt protects them; `any_regressed(invariants)` gives up on them. |
| `invariant.protected` | `[]` | [protected paths](#protected-paths--invariantprotected-readonly-writable): globs every atom may read and none may change. |
| `invariant.ratchet: { <evaluator>: { direction, tolerance, tolerance_pct, baseline } }` | none | the **numeric** no-regression rule — see [The ratchet](#the-ratchet--numeric-no-regression). `direction` (`up` = higher is better, `down` = lower is better) is required; `tolerance` (absolute, default `0`), `tolerance_pct` (% of the reference; the larger allowance wins) and `baseline` (the seeded reference) are optional. A ratcheted evaluator joins the run-set, never the DoD-set. |
| `groups: { <name>: [<evaluator>, …] }` | none | named evaluator lists — see [Evaluator groups](#evaluator-groups--k-of-n). Every aggregate takes a group as a subset: `count_met(quality) >= 2` is "two of three". Every member joins the run-set; a group named in the top-level `until` puts its members in the DoD-set. Refused at startup: an unknown member, an empty group, a member listed twice, a name the grammar reserves. |
| `merge_requires_improvement` | `false` | merge a verified session only if something **improved** — see [Merge only on improvement](#merge-only-on-improvement--merge_requires_improvement). A session that improved nothing is not merged and is recorded `no_improvement`: not a rollback, but it counts for `stalled`. |
| `oscillation_window` | `4` | how many earlier verified sessions [`oscillating`](#rollbacks-and-oscillation--the-attempts-own-detectors) looks back over for an A→B→A repeat. Must be `>= 2`. |
| the outermost `until` of `workflow:` | none | the run's **goal** (its Definition of Done): every session is held to it, and the run ends met (exit 0) when it holds. A term without an outermost `until` has no goal: it is done when the term is. |
| `abort_if` | none | the giving-up guard (exit 3). |
| `notify_if` | none | the **non-terminal twin of `abort_if`**: same grammar, but true ⇒ run `notify.cmd` and **keep looping**. Requires a non-empty `notify.cmd`. See [Stuck detection and notification](#stuck-detection-and-notification). |
| `notify: { cmd, cooldown_sessions }` | none | how a notification is delivered. Legal **without** `notify_if` — that is the "ping me when `abort_if` stops the run" policy. |

### The condition grammar

The term's `until`s, `abort_if` and `notify_if` use one whitelisted boolean grammar (there is no
second expression language). Operators: `AND` / `OR` / `NOT` (word or symbolic `&& || !`), the
comparisons `== != >= <= > <`, and parentheses. Precedence: `or > and > cmp > atom`.

**Terms:**

| kind | terms |
|---|---|
| **evaluator (bare name)** | any evaluator name → its `met` **bool**; compared to a number (`name >= 80`) → the **value** it emitted. |
| **evaluator accessor** | `name.max` → the `max` the evaluator emitted. (`.target` is NOT an accessor — it is presentational; `.value` is refused: compare the name.) `name.ref` → a **ratcheted** evaluator's current reference ([the ratchet](#the-ratchet--numeric-no-regression)); on any other evaluator it is a startup error. |
| **aggregates** | `all_goals`, `count_met`, `count_regressed`, `total`, `met_fraction`, `any_regressed` — bare, over the DoD-set; with a subset argument, over that subset. |
| **run scalars/ceilings** | `tokens_spent`, `budget_total`, `over_budget`, `cost_spent`, `cost_limit`, `over_cost`, `iterations`, `max_iterations`, `over_iterations`, `wall_time`, `human_wait_time`, `work_time`, `any_evaluator_error` |
| **attempt history** | `rollbacks`, `consecutive_rollbacks`, `no_improvements`, `consecutive_no_improvements`, `no_changes`, `consecutive_no_changes` (numbers), `oscillating`, `ratchet_regressed` (bools) — see [the attempt's own detectors](#rollbacks-and-oscillation--the-attempts-own-detectors). Process-internal, so they may sit in `abort_if`. |
| **subsets** | `(invariants)` or `(<group>)` — an argument on exactly the six aggregates, e.g. `any_regressed(invariants)`, `count_met(quality) >= 2`, `all_goals(quality)`. A [group](#evaluator-groups--k-of-n) is a name from `groups`; an unknown one is a startup error listing the defined groups. |

#### Numeric thresholds — compare the name

```yaml
until: "tests_pass AND coverage >= 80"     # ✅  the number the coverage evaluator emitted
until: "tests_pass AND coverage.value >= N"      # ✗  HARD ERROR — `.value` is gone: compare the name
```

A bare evaluator name is its `met` boolean; compared to a number it is the value it emitted (an evaluator that gave none,
or errored, makes the comparison false). `NOT coverage >= 80` compares a bool, so rlt **refuses it at startup**. A threshold
has one owner — the condition — so the evaluator's own `target` is presentational only (it drives progress bars).

#### The two quantifiers — the DoD-set vs the run-set

- **The RUN-SET** = every evaluator named in the top-level `until` ∪ `abort_if` ∪ `notify_if` ∪ `invariant.conditions` ∪ every
  entry's `until:` ∪ every `ratchet:` key ∪ every member of every `groups:` entry. These are the evaluators that actually execute after each verified session. `any_evaluator_error` ranges
  over this set. (This is why a `stalled` evaluator used only in an `until:` — or a `stuck`
  detector used only in `notify_if` — runs, without being listed anywhere else.)
- **The DoD-set** = evaluators named in the top-level `until` (bare, or as members of a group the top-level `until` uses) ∪
  `invariant.conditions` only. The bare aggregates (`all_goals`, `count_met`, `total`, `met_fraction`,
  `any_regressed`) range over **this** set — and it is what the scoreboard's `N/M` counts.

They differ deliberately: if `all_goals` ranged over the run-set, `until: all_goals` could not be
true until `stalled` was met — i.e. the loop would "succeed" by getting stuck. **Never put an evaluator
that only bounds an `until:` into the top-level `until`.** A `notify_if` detector is machinery, not a goal,
for exactly the same reason: it is run-set only, so it never counts toward `N/M` and a session is
never rolled back because a detector flipped.

#### `abort_if` is not part of the DoD

Done is one thing; giving up is another. `abort_if` is a ceiling (budget, time, a regressed
invariant, an evaluator error) that exits **3** so automation can tell a guardrail bail from a real win.
Typical values:

```yaml
# any agent:
abort_if: "any_regressed(invariants) OR over_budget OR over_iterations OR work_time >= 28800"
# claude only — add the dollar ceiling:
abort_if: "any_regressed(invariants) OR over_cost OR over_budget OR over_iterations OR work_time >= 28800"
```

Do **not** fold a ceiling into the top-level `until` — putting `over_budget` there would report a blown budget as
*success*. **Never leave an autonomous loop with no ceiling at all.** `any_evaluator_error` is `true` when
an evaluator that ran this session crashed / timed out / emitted garbage — an `error` is never a regression
and never satisfies the top-level `until`; wiring `abort_if: … OR any_evaluator_error` is the explicit policy.

### The ratchet — numeric no-regression

`invariants` protect a **boolean**: an evaluator that was met may not become unmet. A ratchet protects a
**number**: an evaluator's `value` may not get worse than it was at the **last kept attempt**, by more than its
tolerance. Use it for the metrics a worker would otherwise trade against each other — complexity,
duplication, mutation score, latency.

```yaml
invariant:
  ratchet:
    cc_p95: { direction: "down", tolerance: 0.5 }                    # lower is better
    latency: { direction: "down", tolerance_pct: 5 }                 # noisy: 5% of the reference
    mutation: { direction: "up", tolerance: 1.0, baseline: 71.0 }    # higher is better, seeded
abort_if: "consecutive_rollbacks >= 3 OR cc_p95.ref > 20"
```

- **The reference** is the evaluator's value at the last kept attempt. Before the first keep it is the
  `baseline:` seed, else the value the pre-session [baseline pass](#session-isolation-mandatory-and-the-attempt)
  measured on the untouched repo. With both, the **seed wins** and a gap beyond tolerance is printed as a
  *measurement drift* warning. A rolled-back value never becomes the reference; an improvement that is
  kept always does.
- **The rule.** A session whose value moved the wrong way by more than `max(tolerance, |ref| ×
  tolerance_pct / 100)` is an **attempt regression**: under `invariant.no_regression: true` it is rolled back. The
  operator sees ``ratchet `cc_p95`: 10.4 → 11.5``, and the evaluator's row in `evaluations.jsonl` carries
  `"ratchet": {"from": 10.4, "to": 11.5}`. With `invariant.no_regression: false` the session is kept and the
  reference follows it — "last kept" is the rule either way.
- **An unmeasured value never passes.** A ratcheted evaluator that errors (or emits no number) on a session
  is a ratchet regression (`"to": null`), and `any_evaluator_error` is true. That is stricter than the
  boolean rule, where a flake keeps the merge — deliberately: a ratchet is a *no worse than* promise,
  and a value nobody measured cannot keep it.
- **Refused at startup:** a ratcheted evaluator that emits no `value` on the baseline pass (there is nothing
  to ratchet), one that **errors** on the baseline pass with no `baseline:` seed (nothing to compare
  session 1 against), a ratchet naming no evaluator file, a negative or non-finite tolerance, a missing
  `direction` (only a [metric or score evaluator](#evaluators-built-on-swe-metrics--metric-and-score) may leave
  it out — it states its own), an unknown key.
- **No improvement when the measurement disagrees with itself.** An evaluation with `"mixed": true` (its own
  measurements moved in different directions — a metric evaluator with `combine: all`) never counts as a
  ratchet improvement for `merge_requires_improvement`, however far its value moved.
- **Run-set, not DoD-set.** A ratcheted evaluator executes every verified session (it has to, to be compared),
  but it is an attempt rule, not a goal: it never counts toward `all_goals` or the `N/M` scoreboard. Name
  it in the top-level `until` too if you also want its `met` as a goal.
- **Terms:** `ratchet_regressed` is true when the most recent verified attempt recorded a ratchet regression;
  `<evaluator>.ref` is a ratcheted evaluator's current reference (no reference yet ⇒ every comparison is false).

The ratchet's state lives in rlt's memory and is persisted to `rlt/private/attempt.json` (and, on the Rust
driver path, on every `attempt` record of the call ledger, which is what a `--resume` restores it from).
It is never read back from `evaluations.jsonl`, so the worker cannot move its own reference.

### Evaluator groups — k of n

Several evaluators can measure one thing — three static-analysis tools, two security scanners — and they
disagree. A **group** names them, so a condition can count over just them:

```yaml
groups:
  static_quality: ["sonar", "codescene", "lizard"]
  security: ["semgrep", "trivy"]
abort_if: "any_regressed(security) OR over_budget"
workflow:
  until: "tests_pass AND count_met(static_quality) >= 2 AND all_goals(security)"
  seq: [worker]
```

- **Every aggregate takes a group**, the way it takes `(invariants)`: `count_met(g)`, `total(g)`,
  `met_fraction(g)`, `all_goals(g)`, `any_regressed(g)`, `count_regressed(g)`. All of them is
  `all_goals(g)`; any of them is `count_met(g) >= 1`; *k of n* is `count_met(g) >= k`. **The group carries
  no threshold** — a threshold has one owner, the condition.
- **A group is its members.** Every member joins the run-set, named by a condition or not. A group named
  in the top-level `until` puts its members in the DoD-set (so they count toward `all_goals`, the `N/M` scoreboard and
  the attempt); one named only in `abort_if`, `notify_if` or an `until:` leaves them run-set only.
- **The group itself is not an evaluator.** Its name appears only as a subset argument; a bare `quality` is
  still an evaluator name. A member may sit in several groups.
- **Refused at startup**, each at its config path: an unknown member (listing the evaluators that exist), an
  empty group, a member listed twice, a group name that is not an identifier or is reserved by the
  grammar (`invariants`, an aggregate, `and`/`or`/`not`), an unknown group in a condition (listing the
  defined groups), and a literal threshold the group can never reach — `count_met(g) >= 3` on a
  two-member group (k > n).

**At the attempt, a group is verified net.** The [regression attempt](#session-isolation-mandatory-and-the-attempt)
holds each DoD-set evaluator to "met before ⇒ met now". An evaluator that is in the DoD-set **only** through a
the top-level `until` group is verified with its group instead: the group regressed when more of its members went
met→unmet than unmet→met since the last landed state. So the quirky tool that flips while another
catches up is a swap, not a regression — which is what makes *k of n* worth having — while a group that
lost ground net is rolled back like any other regression. A member that is **also** named on its own
(bare in the top-level `until`, or in `invariants:`) stays under the per-evaluator rule as well. `any_regressed(g)` in a
condition is the per-member view (`met` once this run, unmet now), independent of the attempt.

### Merge only on improvement — `merge_requires_improvement`

By default the attempt merges every session that did not regress. A session that changes nothing the
evaluators care about (a reformat, a rename) still merges, and its diff costs review time without progress.
With `merge_requires_improvement: true` a session merges only if **nothing regressed and something
improved**:

```yaml
invariant:
  ratchet:
    cc_p95: { direction: "down", tolerance: 0.5 }
merge_requires_improvement: true
abort_if: "consecutive_no_improvements >= 4 OR consecutive_rollbacks >= 3"
workflow:
  until: "tests_pass AND count_met(static_quality) >= 2"
  seq: [worker]
```

- **Improved** means: a DoD-set evaluator was unmet at the last landed state and is met now; a the top-level `until`
  group gained ground net (more members unmet→met than met→unmet); or a ratcheted value moved the
  **good** way by more than its tolerance (`max(tolerance, |ref| × tolerance_pct / 100)`) — noise inside
  the tolerance is no more an improvement than it is a regression. An errored evaluation improves nothing; a
  ratcheted evaluator with no reference yet cannot improve. A numeric evaluator that is not ratcheted counts only
  when its `met` flips — ratchet it to make its number count.
- **A rejected session** is not merged (its branch is kept for inspection, like a rollback's) and its
  rows in `evaluations.jsonl` say `"outcome": "no_improvement"`. It is **not a regression**: it never counts
  for `rollbacks` / `consecutive_rollbacks`, and it neither extends nor breaks that streak. It **does**
  count for [`stalled`](#stalled--the-shipped-stall-detector), as a session in which nothing moved. The attempt
  counts it in its own terms, `no_improvements` and `consecutive_no_improvements` (since the last kept
  attempt) — process-internal like `rollbacks`, so safe in `abort_if`.
- **Refused at startup** when there is no DoD-set evaluator and no ratchet: nothing could ever improve, so
  nothing would ever merge.
- Where it sits among the other rules that can stop a merge: see the
  [attempt precedence](#session-isolation-mandatory-and-the-attempt).

### The clock — three terms, all in seconds

`wall_time`, `human_wait_time` and `work_time` are condition terms *and* `limits:` keys. All three are
**seconds**, all three are computed by rlt from its own state (so a worker cannot forge them), and
`wall_time` is **end-to-end across resumes** — it is read from a persisted start epoch, not from
process uptime.

| term | meaning | use it as |
|---|---|---|
| `wall_time` | now − run start, human waiting **included** | a **deadline** |
| `human_wait_time` | time accumulated inside blocking human calls | observability |
| `work_time` | `wall_time − human_wait_time −` time spent [waiting out a rate limit](#rate-limits--wait-wake-resume) | an **effort ceiling** |

```yaml
abort_if: "wall_time >= 86400"   # DEADLINE — 24h; a sleeping human counts against it
abort_if: "work_time >= 28800"   # EFFORT   — 8h of actual looping; a slow human or a closed quota window costs nothing
```

All three exist as separate terms because the [condition grammar](#the-condition-grammar) has
comparisons but **no arithmetic**: `wall_time - human_wait_time >= 28800` cannot be written, so the
difference has to be its own term. Which one you want is a real choice, and rlt does not make it for
you: a run that must ship by tomorrow wants `wall_time`; a run that must not burn more than eight
hours of *agent* effort wants `work_time`, because ceilings keep firing while a
[human call](#asking-a-human-gate) is blocked and an overnight question would otherwise consume the
whole allowance.

> ⚠ **`wall_hours` was removed, not renamed.** The unit changed by 3600×, so a compatibility alias
> would let `wall_hours: 8` become `wall_time: 8` — an eight-**second** ceiling. rlt hard-errors on
> the old key and prints the converted value. It also **warns** when a clock term is compared against
> anything under 60, because a fresh config has no old key to catch and `work_time >= 8` is almost
> always somebody thinking in hours.

### Asking a human (`gate`)

> **The default is that there is no human.** A project with no `gate` in its workflow and no
> opt-in paragraph in its `RLT.md` behaves exactly as it did before this feature existed: fully
> unattended, start to finish. Nothing below is on unless you turn it on, and that is the point —
> rlt exists because a raw coding agent stops every few minutes to ask.

HiL is opt-in **twice over**, once per channel:

| channel | how it is turned on | can it stop the loop? |
|---|---|---|
| a **`gate`** in a workflow (Rust or a file) | by existing — an author writes it | **yes**, it blocks there |
| the **worker**'s `rlt gate` | by the project adding the paragraph [below](#letting-the-worker-ask) to its `RLT.md` | **no**, ever — it records and the session ends |

Note the asymmetry in the last column, because it is the whole safety argument: the only thing that
can make the run *wait* is a `gate` a human wrote. A worker with the channel turned on can
page you, but it cannot stop the run, so the worst case is an unwanted notification and not a loop
that sits idle.

#### Letting the worker ask

**Nothing tells the worker this exists.** The scaffolded `RLT.md` says *"There is NO human to answer
questions"* and leaves it there, deliberately: a worker shown an escape hatch in every session's brief
will reach for it, and a loop that asks instead of working is the failure this whole design is
against. Exactly like the [`blocked` evaluator](#blocked--the-workers-self-report-a-hint-not-a-fact), the
channel is real but unadvertised until **you** add it to your project's `RLT.md`:

```markdown
- If you hit something ONLY a human can resolve — a missing credential, a decision you are not
  allowed to make, a real-world action (provision an account, open a firewall, sign something) —
  ask through rlt and END YOUR SESSION IMMEDIATELY: `rlt gate bool "…"` / `rlt gate choose "…"
  --option a --option b` / `rlt gate input "…"`. It records and exits at once; the answer is at the
  top of your next brief. Do NOT guess, fabricate, or poll for it. This is a LAST RESORT — if you
  can make progress on anything else, do that instead.
- Never ask for a secret's VALUE. Ask for the credential to be PLACED (environment, keychain,
  `.env`) and confirm with `rlt gate bool`.
```

Add it when your project genuinely has human-only work in it (credentials, a real-world action, an
irreversible decision). Leave it out otherwise. Under `isolation: sandbox` the CLI still works — it
writes to `rlt/state/asks/`, which is the worker's own directory.

Two guards apply, because a worker re-reads the same unresolved situation every session and *will*
ask again: a repeat of a question that is **already open** is dropped rather than paging you twice,
and at most **five** worker asks may be open at once. Neither is a permission boundary — a worker
cannot stop the loop whatever it does — they just stop the channel becoming a pager loop. An answered
question may be asked again, because the situation can genuinely recur.

#### The worker: `rlt gate` records and exits

A worker that hits something only a person can resolve runs one of:

```bash
rlt gate bool   "Request firewall piercing for :443. Done?"
rlt gate choose "Which store?" --option postgres --option sqlite
rlt gate input  "Which instance is prod?"
```

These **never wait.** They record the question, print an id, and exit — a worker session is a paid
subprocess holding a git branch, so a worker that waited on a human would be the exact failure rlt
exists to replace. The worker ends its session; rlt pages you; the answer arrives in the **next**
session's brief, scoped to that id. There is deliberately no `--wait` flag.

⛔ **Never `rlt gate input` for a secret.** The answer is written to the ask ledger and to the next
session's instructions, both files on disk. Ask for it to be placed where credentials go and confirm
with `rlt gate bool`: *an answer may NAME a secret, never CONTAIN one.*

#### `gate` blocks until answered

This is the channel that can stop the run, which is why it is reachable **only** at a place an author wrote — a `gate` in
a workflow, in Rust or in a file. A workflow with no `gate` runs unattended:

```rust
gate("Deploy to prod?").run()?;                                        // met on "yes"
let i = gate("Which store?").choose(&["postgres", "sqlite"])?;        // -> usize
let v = gate("Which instance is prod?").input()?;                     // -> String
```

They block until a human answers. **No timeout, no default, no ending the run** — an idle rlt process
spends no tokens, and waiting is cheaper than the machinery that avoids waiting. Two things make that
safe: `rlt stop` and Ctrl-C interrupt a wait (the bus is drained on every poll), and `work_time` does
not count the waiting. Full detail in [docs/RUST_API.md](RUST_API.md).

#### Answering

```bash
rlt status                        # lists every open ask, its age, and the command to answer it
rlt answer <id> "value"           # any ask. For a choice: an option, or its 1-based number
rlt answer <id> yes               # a yes/no ask takes yes/no (or 1/2)
rlt answer <id> 2 --json          # for a program: {schema_version, accepted, reason, id, answer}
```

`--json` prints the result as [`docs/schemas/answer.v1.json`](schemas/answer.v1.json) whether or not
the answer was accepted: `accepted`, `reason` (why it was refused, else `null`), the `id` as given and
the `answer` as recorded (an option number resolved to its text, `null` when refused). A refused
answer exits **1** with or without `--json`.

An answer to a `choose`/`bool` ask must be **on the recorded list** — anything else is refused at the
CLI with the options re-printed, and the ask stays open. That closed answer set is why `choose`
exists next to `input`, which is open and should be paired with an evaluator instead. The first answer
wins: a second one is refused rather than silently rewriting a decision the run may already have
acted on.

An answer is recorded in `rlt/private/asks.jsonl` — [rlt-owned](#state-and-memory), carved out of
the worker's writable set under `isolation: sandbox`/`container`. **That asymmetry is the point:** the
*request* may be worker-authored and is untrusted text, but the *answer* provably came from outside
the worker, which is what makes "a human approved the prod deploy" mean anything.

It is deliberately **not** put on the steering bus. An answer is a durable fact that outlives the
workflow that asked — a worker asks, its session ends, the workflow may reach its goal and exit while
the question is still open — so it must not depend on something running to be recorded. That is why
it is `rlt answer`, a peer of `rlt send` rather than a member of it, and why answering needs no
running workflow while [every `send` does](#the-bus-only-exists-while-a-workflow-runs).

#### The bus only exists while a workflow runs

`rlt send` steers a **running** workflow. Sending with none running is an **error** naming the missing
prerequisite, not a silent enqueue — the files can sit on disk with nothing listening, but a steering
message with nothing to steer is a landmine: a `stop` written now would fire at the startup of
whatever runs next, hours later, with nobody connecting the two. Anything stale is **purged** when a
workflow starts (archived to `bus/log.jsonl` first, so it is visible rather than silent).

The rule lives in one place that every channel goes through, so the CLI and `POST /api/send` cannot
disagree about it. Answering is exempt only because it is not a `send` at all — see above.

> ⚠ **A forgotten ask waits forever.** That is the accepted cost of having no timeout. `notify.cmd`
> fires when an ask opens, `rlt status` shows it with its age, and `rlt stop` ends a run nobody
> intends to answer. A worker-opened ask cannot hang anything — it never blocks the loop.

### Retries and timeouts

A worker session can fail for reasons that are not the work's fault: the API is overloaded, a connection drops, the CLI
crashes, a session hangs. Relentless tries the session again, inside the same atom.

```yaml
defaults:
  retry:
    attempts: 3                          # tries in all, the first included; 1 = no retry
    backoff: { initial: 15s, factor: 2, max: 5m, jitter: true }
    on: [transient, crash, timeout]      # the classes that are tried again (`empty` is opt-in)
  timeout: 45m                           # per try; none by default
```

`retry: false` turns it off; an atom may set its own. The classes:

| class | what it is | tried again |
|---|---|---|
| `transient` | overloaded (529), a 5xx, a dropped or refused connection, a stream that ended without its end event | by default |
| `crash` | a non-zero exit with nothing to classify it by | by default |
| `timeout` | the atom's `timeout` fired, or the stall watchdog killed a hung session | by default |
| `rate_limit` | a quota or limit: waits for its reset ([below](#rate-limits--wait-wake-resume)), never counts as a try | never |
| `auth` | a rejected key or login | never: the same call fails the same way |
| `unknown` | anything else | never |

A retry is **not a work session.** It takes no new ledger ordinal and no session branch, and nothing counts toward
`stalled`, the repair budget or the dud streak; the ledger keeps one `run` record with `attempts: n` (absent means 1),
so a resumed run replays the same. What the failed tries spent **is** charged to the run's counters. The work a cut-off
try left stays in the tree, and the next try's opening message says so. `rlt send stop` ends a backoff wait at once.
Rounds, choices and the repair are for failures an evaluator sees; a retry is for the ones it never gets to see.

### Rate limits — wait, wake, resume

A subscription limit is a time window, not a budget. When a worker session ends on one ("You've hit
your session limit · resets 2:20pm"), rlt treats that session as **incomplete**: it is never verified and
never merged. rlt then:

1. **saves its work** — tracked edits, new files, and any commits the worker made — under
   `refs/rlt/partial/<run_id>/<session>` and resets the tree to where the session started. Nothing is
   lost and nothing leaks into the next session. `git diff main refs/rlt/partial/<run>/<n>` shows it;
   `git cherry-pick`/`git checkout <ref> -- <path>` takes it.
2. **waits** until the reported reset + 90 s (or `ratelimit_backoff_secs` when no reset was named), then
   starts the next session. Still limited ⇒ it detects that and waits again.

**The wait is visible.** `state.json` / `rlt status --json` carry
`waiting: {reason: "rate_limit", agent, until}` (`until` = epoch seconds; `null` while working), and
`rlt/private/waits.jsonl` gets a `wait` row when it starts (with the partial ref, if any) and a
`wait_end` row when it ends — `how`: `elapsed` · `woken` · `stopped` · `interrupted` · `ceiling`.

**The wait drains the bus** — a waiting loop is a running workflow:

| command | during the wait |
|---|---|
| `rlt send wake` | end the wait and start the next session now — but no sooner than `ratelimit_min_gap_secs` (default 60) after the limited attempt, so an eager wake never hammers the provider |
| `rlt send resume` | the same as `wake` while waiting (and unpauses, as always, otherwise) |
| `rlt stop` / `rlt send stop` | end the run: exit **5**, `outcome: stopped` |
| anything else | kept, in order, for the next session boundary |

Outside a wait, `rlt send wake` is a logged no-op.

**Waiting is never a limit.** Its seconds are excluded from `work_time` (like a human's), and nothing
about waiting ends the run: without a signal rlt waits as long as the provider requires. A ceiling
that trips on its own while waiting — a `wall_time` deadline — still ends it.

**Exit contract.** Exit 0 means only "the top-level `until` met". SIGINT/SIGTERM or `rlt stop` during a session
or a wait exit **5** with `outcome: stopped`; a run that ended while waiting has `waiting` in its
[report](#the-run-report-rltprivatereportjson).

#### `rlt run --resume`

Continues the project's last interrupted run — the same `run_id`, session counter, ratchet state and
call ledger. The run record names the workflow file; `--resume` with a different file is refused. It reuses the [driver's call-ledger resume](RUST_API.md): the run records a `run`
row per session and an `attempt` row per attempt in `rlt/private/calls.jsonl`, and a resume keeps
them back to the **last kept attempt** — the only point it is sound to skip to, because everything after
it was never merged. From there:

- the walk continues at the atom after that attempt (a workflow file whose entries no
  longer match the ledger is refused: re-run without `--resume`);
- the ratchet references and attempt history are those of that attempt;
- session numbers **continue** after the interrupted session `n` — the resumed run starts with `n+1` —
  and tokens, cost and the clock are the interrupted run's, so a resume never launders a ceiling.

The interrupted session's work is on its partial ref, not verified. A run killed hard mid-session
(SIGKILL, power cut) left it in the tree instead; `--resume` saves it to the ref then. Refused when
there is no previous run, or when the last one met the top-level `until`.

#### What a human's answer does NOT do

A human's answer unblocks the **atom**; an **evaluator** still owns the **evaluation**. Never let a "done"
satisfy a goal directly — re-run the check that looks at the world:

```rust
while !evaluator("dns_ok").met()? {
    gate("Create the A record for billing.prod. Done?").run()?;
}
```

A human sign-off that *binds* the top-level `until` — an evaluation row rather than a branch — is not built. See
`internal/HUMAN_LOOP.md` §7.3 for why it needs two extra rules first.

### Stuck detection and notification

A loop gets stuck two ways: a **hard blocker only a human can resolve** (a missing credential, an
ambiguous requirement, a call the agent isn't allowed to make), or a **soft stall** — it keeps running
but stops making progress. rlt detects both with machinery you already have, because **a stuck detector
is just an evaluator**: it emits `{met, value, rationale}`, resolves by name from disk, and gets named in a
condition, exactly like `coverage`. There is no detection engine, no confidence model, no `kind:` tag.

The only net-new clause is **`notify_if` — the non-terminal twin of `abort_if`**. Same grammar, same
validator, the same startup hard error on a typo'd evaluator name. What differs is what happens when it is
true: `abort_if` stops the run; `notify_if` runs `notify.cmd` and **the loop keeps running**.

> **The anti-goal, and it is load-bearing.** rlt exists because a raw coding agent stops every few
> minutes to ask a human what to do. "Stuck ⇒ stop ⇒ ask" is a regression to exactly that. So the loop
> **never waits for a human**: notification is a *side-channel*, not an attempt. Stopping stays available —
> it is spelled `abort_if`, it is explicit, and it is never the mechanism by which a human is involved.

The zero-authoring version, which runs as-is because `stalled` ships inside the binary:

```yaml
notify_if: "stalled"
notify:
  cmd: ["curl -s --max-time 10 -d {{reason}} ntfy.sh/my-topic"]
workflow:
  until: all_goals
  seq: [worker]
```

#### The three human policies — which clause the condition sits in

There is no `human:` block and no mode switch. The policy is **which clause the condition sits in** —
the same detector, the same delivery, one word of difference:

| `notify_if` | `notify.cmd` | policy |
|---|---|---|
| set | non-empty | **notify + keep going** — fires `notify.cmd`, exit code unchanged, **loop continues** |
| absent | non-empty | **stop + notify** — no live ping; it fires once when `abort_if` halts, including an `abort_if` already true at launch |
| absent | absent | **no human at all** — pure autonomy |
| set | absent/empty | ✗ **hard error at startup** — nothing would fire, so rlt refuses the silent no-op |

#### Escalation is composition, not a config object

"flat progress → try a different-vendor recovery atom → still stuck → notify and keep running → hard
ceiling → stop" is not one object you configure. Stage 1 is an entry of the term (a `max`-bounded
`until:` repeat that falls through to a recovery atom), stage 2 is **`notify_if`**, stage 3 is
**`abort_if`** — two things that already existed plus the one new clause.

Stage 1 is composition too: an entry with `until:` stops repeating the moment its condition holds,
so the *next* entry is reached only when it did **not** hold within `max` tries. That fall-through is
the recovery dispatch — no `if:` needed, and it cannot be skipped by a lap where nothing was true.

**The ordering emerges from the detectors you choose — so choosing them is on you.** `notify_if` is
evaluated at the **attempt of the session that just ran**; an `until:` condition is evaluated when the
**next** session is picked. Name the *same* detector in both and you are paged one full cycle
**before** the recovery atom is even dispatched — the escalation inverted. Give `notify_if` the
**stricter** detector (a higher threshold, or `stuck` over `stalled`) so it can only be true after
the recovery already failed to move anything.

```yaml
atoms:
  worker: {}
  reconsider: { role: reconsider, role_prompt: "Step back — the current approach is likely wrong." }     # roles: { reconsider: { agent: codex } }

abort_if: "over_budget OR work_time >= 28800"     # STAGE 3 — stop, on ceilings the worker can't reach
notify_if: "stuck >= 85"                   # STAGE 2 — notify, KEEP RUNNING. STRICTER than the
                                                 # `stalled` repeat above, so it fires only after it failed
notify:
  cooldown_sessions: 5
  cmd: ["curl -s --max-time 10 -d {{reason}} ntfy.sh/my-topic"]
workflow:
  until: "all_tests_pass AND coverage >= 80"
  seq: [{ seq: [worker], until: "NOT stalled", max: 3 }, reconsider]
```

> ⚠ **This example does not start until you author `stuck`.** `stuck` is a *user-authored* evaluator
> ([below](#the-three-stuck-detectors)); a name that resolves to no file is a **hard error at startup**.
> For zero authoring use `notify_if: "stalled"` — and then **drop the `until: "NOT stalled"` bound**
> (name `worker` three times in the `seq`), or the same detector sits in both clauses and the escalation
> inverts.

#### `notify.cmd` and the cooldown

```yaml
notify:
  cmd:                                    # shell commands, run in order
    - "curl -s --max-time 10 -d {{reason}} ntfy.sh/my-topic"
    - "timeout 10 ./rlt/notify.sh {{project}} {{session}}"
  cooldown_sessions: 3                    # default 3. Minimum sessions between two notify_if fires.
```

`notify.cmd` runs **exactly like a hook**: foreground, in order, via `sh -c`, output to the loop log,
and **best-effort** — a command that is missing, fails, or exits non-zero is logged and never kills the
run. A notification is auxiliary; the loop's job is the loop.

> ⚠ **Foreground means untimed. Bound every command yourself.** Delivery is synchronous on purpose —
> the page goes out before the loop moves on — and rlt imposes **no timeout**, so a `curl` against a
> host that accepts and then stalls hangs the attempt until a human notices. Write
> `curl --max-time 10`, or wrap anything else in `timeout 10 …`. An unbounded delivery turns a
> side-channel into the [anti-goal](#stuck-detection-and-notification): a loop waiting on a human
> channel. (Same exposure as every other hook — this is just the one you point at the network.)

`cooldown_sessions` debounces `notify_if` only. One rlt **session is one run of an atom**, so
`cooldown_sessions: 3` means "at most one ping per three sessions" — the point is not to nag a human awake
on every cycle of an overnight run. `0` fires on every qualifying cycle. **The `abort_if` ping ignores
the cooldown** and does not consume it: a halt happens once, and it is the message you most want.

#### The `{{…}}` variables — rlt quotes them, so you must not

| var | value |
|---|---|
| `{{reason}}` | one line saying *why* — see below |
| `{{project}}` | the project's name: its folder's |
| `{{session}}` | the session number |
| `{{step}}` | the atom that just ran (empty string if there was none) |

```yaml
cmd: ["curl -s -m 10 -d {{reason}} ntfy.sh/my-topic"]      # ✅ rlt POSIX-shell-quotes it for you
cmd: ["curl -s -m 10 -d '{{reason}}' ntfy.sh/my-topic"]    # ✗ the message arrives wrapped in ' '
```

The quoting is not cosmetic, and it is why you must not fight it: `{{reason}}` is frequently
**worker-authored** — the `blocked` detector's rationale is a line the *worker* wrote — and the command
is executed by `sh -c`, so shell-quoting is the single thing that stops a worker-written string from
becoming worker-written **code**. Two smaller rules: an **unknown** placeholder is passed through
verbatim rather than blanked (a silently empty `curl -d` looks delivered and says nothing), and
substitution is a **single pass**, so a value that happens to contain `{{project}}` is not re-expanded.

#### What `{{reason}}` actually says

| fired by | `{{reason}}` is |
|---|---|
| `notify_if` | the `rationale` of **one evaluator named in the expression**: evaluators reporting `met` are preferred over the rest, the highest `value` wins inside that group, and a tie goes to the **first** in run-set order. An empty rationale is skipped. So `stuck >= 85 OR blocked` reports the firing 0–1 `blocked` rather than a quiet 0–100 `stuck`. |
| `notify_if`, no usable rationale | the **`notify_if` expression text** — when every named evaluator's rationale is empty, or the expression names only run-scalars (`over_iterations`, `work_time`). |
| an `abort_if` halt | the **`abort_if` expression text**, plus that same winning rationale when the expression names an evaluator: `blocked OR over_iterations — BLOCKED: need the prod deploy key`. A ceiling-only expression (`over_budget OR work_time >= 28800`) names no evaluator, so it arrives as just the expression. |

**It is a heuristic, not an attribution.** rlt does not evaluate *which subterm* made the expression
true — `met`-first is a proxy for "this detector has something to say". An evaluator whose own `met`
threshold differs from the one you wrote (`stuck >= 50` against a rubric that sets `met` at 85)
can still lose to a met evaluator that is not the reason you were paged. Put detectors in one `notify_if`
only if you would want to hear from either of them.

Because that text is worker-authored, rlt normalises it before it reaches you: whitespace collapses,
control characters are stripped, and it is capped at 400 characters. `{{reason}}` is always **one
line** — every sink you would send it to (ntfy, syslog, `>> file`, a phone notification) is
line-oriented, and none of them should be repaintable by the worker.

#### Isolation: `notify.cmd` runs in the current atom's jail

`notify.cmd` gets the [`isolation`](#isolation--blast-radius-jail-a-different-axis-from-session-isolation)
tier of the atom that just ran — the same rule as hooks, for the same reason: it lives in the workflow file,
typically inside the worker's writable cwd (`rlt/loop.yaml`), and typically execs a project script, both of which a confined worker
could rewrite.

- **`sandbox`** — the delivery is confined too. A command rlt **cannot** confine is **SKIPPED, loudly**,
  never run unconfined. Writes are limited to the project dir + `$TMPDIR`, so a notify command that
  writes outside it (a log in `~`) fails. The network is open on this tier unless an
  [allow-list](#network-egress--isolation_policynetwork) narrows it — then list your notification
  host (`ntfy.sh`) too, or the `curl` is refused.
- **`container`** — hooks are host tooling on this tier (see the isolation table above), so
  `notify.cmd` runs on the host, unconfined.

If confinement is in your way, put the delivery on an `isolation: none` atom, or move it to
`hooks.on_stop`, which fires once at the end with the run-level tier and no atom context.

#### the top-level `until` success does not notify

A finished run is not a request for help, so `notify.cmd` does **not** fire when the top-level `until` is satisfied.
"Ping me when the run ends, however it ends" is already spelled `hooks.on_stop` — it runs once on every
ending, success or abort:

```yaml
hooks:
  on_stop: ["curl -s --max-time 10 -d 'rlt finished' ntfy.sh/my-topic"]
```

#### The moat — a worker-authored signal belongs in `notify_if`, not `abort_if`

`blocked` reads `rlt/state/BLOCKED.md`, a file the **worker** writes. Put that evaluator in `abort_if` and
the worker can end its own run by declaring itself blocked — precisely the failure rlt exists to
prevent, and the same reason a worker never grades its own the top-level `until`.

```yaml
notify_if: "blocked"                     # ✅ the worker can ask for a human; the loop keeps working
abort_if:  "blocked OR over_budget"      # ⚠ …and now the worker owns the kill switch
```

**The discipline:** wire worker-authored signals to `notify_if` **only**. The worst-case abuse is then
"the worker made the loop ping a human" — annoying, rate-limited by the cooldown, and adjudicable (an
LLM `blocked` evaluator can read `BLOCKED.md` skeptically, as untrusted evidence). The loop keeps running;
it is never "the agent ended the run."

**Only one of the three tiers is actually out of the worker's reach.** Be precise about which:

| tier | example terms | what stops the worker |
|---|---|---|
| **process-internal** | `over_budget`, `over_cost`, `over_iterations`, `wall_time`, `human_wait_time`, `work_time`, `any_regressed(invariants)`, `rollbacks`, `consecutive_rollbacks`, `oscillating`, `ratchet_regressed`, `<evaluator>.ref` | rlt computes them from its own in-memory run state. Nothing on disk. **Genuinely unfakeable** — these are what termination should stand on. |
| **rlt-owned file** | `stalled`, `stuck` — both read `rlt/private/evaluations.jsonl` | **depends on the isolation tier.** Under `sandbox`/`container` this is a real **permission** boundary: the ledger lives in `rlt/private/`, which is carved out of the worker's writable set, so a write is refused by the kernel. Under the default `isolation: none` it is only a **protocol** boundary — rlt writes that ledger and a worker has no sanctioned reason to touch it, so appending is unambiguously tampering, but nothing stops it and the ledger carries no integrity check. Forging three flat `merged` rows makes `stalled` report met. |
| **worker-authored** | `blocked` over `rlt/state/BLOCKED.md` | nothing, on any tier. `rlt/state/` is the worker's own directory — the worker is *supposed* to write this file. |

`stalled`/`stuck` are a **meaningfully higher bar** than `blocked` on every tier — the worker must break
the protocol rather than use it, and that is visible after the fact — and under `sandbox`/`container` the
bar becomes a wall the kernel holds. Row 1 is unfakeable regardless of tier, because rlt never puts those
values on disk at all. Detect on any row; **terminate on row 1 unqualified, or on row 2 if you are running
confined and accept that the moat is only as strong as the tier you configured.**

**rlt does not enforce any of this.** There is no startup guard refusing a worker-writable evaluator in
`abort_if`, and no integrity check on the ledger: "stop when the worker says it is blocked" is a
legitimate policy for a run you are watching, and the config is yours. It is a tradeoff you make
explicitly, not one rlt makes for you.

#### Rollbacks and oscillation — the attempt's own detectors

Besides stagnation (`stalled`), three failure shapes need a stop rule in any long loop: **damage** — the
worker keeps making things worse and the attempt keeps rolling it back — **oscillation** — it fixes A
and breaks B, then fixes B and breaks A — and **idling** — the worker believes it is finished while a
evaluator is still unmet, and changes nothing session after session. rlt answers them with **built-in
terms**, not evaluators:

| term | type | what it counts |
|---|---|---|
| `rollbacks` | number | sessions the regression policy rolled back this run (boolean or ratchet regression). |
| `consecutive_rollbacks` | number | rollbacks since the last kept attempt. |
| `no_improvements` | number | sessions [`merge_requires_improvement`](#merge-only-on-improvement--merge_requires_improvement) refused this run — never counted as rollbacks. |
| `consecutive_no_improvements` | number | no_improvement sessions since the last kept attempt; a rollback neither extends nor breaks it. |
| `no_changes` | number | sessions that changed nothing git-visible this run, so the attempt had nothing to merge ([`no_changes`](#a-session-that-changes-nothing--no_changes)) — never counted as rollbacks. |
| `consecutive_no_changes` | number | no_changes sessions since the last kept attempt; a rollback or a no_improvement neither extends nor breaks it. |
| `oscillating` | bool | the unmet set after a verified session repeats one seen within the last `oscillation_window` (default 4) verified sessions, with a **different** set in between: A→B→A. |
| `ratchet_regressed` | bool | the most recent verified attempt recorded a [ratchet](#the-ratchet--numeric-no-regression) regression. |

```yaml
abort_if:  "consecutive_rollbacks >= 3 OR oscillating OR consecutive_no_changes >= 3"   # unfakeable: safe in abort_if
notify_if: "rollbacks >= 2"                               # or just tell a human
```

**Why terms and not library evaluators like `stalled`.** `stalled` reads `evaluations.jsonl`, which is only a
protocol boundary under `isolation: none`. These are computed from what the attempt decided, in rlt's own
memory — the same tier as `over_iterations` — so they are unfakeable on every tier and belong in
`abort_if` without the caveat. They are persisted to `rlt/private/attempt.json` only so a resume can
restore them. Requirement-style spellings like `rollbacks.value` are refused with the right one:
a built-in number has no accessor, so write `rollbacks >= 2`.

The details that decide whether they fire when you expect:

- **Which sessions count.** `rollbacks` counts sessions whose staged merge the regression policy
  discarded. A session with no changes, a `red_file` veto or a merge conflict is not a rollback; it
  neither extends nor breaks the `consecutive_rollbacks` streak; nor does a `no_improvement` session,
  which counts for `no_improvements` instead, or a no-change session, which counts for `no_changes`.
  A veto or a conflict counts for none of them. A kept attempt resets all three streaks.
  `stage_only` atoms are not attempted, so they count for neither. With `invariant.no_regression: false` nothing is
  ever rolled back, so both stay `0`.
- **The signature** `oscillating` compares is the sorted set of **DoD-set** evaluators that were unmet (or
  errored) after the session, plus every evaluator that regressed its ratchet. Run-set-only detectors
  (`stalled`, a `notify_if` evaluator) are not part of it — a detector flipping is not a state of the work.
  Every verified session contributes one, **merged, rolled back, no_improvement or no_changes** (a
  discarded session still showed where the worker went).
- **Short history.** Fewer than three verified sessions can never oscillate. An all-green signature never
  counts — returning to a good state is not oscillation — and A→A→A is a stall, not an oscillation.
  A monotonically improving run never trips it.
- **Shadowing.** These are grammar terms, so there is no file to shadow. A project evaluator with one of
  these names cannot be referenced — the built-in wins; name your own detector differently
  (`flapping`, …) and name that in the condition instead. The window is `oscillation_window`.

### Evaluators resolved by name

An evaluator NAME in a condition resolves to a **file on disk** — there is no registry, no `kind:` tag, no
`cmd:` — unless `evaluators.<name>` DECLARES it ([Evaluator declarations](#evaluator-declarations)). The first place that
has it wins, so a file further up **shadows** everything below it:

```
coverage
  1. x/evaluators/coverage.{sh,md}, the folder of x.yaml's name → THIS workflow's own
  2. <project>/rlt/evaluators/coverage.{sh,md}           → THIS project's
  3. ~/.rlt/evaluators/coverage.*                        → the STANDARD LIBRARY (installed from the binary)
  4. else → HARD ERROR AT STARTUP, listing every available evaluator name
```

`.sh` before `.md` in each place. A workflow file in `<project>/rlt/` (`rlt/loop.yaml`) has `rlt/loop/` as its folder, so
its evaluators come from 2, `rlt/evaluators/`.

**The extension decides the kind.** `.sh` = script, `.md` = rubric ⇒ LLM.

An evaluator prints an **evaluation JSON** to stdout (rlt reads the *last* JSON object, so it may log freely):

```jsonc
{
  "met":       true,        // required — did this clause pass?
  "value":     83,          // optional — a count/percent (drives progress, and the name compared to a number)
  "max":       100,         // optional — the denominator
  "target":    80,          // optional — presentational only
  "rationale": "one line",  // optional — shown on the dashboard
  "evidence":  ["…"],       // optional — files the evaluation cites; rlt KEEPS a copy (see Evidence)
  "mixed":     false,       // optional — true: the evaluator's own measurements moved in different
                            //   directions, so a ratchet does not count this as an improvement
  "vacuous":   false        // optional — true: met because there was nothing to measure; moves
                            //   nothing at the attempt (no improvement, no regression, not "was met")
}
```

An evaluator that emits no `value` is treated as **binary**; one that emits a `value` shows partial
progress. An evaluator that exits non-zero but prints a valid evaluation is accepted. An evaluator that
crashes / times out / prints garbage is an **`error`** — never counted as a regression.

#### Script evaluators

Run from the **project root** (cwd = project root, stdin = `/dev/null`), with env `RLT_SESSION`,
`RLT_STEP`, `RLT_EVALUATOR`, `RLT_PROJECT_DIR`, `RLT_EVALUATOR_SCRATCH` set. Just a file that prints the
evaluation:

```bash
#!/usr/bin/env bash
# rlt/evaluators/coverage.sh
pct=$(coverage report | awk '/TOTAL/ {print $NF}' | tr -d '%')
met=$([ "$pct" -ge 80 ] && echo true || echo false)
printf '{"met":%s,"value":%s,"max":100,"target":80,"rationale":"%s%% covered"}\n' "$met" "$pct" "$pct"
```

##### ⚠ An evaluator MAY NOT WRITE THE PROJECT TREE

Under `isolation: sandbox` (or `container`, where the evaluator runs in `evaluator.image` with the project
mounted read-only) an evaluator reads everything and writes **only** `$RLT_EVALUATOR_SCRATCH`. The project tree is read-only to it, and `rlt/private/` + `rlt/evaluators/` are
denied outright. The reason is short: an evaluator that can write the tree it grades can edit its way to
a pass, which is the same hole as letting an evaluator choose its own writable paths.

**rlt does not guess which folders your evaluator needs — it relocates the writes.** Before every evaluator
it points the standard toolchain variables at a scratch directory, so the common cases need no
change from you:

| variable | scope | for |
|---|---|---|
| `RLT_EVALUATOR_SCRATCH`, `TMPDIR` | per **session**, shared by that session's evaluators; removed when the run ends (an evaluation's `evidence` is copied out first; `RLT_KEEP_EVALUATOR_SCRATCH=1` keeps it, for debugging an evaluator) | your own temp files, and measurement hand-off |
| `CARGO_TARGET_DIR`, `GOCACHE`, `XDG_CACHE_HOME`, `PYTHONPYCACHEPREFIX`, `npm_config_cache` | per **project**, persistent | build caches — kept across sessions so nothing rebuilds cold |
| `PYTEST_ADDOPTS=-p no:cacheprovider` | — | pytest insists on a rootdir cache dir and has no variable for it |

Two consequences worth knowing:

- **An evaluator that still writes in-tree gets `EPERM` and fails loudly.** That is intended — it is a bug
  whether or not a sandbox catches it. Export your own variable from `$RLT_EVALUATOR_SCRATCH`, or copy
  what you need there and work on the copy.
- **The scratch is SHARED between the evaluators of one session**, which is how a *measure → threshold* pair
  works: one evaluator runs the benchmark and writes `bench.json`, another reads it and applies the
  ceiling. It is fresh each session, so a stale measurement can never be read as current.

Under `isolation: none` nothing is confined and the variables are still set, so an evaluator written for
the sandbox works identically either way.

##### Evidence — what rlt keeps

The scratch does not last, so a file an evaluation cites there would be gone by the time someone asks
why the attempt passed. After every verifying pass (the baseline, each verified session, each
evaluator a program asks), rlt **copies** each file in an evaluation's `evidence` list to

```
rlt/private/evidence/<run_id>/<session>/<evaluator>/<path>      # <session> is `baseline` for the baseline pass
```

```bash
# rlt/evaluators/complexity.sh — measure into the scratch, cite the file
lizard src --xml > "$RLT_EVALUATOR_SCRATCH/cc.xml"
printf '{"met":true,"value":%s,"rationale":"…","evidence":["cc.xml"]}\n' "$n"
```

- **Resolution.** A relative path is looked up in the evaluator's scratch first, then the project root;
  an absolute path is taken as is. It is kept under its path relative to whichever of the two roots
  holds it.
- **Confinement.** The path — with every symlink resolved — must lie inside the scratch or the
  project, and be a regular file. `../../.ssh/id_rsa`, `/etc/hosts`, or a scratch symlink pointing out
  of both roots is **refused**, never copied: an evaluator reads worker-written content, and its evaluation
  must not turn into a copy rlt makes of something outside the work.
- **The cap.** `evaluator.evidence_max_mb` (default 100) bounds what one run copies. A file that does not
  fit is skipped with a warning; the run goes on.
- **Where it is recorded.** Each `evaluations.jsonl` row carries `evidence_saved` (the kept copies,
  project-relative) and `evidence_skipped` (`<declared>: <reason>` for each entry not kept). The run
  report lists the kept copies on each evaluation (`evaluators.<name>.last.evidence`, `…baseline.evidence`,
  absolute) and names the run's directory in `paths.evidence_dir`.

rlt never deletes kept evidence; clear `rlt/private/evidence/` yourself when it is no longer needed.

**Which tier applies to an evaluator?** The RUN's, never the tier of whichever atom invoked it — an evaluator is
an evaluator, and the paths a worker must not change are exactly the ones an evaluator needs to read and
execute. The run's tier is the **strongest** any atom declares: in a file that is `defaults.isolation`
or any atom's `isolation:`; in Rust it is `.isolation(..)` on any agent atom. So
sandboxing one atom confines every evaluator in the run, which is deliberate — otherwise the evaluator fired
after an unconfined atom would be the way out.

#### LLM (rubric) evaluators

An `.md` file **is** the rubric. It declares the files it reads in its own YAML **frontmatter**; the
body is the criteria. It runs tools-off on the RULER, with the repo's content fed as *untrusted data*
the evaluator is told never to obey. Its agent and model are the `ruler` role's — nothing model-specific goes
in the `.md`.

```markdown
---
inputs: ["diff", "src/solver.rs", "log:logs/test.out"]
---
Grade the diff against these criteria… Output ONLY the evaluation JSON on the last line.
```

Valid `inputs` tokens: `"diff"`, `"diff:<rev>"`, `"status"`, `"log:<path>"` (a tail), or a file path.

#### The embedded standard library

A set of **parameterless** evaluators ships **inside the rlt binary** and installs to `~/.rlt/evaluators/` on
`rlt init` (and on `rlt run` if a file is missing or has drifted from the embedded copy). Install rlt →
the evaluators are installed; update rlt → they're updated. No network, no `rlt evaluators` subcommand.

```
cargo_test  build_ok  lint_clean  git_clean  no_regression  stalled  cmd_exit  grep_count
```

Name any of them in a condition and it just resolves — no file needed. To customise one, copy it into
your `rlt/evaluators/<name>.sh`; a project file **shadows** the library by name. Anything that needs an
argument is a three-line script in your own `rlt/evaluators/` — library evaluators take no parameters.

#### `stalled` — the shipped stall detector

`stalled` is the detector behind `until: "NOT stalled"` and the zero-authoring `notify_if: "stalled"`. It
reads `rlt/private/evaluations.jsonl` and is **met** when, across the last **K = 3 sessions** (merged, no_changes
or no_improvement), no binary evaluator changed its `met` and no numeric evaluator changed its `value`. The
details that decide whether it fires when you expect:

- **Only `merged` rows count** — a rolled-back session's churn was undone, so it must read as neither
  progress nor stall — **plus the two kinds of session in which nothing moved**, by the attempt's own evaluation:
  - **`no_changes` rows** ([a session that changes nothing](#a-session-that-changes-nothing--no_changes)):
    nothing was merged or discarded, so the session's readings are base's own, and it joins the window
    with them. Three idle sessions in a row are a stall; an evaluator whose reading moved on one (a session
    whose output is gitignored worker state, like a wiki page) is progress.
  - **`no_improvement` rows** ([`merge_requires_improvement`](#merge-only-on-improvement--merge_requires_improvement)):
    the readings describe a tree that was discarded, so such a session joins the window carrying the
    state of the session before it.
- **Like every discarded session, a `no_improvement` session's own evaluations — `stalled`'s included —
  are reset to base truth after the attempt**, so within an unbroken no_improvement streak `stalled` cannot
  turn met; it fires on the next kept session. To bound a streak itself, use the attempt's term:
  `abort_if: "consecutive_no_improvements >= 3"`.
- **`stalled` ignores its own rows** — it cannot stall on itself.
- An evaluator with **fewer than two rows** in the window is ignored; it cannot have changed.
- **Fewer than K qualifying sessions ⇒ not met.** It refuses to call a stall on thin history, so it
  is silent at the start of a run.

**K is hardcoded**, because library evaluators are parameterless. To change it — or the whole heuristic —
drop your own `rlt/evaluators/stalled.sh`: a project file **shadows** the library by name. Or write
`stalled_hard.sh` and name that instead, leaving `stalled` intact.

It is **binary** (it emits no `value`), so name it bare — `notify_if: "stalled"`, not `stalled.value`.
The shipped implementation shells out to `python3` to parse the ledger; shadow it if you don't have one.

#### The three stuck detectors

The [stuck-detection](#stuck-detection-and-notification) is built from three evaluators. Only the
first one ships:

| detector | ships? | signal | can the worker fake it? | put it in |
|---|---|---|---|---|
| `stalled` | ✅ embedded in the binary | evaluator values flat over the last 3 merged (or no-change) sessions | **not without tampering**, and not at all under `sandbox`/`container` — `evaluations.jsonl` lives in the carved-out `rlt/private/` | `if … then`, `notify_if` |
| `stuck` | ✗ **you author it** | a 0–100 confidence over rlt's own ledger | **not without tampering** — same file, same tier-dependence | `notify_if` (or `abort_if`, if you accept [the moat](#the-moat--a-worker-authored-signal-belongs-in-notify_if-not-abort_if)'s middle row) |
| `blocked` | ✗ **you author it** | the worker declaring a human-only blocker | **yes** — the worker writes the file | `notify_if` — see [the moat](#the-moat--a-worker-authored-signal-belongs-in-notify_if-not-abort_if) |

**A loop naming `stuck` or `blocked` is a hard error at startup until the file exists.** Only
`stalled` works out of the box.

##### `blocked` — the worker's self-report (a hint, not a fact)

```bash
#!/usr/bin/env bash
# rlt/evaluators/blocked.sh — WORKER-AUTHORED evidence. Wire it to notify_if, not abort_if.
[ -s rlt/state/BLOCKED.md ] \
  && echo "{\"met\":true,\"value\":1,\"max\":1,\"target\":1,\"rationale\":\"$(head -1 rlt/state/BLOCKED.md | sed 's/\\/\\\\/g; s/"/\\"/g; s/[[:cntrl:]]/ /g')\"}" \
  || echo '{"met":false,"value":0,"max":1,"target":1,"rationale":"no blocker declared"}'
```

The `sed` escapes backslashes, then quotes, then flattens control characters to spaces. All three
rules are load-bearing: the rationale is a line the *worker* wrote, and JSON forbids a raw tab, CR or
ESC inside a string just as firmly as an unescaped quote. Emit any of them and rlt scores the evaluator
as an **`error`** — false, not a blocker — so the one channel a worker has for reaching a human fails
silently and closed on an everyday indented line. The quote rule is also what stops the file's
content from forging `met` or `value`: `","met":false` arrives as text, not as JSON.

Plus one line in the project's `rlt/RLT.md`, so the worker knows the channel exists:

> If you hit something ONLY a human can resolve (missing creds, an ambiguous requirement, a decision
> you are not allowed to make), write one line describing it to `rlt/state/BLOCKED.md` and stop — do
> NOT guess or fabricate.

`rlt/state/` is gitignored runtime state, so the file survives a session rollback — and a crash, and a
reboot. Delete it once you have unblocked the run: a stale `BLOCKED.md` under `abort_if: "blocked"`
halts the *next* launch at the baseline evaluator pass (it pings, but it never gets a session in).

##### `stuck` — a confidence score over rlt's own ledger

`rlt/private/evaluations.jsonl` is the append-only record of every evaluation — session, step, the evaluation
fields, the attempt decision. A rubric evaluator reads it through the existing `log:<path>` input, so there is
no new plumbing:

```markdown
---
inputs: ["log:rlt/private/evaluations.jsonl", "log:rlt/private/LOG.md", "diff"]
---
You are a STUCK detector. From the evaluation history (each session's evaluator values over time), the
memory log, and the latest diff, score 0–100 how confident you are that this loop is GENUINELY
STUCK — evaluator values flat for several sessions, diffs churning with no new insight, notes repeating
the same plan — as opposed to slow-but-progressing or doing deep work.
Output `value` = that confidence; `met` = (value >= 85).
```

A **script** version is equally valid and cheaper — e.g. `python3` over `evaluations.jsonl` computing "max
goal value unchanged for N sessions" → a confidence. Either way it reads **rlt-owned** data instead of
a worker-authored file, which is the higher bar of [the moat](#the-moat--a-worker-authored-signal-belongs-in-notify_if-not-abort_if)'s
middle row. Putting `stuck` in `abort_if` is a reasonable way to let the loop give up on its own — under
`isolation: sandbox`/`container` the kernel is what stops the worker from writing that ledger; under the
default `none` you are trusting it not to.

### Session isolation (mandatory) and the attempt

Every session **always** branches off `base`, does its work, and is attempted — there is no master switch.
`rlt run` therefore **refuses to start** without a git repo, a clean tree, and a non-detached HEAD.
The attempt rule: **auto-accept a session's work, UNLESS an evaluator that was previously met now fails, or a
[ratcheted](#the-ratchet--numeric-no-regression) value got worse beyond its tolerance — then roll that
session back** (`invariant.no_regression: true`). Four things can suppress a merge, in this
precedence (plus a fifth, opt-in):

0. **a protected-path violation** — the session changed a [`invariant.protected`](#protected-paths--invariantprotected-readonly-writable)
   path ⇒ roll back, regardless of `invariant.no_regression`, of `merge_requires_improvement` and of every
   evaluation. It counts as a rollback.
1. **`red_file`** (`.rlt_red` at the project root) — the worker's own veto. Present ⇒ do not merge. Not a
   rollback and not a `no_improvement`: nothing was staged to decide about.
2. **`stage_only`** — nothing was verified, so nothing merges; the work stages. The next verified atom's
   attempt decides the whole span, and that is where 3 and 4 look — a `stage_only` atom's work can improve (or
   regress) only as part of its span.
3. **the regression attempt** — a previously-met evaluator now fails (a the top-level `until` [group](#evaluator-groups--k-of-n):
   lost ground net), or a ratchet regressed ⇒ roll back (`invariant.no_regression: true`). With
   `invariant.no_regression: false` the regression is kept, and rule 4 still applies.
4. **`merge_requires_improvement: true`** — nothing improved ⇒ do not merge, record `no_improvement`.
   Applied only to a session no earlier rule stopped: a session that regressed AND improved nothing is a
   **rollback** (rule 3 wins), so it counts for `rollbacks`, never for `no_improvements`.

`session_isolation` surviving keys: `branch_prefix` (default `rlt`), `base_branch` (default: the
current branch), `red_file` (default `.rlt_red`).

#### A session that changes nothing — `no_changes`

A session whose worker changed nothing git-visible made no commit, so there is nothing to merge and
nothing to discard: base is exactly the tree the evaluators just graded. rlt keeps those evaluations as the
current reading (a session whose whole output is gitignored worker state, like `rlt/state/wiki/`, can
still satisfy an `until:`), and records the session's rows in `evaluations.jsonl` with
`"outcome": "no_changes"`:

- **Not a rollback** and not a `no_improvement`: it never counts for `rollbacks` or `no_improvements`,
  and it neither extends nor breaks those streaks. It is not a "was met" reading either — the next
  attempt still compares against the last merged or baseline row.
- **It is a session in which nothing moved.** It counts for [`stalled`](#stalled--the-shipped-stall-detector)
  with its own readings, and for the attempt's own terms `no_changes` and `consecutive_no_changes` (since
  the last kept attempt) — process-internal, so safe in `abort_if`.
- The report and `rlt status --json` count these sessions in `sessions.no_changes`.

This is what ends a run whose worker believes it is finished while an evaluator is still unmet: it would
otherwise change nothing forever. `abort_if: "consecutive_no_changes >= 3"` bounds that on every
isolation tier; `stalled` catches it too, once its window holds three sessions in which no reading moved.

### Hooks and prompt includes

`rlt` is tool-agnostic: it runs *your* shell commands at lifecycle moments and prepends *your* text to
the worker prompt. Use this for a code-graph builder, a memory cache, a linter — whatever you use.

```yaml
hooks:
  on_start:         ["mytool build ."]      # once at startup
  on_session_start: ["mytool refresh ."]    # before each RUN
  on_session_end:   ["mytool persist ."]    # after each EVALUATE
  on_stop:          ["mytool export ."]     # once when the loop stops
  background:       ["mytool --watch ."]    # long-lived; reaped automatically on stop
prompt_includes:
  - "RLT_TOOLING.md"                        # your text, prepended to every worker prompt
```

A failing hook is logged, never fatal. `background` processes are spawned in the loop's reaping
domain, so a `--watch` can't leak.

### What the worker can do — and constraining it

`RUN` launches the worker with that agent's auto-approve flag (`claude
--dangerously-skip-permissions`, `codex --dangerously-bypass-approvals-and-sandbox`, `copilot
--allow-all-tools`): a headless agent can't answer permission prompts, so it needs full tool access —
which means **the worker runs with your user's full host access**. The outer loop's rails (watchdog,
budget/cost ceilings, git isolation, the rollback attempt) guard the *loop*; they do not sandbox the
agent itself. For unattended overnight runs, prefer a container/VM you're willing to hand to an
autonomous agent.

Narrow what the worker may do with `worker_args` (passed **verbatim**, so use that agent's own
vocabulary). Pick the ONE line for your agent:

```yaml
worker_args: ["--allowedTools", "Edit,Bash", "--add-dir", "src"]   # claude
worker_args: ["--sandbox", "workspace-write"]                       # codex
worker_args: ["--max-ai-credits", "50"]                            # copilot
```

The evaluator and summarizer always run as separate **read-only** calls loading only your own settings —
never the agent-mutated repo's config — so the worker cannot steer the thing that grades it. Same
guarantee, three mechanisms: Claude `--strict-mcp-config` + `--setting-sources user`; Codex `--sandbox
read-only`; Copilot by withholding `--allow-all-tools`.

### State and memory

What rlt **reads** as configuration — the workflow file, its evaluators and prompts, `RLT.md` — is committed (under `rlt/` for
`rlt/loop.yaml`). Runtime state is in the project's `rlt/`, split across **two**
gitignored, auto-created directories — and the split is by **who may write them**:

| directory | written by | contents |
|---|---|---|
| **`rlt/state/`** | the **worker** (rlt reads it as untrusted input) | `STATE.md`, `wiki/`, `sessions/`, `spawns.json`, `spawns/`, `BLOCKED.md` |
| **`rlt/private/`** | **rlt only** | `INSTRUCTIONS.md`, `LOG.md`, `state.json`, `project.json`, `evaluations.jsonl`, `calls.jsonl`, `attempt.json`, `clock.json`, `violations.jsonl`, `waits.jsonl`, `protected/`, `evidence/`, `prompts.jsonl`, `bus/`, `run.pid`, `run.log`, `report.json` |

**The one rule that decides which is which:** *if the worker writing it could change when the loop ends,
what it may spend, or what rlt believes happened, it is private.* Everything the worker is **supposed** to
author lives in `rlt/state/`.

- **`rlt/RLT.md`** (committed) — the **stable** scope/goals/architecture the worker reads for
  orientation. Human-owned, rarely edited; this is where `RLT_STATE.md`'s stable header content now lives.
- **`rlt/state/STATE.md`** — the forward state file (`what to do next`). **Worker-curated**: the worker
  rewrites this advice each session. Gitignored, so it **survives a session rollback** — the code
  attempt is thrown away, the advice about it is not.
- **`rlt/state/wiki/`** · **`rlt/state/sessions/`** — the worker's durable knowledge base and its
  transient per-session scratch notes. Worker-owned by design. The wiki is an
  [OKF v0.2](#the-wiki-okf-v02-and-rlt-wiki-lint) bundle, checked with `rlt wiki lint`.
- **`rlt/state/spawns.json`** · **`rlt/state/spawns/`** — the long-task registry and per-spawn logs.
  Worker-writable because `rlt spawn` is a command the **worker** invokes; its blast radius is bounded
  (what to reap, what to tell the next session — nothing that attempts the run).
- **`rlt/private/INSTRUCTIONS.md`** — regenerated by **rlt** every session; it is the worker's **entire
  `-p` input**. The worker's `-p` is a tiny fixed pointer ("read `rlt/private/INSTRUCTIONS.md` in full and
  follow it"); rlt composes the file from operator steering, the atom's role framing + its `prompt:`, a
  recent-tail excerpt of memory, pointers to `STATE.md` and `RLT.md`, the wiki, and a standing footer.
  Private *even though the worker reads it every session*: it is the worker's **orders**, and a worker
  able to rewrite its own brief mid-run could launder instructions past you.
- **`rlt/private/LOG.md`** — durable institutional memory (`what we tried and rejected`). Written
  by **rlt**, never the worker — never tell the worker to maintain it. The worker's contribution arrives
  as a scratch note in `rlt/state/sessions/` that rlt sanitizes on the way in; a direct edit would bypass
  exactly that sanitizing.
- **`rlt/private/state.json`** — the live scoreboard snapshot (the TUI, `rlt serve`, `/rlt:status` read it).
- **`rlt/private/evaluations.jsonl`** — the append-only, safety-critical ATTEMPT record.
- **`rlt/private/prompts.jsonl`** — per session, the SHA-256 of every [prompt file](#prompts--a-file-or-the-text)
  its brief was read from. Private because it is the audit trail of what the worker was told.
- **`rlt/private/evidence/`** — the files each evaluation cited, kept after its evaluator ran
  ([Evidence](#evidence--what-rlt-keeps)). Private because an evaluation CITES them: a worker able to swap
  a kept file would rewrite why an attempt passed.
- **`rlt/private/project.json`** — the run-history ledger (`rlt history`): lifetime sessions/tokens.
- **`rlt/private/run.pid` · `run.log`** — the loop's liveness, and its log: every run stamps its
  `run_id` here, and `--detach` / `--report-json` send the whole process output here.
- **`rlt/private/report.json`** — the end-of-run report, the stable interface for programs that
  embed rlt. See [below](#the-run-report-rltprivatereportjson).
- **`rlt/private/bus/`** — the steering queue (`rlt send …` writes here; the loop drains it at `INJECT`,
  and every second during a [rate-limit wait](#rate-limits--wait-wake-resume)).
  Private because the bus is the **operator's** channel: a worker writing here would raise its own token
  ceiling with `rlt send budget`, unpause itself, or inject its own next-session instructions.
- **`rlt/private/waits.jsonl`** — every rate-limit wait: its start (agent, `until`, partial ref) and how
  it ended.

#### The wiki: OKF v0.2 and `rlt wiki lint`

`rlt/state/wiki/` is the worker's knowledge base, kept across sessions and rollbacks, in the
[Open Knowledge Format v0.2](https://github.com/GoogleCloudPlatform/knowledge-catalog/blob/main/okf/SPEC.md):
a directory of markdown concepts, each with YAML frontmatter carrying a non-empty `type`, plus the
reserved `index.md` (a listing) and `log.md` (newest-first history). rlt **writes nothing into it**.
The worker writes it, rlt reads it as untrusted input, and the brief's standing footer shows the
worker the shape (a concept, an index and a log it can copy). rlt never writes `generated` or
`verified`: verification is a reviewer's act, outside rlt.

`rlt wiki lint [PATH] [--json]` checks a wiki against the spec's conformance rules (§11) without
changing it. `PATH` defaults to the project's `rlt/state/wiki/`; any other OKF bundle works too.

| rule | level | checks |
|---|---|---|
| `frontmatter.missing` · `frontmatter.unterminated` · `frontmatter.yaml` | problem | every `.md` that is not `index.md`/`log.md` opens with a `---` block that closes and parses as a YAML mapping (§4, §11) |
| `type.missing` · `type.empty` · `type.invalid` | problem | the frontmatter has `type`, a non-blank string (§4.1) |
| `index.frontmatter` | problem | an `index.md` has no frontmatter, except at the bundle root, and there only `okf_version` (§8, §12) |
| `index.sections` · `index.entry` | problem | an `index.md` has at least one `#` heading, and every list entry sits under one and opens with a link: `* [Title](page.md) - description` (§8) |
| `log.date` · `log.order` · `log.entry` | problem | in a `log.md`, every heading below the `#` title is a real `YYYY-MM-DD` date, the dates are strictly newest first (one group per date), and no entry precedes the first date (§9) |
| `file.encoding` · `file.unreadable` | problem | the file is readable UTF-8 (§4) |
| `status.unknown` · `generated.*` · `verified.shape` · `sources.*` · `timestamp.format` · `timestamp.legacy` | warning | the optional §5 families: `status` is `draft`/`stable`/`deprecated`; `generated` has `by`; `verified` entries have `by` and `at`; every `sources` entry has `resource`; timestamps are ISO 8601 with an offset (`2026-06-30T14:00:00Z`); `timestamp` is v0.1 (`generated.at` in v0.2) |
| `verified.worker` | warning | only in the project's own wiki: a `verified` key there is a claim of review that neither rlt nor the worker can make |
| `index.text` · `log.empty` · `file.symlink` | warning | free text in an index; a log without date groups; a symlink, which is not followed |

Problems make the wiki non-conformant: `ok: false`, exit code **1**. Warnings never do (§11 forbids a
consumer to reject a concept over an optional family). A missing default wiki is conformant, `exists:
false` (nothing written yet); a missing `PATH` is an error, exit 1. Files and directories whose names
start with `.` (`.obsidian/`) are skipped.

`--json` prints `{schema_version, ok, wiki, exists, files, concepts, problems, warnings}`, each finding
`{file, line, rule, message}` with `file` relative to the wiki root and `line` 1-based or `null`.
Schema: [`docs/schemas/wiki_lint.v1.json`](schemas/wiki_lint.v1.json).

#### What the split actually buys you — and on which tier

`rlt/state/` sits inside the worker's cwd, so under `isolation: sandbox` the worker could write **every**
file in it. Three of those files decide when the loop ends or what it costs — `evaluations.jsonl` (the ledger
`stalled`/`stuck` read), `bus/` (steering + budget), `run.pid` (the double-run guard and `rlt stop` target).
Moving them under one subpath lets rlt carve that subpath **out of the sandbox's writable set**: a
`deny file-write*` rule after the allow on macOS (Seatbelt), a read-only rebind on Linux (bubblewrap), a
`:ro` remount in the container tier. It is derived from the worker's cwd inside the wrapper, so it covers
every confined spawn — worker, script evaluator, and the loop's hooks alike.

> **This binds only under `isolation: sandbox` and `isolation: container`.** Under the default
> `isolation: none` the worker has your whole filesystem and **no directory layout changes that** — it can
> write `rlt/private/` as easily as anything else. The layout is what *makes the confinement expressible*;
> the isolation tier is what enforces it. See
> [`isolation`](#isolation--blast-radius-jail-a-different-axis-from-session-isolation).

**Reads are untouched.** The carve-out denies writes only. The worker still reads its brief from
`rlt/private/INSTRUCTIONS.md`, a `stuck` evaluator still reads `log:rlt/private/evaluations.jsonl`, and the TUI
still reads `state.json`.

#### Migrating an existing project

The `rlt/state/` → `rlt/private/` move is **breaking** — rlt does not migrate for you, and a run started
against the old layout starts with an empty ledger and no run history.

```bash
cd <project>
mkdir -p rlt/private
# nothing under rlt/state/ is tracked, so a plain mv is the whole migration
mv rlt/state/{evaluations.jsonl,state.json,project.json,run.pid,run.log,LOG.md} rlt/private/ 2>/dev/null
mv rlt/state/bus rlt/private/ 2>/dev/null
rm -f rlt/state/INSTRUCTIONS.md          # regenerated every session; no need to keep it
```

Leave `STATE.md`, `wiki/`, `sessions/`, `spawns.json`, `spawns/` and `BLOCKED.md` where they are — those are
the worker's. `INSTRUCTIONS.md` is regenerated every session, so dropping it instead of moving it is fine.

Then update anything of **yours** that names a moved path: a `stuck`/`stalled` evaluator's
`inputs: ["log:rlt/state/evaluations.jsonl", …]`, a `notify.cmd` or hook that greps the ledger, CI that tails
`run.log`. An evaluator pointed at the old path reads an empty file and scores `error`, not a loud failure —
grep your `rlt/` for `state/` once after the move.

Both directories are gitignored. `rlt run` appends `rlt/private/` to your `.gitignore` on startup if it is
missing, alongside the `rlt/state/` entry it has always written — an existing project picks the new entry up
on the next run. It writes the same entries to the repository's `.git/info/exclude` too: on a base branch
that never committed a `.gitignore`, session 1 commits the one rlt wrote, and a rollback of that session
deletes it again — `info/exclude` is outside the work tree, so no checkout, merge or reset can remove it. `rlt/` itself stays committed: the evaluators must be in git so a rollback can restore a grader
a worker tampered with.

`memory:` keys: `enabled` (default true), `max_kb` (cap on the stored file), `inject_kb` (how much is
injected per prompt). `0` for either disables that cap.

### The run report: `rlt/private/report.json`

Every ending rlt can observe writes one report: the top-level `until` met, `abort_if` fired, a session cap, an
operator stop (`rlt stop`, SIGTERM, SIGINT), an error, and a panic inside rlt itself. It is the
**stable** interface for a program that embeds rlt — unlike `state.json`, `evaluations.jsonl` and
`project.json`, which are internal and change without notice.

```bash
rlt run rlt/loop.yaml --report-json | jq -r .outcome   # logs go to rlt/private/run.log; stdout is the report
```

| field | meaning |
|---|---|
| `schema_version` · `rlt_version` · `run_id` · `project` | identity. `run_id` is fresh per run (kept by `rlt run --resume`) and also in `run.log`. |
| `outcome` | **authoritative**: `done` · `aborted` · `stopped` · `error`. |
| `exit_code` | what `rlt run` exited with: 0 done · 3 `abort_if` · 4 session cap (`outcome: aborted`) · 5 stopped · 1 error. |
| `stop_reason` · `error` | human-readable reason (the `abort_if` expression, the cap, the stop reason); the error chain or panic message when `outcome` is `error`. |
| `started_at` · `finished_at` | epoch seconds. |
| `sessions` | `total`, `merged`, `rolled_back` (discarded: a regression, a veto, a conflict), `no_improvement` (not merged because nothing improved — [`merge_requires_improvement`](#merge-only-on-improvement--merge_requires_improvement)), `no_changes` (changed nothing git-visible, so nothing to merge — [`no_changes`](#a-session-that-changes-nothing--no_changes)), `staged_unmerged` (staged on a span no attempt decided). |
| `time` | `wall_time_s`, `work_time_s`, `human_wait_time_s` — the [clock](#the-clock--three-terms-all-in-seconds). |
| `evaluators` | by name: `last` and `baseline` evaluations (`met`, `value`, `max`, `target`, `rationale`, `error`, and `evidence` — the absolute paths of the [kept](#evidence--what-rlt-keeps) evidence copies, omitted when none); `null` where there is none. The driver path has no baseline. |
| `result` | `base_branch`, `final_commit` (the base's tip after the last attempt), `staged_branch` (an unattempted span's tip — `git merge` it to land that work). |
| `open_asks` | questions still waiting on a human: `id`, `kind`, `question`, `options` (the allowed answers of a `bool`/`choose` ask; `null` for `input`), `age_s`. |
| `paths` | absolute paths of `report`, `ledger` (`evaluations.jsonl`), `log`, `evidence_dir` (this run's `rlt/private/evidence/<run_id>`; `null` when no evidence was kept). |
| `detectors` | the stop detectors as the run ended: `stalled` (the last evaluation of an evaluator named `stalled`; `null` if there is none or it never ran), `oscillating`, `rollbacks`, `consecutive_rollbacks`, `ratchet_regressed`. |
| `usage` | the run's totals: `total`, `worker`, `ruler` — each `{tokens, cost_usd, cost_source}` (see [usage](#usage-tokens-and-cost)). |
| `session_log` | every session that made an agent call, in order: `{session, step, usage: [{role, agent, model, tokens, cost_usd, cost_source}]}`. Session `0` is the baseline pass (its rubric evaluators); `step` is empty there. One line per role and model: `worker` is the session's agent, `ruler` the rubric evaluators and the summarizer. |
| `waiting` | a wait the loop was in when it ended — `{reason: "rate_limit", agent, until}` (`until`: epoch seconds) — else `null`. See [rate limits](#rate-limits--wait-wake-resume). |

Each evaluator's entry also has `ratchet`: `{reference, direction, tolerance, tolerance_pct}` for a
ratcheted evaluator (`reference` = its value at the last kept attempt, or the seed), `null` otherwise. `last`
is `null` only for an evaluator that never ran — an unmet evaluator reports its evaluation.

#### Usage: tokens and cost

rlt runs the agents, so it records what each call **reported** — never an estimate, never the
configured model:

| field | meaning |
|---|---|
| `model` | the model the agent says it ran (Claude: `system`/`init`, or `modelUsage` on a one-shot; Copilot: `data.model`, the model `auto` resolved to). `null` when the agent never names it (Codex). |
| `tokens` | `input` (uncached prompt), `output`, `cache_write` (prompt written to the cache), `cache_read` (prompt served from it). The four do not overlap. A kind the agent does not report is `null`, not `0`: Copilot reports `output` only; Codex has no `cache_write`. In a sum, a kind is `null` only if no call reported it. |
| `cost_usd` | dollars as the agent priced itself — the API-equivalent price, not a subscription bill. Only Claude reports one. |
| `cost_source` | `reported` (every call in the figure priced itself) · `partial` (some did — `cost_usd` is their sum, a lower bound) · `unknown` (none did — `cost_usd` is `null`). |

Recording usage never caps a run. `rlt history --json` carries the same `usage` totals for every
run; `rlt status --json` shows them live.

**Outcome precedence** — when several hold at the end of one session: `error` > `stopped` > `done` >
`aborted`.

**Guarantees.**
- Written **atomically** (temp file, fsync, rename): a partial report is never readable.
- Deleted when a run **starts**, so a report on disk is always the latest run's — never a stale one.
- A refused start (bad config, unknown `--base-branch`, dirty tree) still writes an `error` report.
  So does a panic. If the report cannot be written, `rlt run` exits **1** with the reason on stderr.
- **SIGKILL, an OOM kill or a power cut leave no report.** A consumer MUST treat a missing report as
  `outcome: error`.
- The schema is published at [`docs/schemas/report.v5.json`](schemas/report.v5.json). Any change to
  the shape bumps `schema_version` and ships a new file. Earlier versions are
  superseded and no longer published: v2 added `detectors`, `usage`, `session_log`, `waiting`, each evaluator's `ratchet` and each
  open ask's `options`; v3 adds `session` (`{rlt_version, setting_sources, user_env}`: how the run's agent
  sessions were set up, `user_env` as key names only; `null` for a run that ended before it started); v4 is the
  rename to Relentless (`rlt_version`); v5 is the rename to evaluators, evaluations, attempts, gates and repair
  (`evaluators`, `evaluator`, `evaluation`).

### The live status: `rlt status --json`

Where a run stands **now**, for a program watching it from another process (`rlt --project <dir>
status --json`). It is cheap: it reads the snapshot the loop publishes, the ask ledger and
`run.pid`, and never runs an evaluator. Its field names are the report's wherever the two say the same
thing, so one parser reads both. Schema: [`docs/schemas/status.v3.json`](schemas/status.v3.json).
Exit 1 with a hint when no run has ever published a snapshot in the project.

| field | meaning |
|---|---|
| `schema_version` · `rlt_version` · `run_id` · `project` | identity. `run_id` is the one the report will carry. |
| `running` | a loop process is alive for this project right now. |
| `finished` · `stop_reason` | the run published its ending, and why (`null` while it runs). Neither `running` nor `finished`: it was killed. |
| `phase` | where the loop is: `starting` · `inject` · `run` · `evaluate` · `attempt` · `backoff` · `staging` · `done`. |
| `current_step` | `{name, agent, model}` of the atom being run (`model` is what rlt asked for, `null` = the agent's default); `null` before the first. |
| `session` · `lifetime_session` | the session number in this run, and across every run of the project. |
| `time` · `sessions` | as in the report; `time` ticks while the run is alive. |
| `evaluators` | by name: `last` (latest evaluation, `null` until it ran), `in_dod` (counted toward the top-level `until`), `ratchet` (as in the report). |
| `detectors` · `open_asks` | as in the report (`open_asks` with `options`). |
| `usage` | the running totals `total` / `worker` / `ruler`. The per-session breakdown is in the report. |
| `waiting` | `{reason, agent, until}` while the loop waits before its next session — an agent's rate limit (`reason: "rate_limit"`, `until` the reset in epoch seconds or `null`) — else `null`. |
| `paths` | as in the report. |

Values change between two reads only at stage boundaries (and `time` continuously): the loop
publishes on every stage change, and a worker session's usage lands when the session ends.

`rlt status` without `--json` is for humans, and its text changes without notice.

### Environment overrides (CI-friendly)

These override the workflow file at load time:

| env var | overrides |
|---|---|
| `RLT_MODEL` | the `worker` role's model (not an atom on another role) |
| `RLT_COST_TOTAL` | `limits.cost` |
| `RLT_TOKEN_BUDGET` | `limits.tokens` |
| `RLT_HEARTBEAT_SECS`, `RLT_WATCHDOG_IDLE_SECS`, `RLT_WATCHDOG_CPU_GRACE`, `RLT_RATELIMIT_BACKOFF`, `RLT_MEMORY_MAX_KB`, `RLT_MEMORY_INJECT_KB` | the matching top-level keys |

## Phases and the run

A term whose top level is a `seq` of phases: phases of atoms (a script, an agent's work verified by its postcondition and
a critic, a human's gate, a condition made outside the run, an exam, a skipped place) and the combinators around them
(`when`, `each`, `par`, `choice`). The executor runs each atom on the blocks of
[`relentless::workflow`](RUST_API.md#workflow-building-blocks-relentlessworkflow): every atom is a call of a block that
already exists. **The YAML has no logic of its own** — no expressions beyond conditions, no variables beyond the ones
listed here; real logic is a script or a Rust program.

What this section describes holds for every term; it matters most for a flow of atoms in order, each verified, with humans
at gates. One job repeated until verified is [a goal over named atoms](#a-goal-over-named-atoms).

```
rlt run <file> <project> [--resume] [--from <step>] [--note <text> | --note-file <f> [--decided]]
                         [--reset] [--until <step>] [--reentries <n>]
rlt check <file>               # validate the file; exit 1 on any problem
rlt show <file> --list         # the numbered steps as JSON
rlt show <file> --overview [--columns desc,done] [--only-with done]   # a Markdown table per phase from the steps' `meta`
```

`examples/process.yaml` (its files in `examples/process/`) is a complete, commented example (it is also what the test suite runs).

### Identity, numbers and names

An atom is **its id** (`lower-case-with-dashes`) everywhere: the history, `refs/rlt/before/<key>`, the repair's count,
`--from`, `skip`, settings. **Numbers are computed from position**, never written: a phase's number is its index, an atom's step
`<phase>.<k>` (every atom counts; an `each`'s children are numbered in its place), a gate's name `G<k>` by its place
among the gates. Reordering, adding or removing a phase or an atom changes numbers and nothing else: prompts and
scripts name other atoms' steps as `{{ step.<id> }}` (`3.4 As-is architecture`) and gates as `{{ gate.<id> }}` (`G2`).

An atom's **label** is `<number> <name>`; a gate's `<number> G<k> <name>`; an instance of an `each`'s child
`<number>-<item> <name>` with the key `<id>-<item>`. The run record's entries carry `step` (the label, the run's position) and `id` (the key).
An atom without a `name` is called by its id.

`--from` / `--until` take an id, a number (`3.4`), an instance key (`build-U1`) or an instance's number (`2.1-U1`); anything
else names the closest ids. `--from` a step the run never comes to halts it.

### The file

Every key but `workflow` is optional; an omitted feature is off. Unknown keys are errors.

```yaml
vars: { app: app }                    # {{ name }} everywhere; values may name {{ home }}, {{ env.NAME }}
vars_file: layout.yaml                # more variables from a YAML map (vars wins)
roles: { file: tools.yaml }           # in the project: worker and critic (agent, model, effort); or inline, see Roles
dirs: { prompts: prompts, reviews: evaluators }
defaults: { max: 1 }                  # every agent atom's settings unless its own say otherwise (below)
settings:
  project: settings.yaml              # the project's settings file (in the project)
  extra_keys: [other]                 # keys of that file rlt tolerates
  skip: [extras]                      # ids of phases or atoms kept in the order, not run
  quality: { definition: d, version: "1", min: 90, guide: prompts/quality.md, reports: evaluators/reports.py, scope: "{{ app }}" }
  models: { small: some-model }       # sizes a try of a `choice` may name
memory: { enabled: false }            # the run settings (see Run settings)
evaluator: { timeout: 3600 }
min_free_disk: 10GB
user_settings: false
user_env: false
preflight: true
invariant: { no_regression: false }   # false: annotate; true (default): roll back work that makes a met evaluator unmet
run:
  history: reports/steps.jsonl        # the step history: one entry per atom result (default rlt/private/steps.jsonl)
  own: [task.md]                      # files --reset never takes back
  start: [scripts/start.sh]           # before rlt opens the project; the last stdout line is logged
  config: run.yaml                    # `switched_off: { <id>: <why> }`, written by an atom
  bases_reset_when_changed: increment.yaml
  system_prompt: prompts/system.md
  brief:
    sections: [{ file: prompts/house-rules.md }]   # in every agent's brief; {{ this }}, {{ this.id }} …
    inputs: { always: [notes.md], max_file: 16000, max_all: 48000 }
  critic_scope: prompts/critic-scope.md            # {{ outputs }} is the atom's writes
  open_points: gates/open-points.md
  leftovers: true                     # end processes an atom left running
  evaluator_cache: { ignore: [notes.md] }
  hooks: { process: hooks.yaml, project: hooks.yaml }
  auto_note: scripts/waiting.sh       # stdout appended to an auto-approval's record
  commit_inputs: { branch: main, message: "Inputs at run start" }   # commit what the project folder holds, before the run
  declared: true                      # check the reads and writes atoms declare (below)
  scripts_runnable: [scripts-out]     # scripts an atom wrote under these folders can run (below)
evaluators:                           # declared evaluators (Evaluator declarations), named in a postcondition by their name
  tests: { command: "pytest -q", path: [.venv/bin] }
  parse: { metric: { id: syntax.parse_errors, scope: docs }, max: 0 }
deny: { inputs: [task.md] }           # named write-deny lists
repair:
  prompt: prompts/repair.md
  max: 3                              # re-entries and repairs per failed atom
  deny: [inputs]
  sections: [{ text: "…" }]
  trust: [{ failed_in: build, reenter: plan, except: [deploy] }]   # proposals that go ahead without a human
  checks: [scripts/fix-check.sh]      # a repair in place must pass these (below)
tools: { run: "scripts/tool.sh {{ item }} {tool}", commits: ["{{ app }}"], available: [codemod] }   # how a tool try runs
workflow: { seq: [ … ] }              # the phases
```

#### Phases and atoms

```yaml
workflow:
  seq:
  - id: build
    name: Build
    before: [scripts/index.sh]           # when the run enters the phase
    after: [scripts/seal.sh]            # when it leaves it
    seq: [ … ]                        # its atoms
```

Every atom has an `id` and optionally a `name`, and takes:

| key | meaning |
|---|---|
| `deny` | write-deny entries: a name of the top-level `deny:` or a glob |
| `before`, `after` | commands before the atom and after it is done (neither for a skipped atom or one before `--from`); a failure fails the atom |
| `reads`, `writes` | what it reads and writes (git pathspecs, `{{ item }}` filled in per item): after a re-entry, an atom whose read set didn't change is [refreshed](#re-entry-and-refresh); the hooks get its `writes` |
| `constraints` | text for the repair's brief when this atom fails, beside the atom's rubric |
| `meta` | free-form, ignored by rlt, handed through by `rlt show --list` (descriptions for docs and slides) and shown by `rlt show --overview`: a row per atom with a `meta`, a column per key (`--columns` chooses and orders them; `--only-with <key>` keeps the atoms that have it) |

`{ when: <condition(s)>, do: <atom> }` around an atom: an expression over evaluators, or a command (its first word a
script path, `scripts/has.sh ui`) met on exit 0, or a list that must all hold (the first unmet one decides). Without
`otherwise` an atom that does not apply is skipped, recorded `skipped` with the reason; with `otherwise` the other branch
runs. An atom before `--from` counts as applying.

#### Atoms and combinators

| term | what runs | keys |
|---|---|---|
| `script` | a script: it does the work and gives the evaluation | `run` |
| `task` | an agent's work, its postcondition, its critic, through its tries | `prompt` (a file; default `<dirs.prompts>/<id>.md` when it exists, else no task text), `postcondition`, `review` (`true` = `<dirs.reviews>/<id>-review.md`, or a path), `max` (rounds, default 2), `sections`, `quality`, `on_fail`, `worker`, `critic`, `tools`, `first`, `note`, `retry`, `timeout` |
| `gate` | a human approves a document | `prepare`, `doc`, `question`, `owner`, `go_live` |
| `each` | its `do` once per item of a file | `each: { file, list, items, key }`, `lanes`, `do` (an atom, or a `seq` of them) |
| `par` | its items at once, as lanes | `par: [atoms]`, `lanes` (optional) |
| `choice` | ordered tries, each an attempt | any terms; tasks that all share one `id` are one task's tries: the first is the atom, each later one sets `worker` and `max` |
| `exam` | an examinee, a postcondition, a grader, a repairer, in rounds | see below |
| `condition` | nothing: a condition made true outside the run, numbered and listed; with a postcondition, met when its checks hold now | — |
| `skip` | nothing: an atom not built yet, numbered, in the order (`--until` may name it) | — |

**Commands** are shell commands in the project; a first word with a `/` is a path in the workflow's folder. Every
script gets `RLT_STEP` (the key), `RLT_STEP_LABEL`, `RLT_PROCESS_HOME` and, in an `each`, `RLT_ITEM`. A check prints a
evaluation JSON as its last line. A postcondition entry is an evaluator's name (declared under `evaluators:`), a command,
or `{ run, name, when: last }` (`last`: only the last item's instance of an `each` runs it). Check evaluators are named
after the atom and the command unless `name` is given; every script check goes through the evaluator cache.

**Sections** (`sections:`) are `{ text }`, `{ file }` (read and rendered) or `{ run }` (a command's output, run when the
brief is built). An atom's own sections are appended to its task (the critic sees them); the run's `brief.sections`, the
small input files and the project's note are the worker's only.

**`task`** — An agent atom in order: after a re-entry, the [refresh check](#re-entry-and-refresh); `first` does what it can; the worker's brief gets what is new first, then the task, the sections, the critic's
rubric and the postcondition; the postcondition, then the critic. A critic's point left after its round is kept for the next
gate (`run.open_points`). `quality: true` adds rlt's score evaluator on the files changed since the atom's base. `on_fail`
runs when the atom ends the run unmet, before the error goes on (a deployment it left up is taken down). One round of
work after an unmet postcondition is recorded as `round`.

**`gate`** — `prepare` writes `doc`; `question` asks about it. The humans write decisions into
`<dir of doc>/<id>-decisions.md` first. A yes with new lines there re-enters `owner` with them as a decided note, which leads
the owner's brief. A gate in the project's
`auto_approve` (by id, by `G<k>` name, or `all`, which never covers a `go_live` one) is approved by the run, its record
saying what waits for the humans (`run.auto_note`).

**`each`** — `each.file` (in the project) holds a list of maps (`items`, default `units`) each with a `key` field
(default `id`); `list` names the key holding the order. An item's fields are `{{ item.<field> }}`, the item as YAML
`{{ item.yaml }}`; `{{ before }}` and `{{ base }}` are the instance's refs. A run that starts after the loop, in a project
without the file yet, skips it.

#### Parallel lanes

`lanes: { max: 4, fail_fast: false, seed: [node_modules/] }` on an `each` runs its items at once, as **lanes**. Without it
nothing changes: the items run one after another. With it the `each` always runs in lanes, even at `max: 1`.

```yaml
- each: { file: plan.yaml, key: id }
  id: units
  name: The units
  lanes: { max: 4 }
  do: { seq: [ … ] }
```

A lane is one item's atoms, run by an executor of its own on a thread of its own (or on a [`lanes.target`](#where-lanes-run)):

- **A worktree of its own**, `<project>/rlt/private/lanes/<each>-<key>/` (a linked worktree of the repository; the lane's project
  folder is the worktree plus the project's path inside the repository), on a branch of its own cut from the run's `HEAD`:
  `rlt/<project>/lane-<each>-<key>`, with its sessions as `rlt/<project>-<each>-<key>/session-N`. Item keys are made safe for
  these names (every character that isn't a letter, a digit, `_` or `-` becomes `-`); two keys that become one are refused at the
  start, naming both.
- **What a lane has of the run:** the files git holds, `rlt/state/` (the workers' memory) and the `seed` paths (ignored or
  untracked files the atoms need, such as dependencies). Input files the run holds untracked are not in a lane: list them in `seed`
  or commit them (`run.commit_inputs`). The run's tree must be clean when the lanes start; the run commits the ignore rules
  (`.gitignore`) itself first.
- **The append-only files** (`run.history`, `run.notes`, `run.open_points`) are private to a lane while it runs: it starts with a copy,
  and the run appends what the lane added when it joins the lane, so the join never conflicts on them. An atom that writes another
  shared tracked file from every lane makes the join conflict: give each item files of its own.

**The run while its lanes work.** It starts lanes in item order, up to `max` at once, and about every half second:

- forwards `rlt send` (`stop`, `pause`, `resume`, `inject`, `wake`, …) to every lane, through each lane's own bus: a stop ends every
  lane at its next session boundary, and the run ends stopped (exit 5); a pause also holds back lanes not yet started;
- mirrors the lanes' asks into its own ledger as `<key>:<id>` (so `rlt answer`, `status` and `serve` see them) and sends the
  answers back;
- publishes the lanes (`rlt/private/lanes.json`), which `rlt status` shows as a table (key, state, atom, tokens, time).

A rate limit one lane meets closes the attempt for that agent: no lane starts a session of it before the reset. The tokens and
dollars every lane spends are added up and count toward the run's ceilings (`limits`). A lane that fails with `fail_fast: true` stops the running lanes and
starts no more; with `false` the others finish.

**The join.** When the lanes have ended the run joins them **in item order**: for each lane up to the first that did not end
done, `git merge --no-ff` of its branch into the run's branch (subject `rlt: join <id> <key>`; a lane whose tip the run holds
already is only recorded), takes back what the lane kept apart, records the lane in the run's history (kind `lane`) and removes
its worktree and branch. **A conflict** is aborted and fails the `each`, naming the lane, the files and the fix: merge the lane's
branch by hand, then `--resume`. A lane that failed keeps its worktree for the diagnosis and the resume; the lanes after it are
not joined yet, so the order stays strict, even when they succeeded.

**Resume.** `--resume` skips the lanes already joined (`rlt/private/lanes.jsonl`), resumes a lane whose worktree exists from its own
ledger, and starts the others. The end state is the one an uninterrupted run gives. A repair's request to re-enter, made in a lane, is
handed to the run after the join: it ends and starts again at the atom named (the earliest among the lanes' requests); a spent
limit ends it with exit 6.

**What `rlt check` refuses** in a parallel `each`: `lanes.max: 0`, a gate (a lane has no one to answer it), and an `each` inside
it. At the start the run refuses a project that isn't in a git repository, uncommitted changes, and keys that clash. Time and
processes: each lane ends only the processes its own atoms left running (`run.leftovers`).

#### Different atoms at once

A **`par`** runs its items at once, each as a lane: a worktree of its own, a branch of its own, an executor
of its own on a thread of its own, joined in the order the children are listed. It is the way to say "write the guide and
the slides at the same time".

```yaml
- par:
  - { task: { id: guide,  name: Write the guide } }
  - { task: { id: slides, name: Write the slides } }
  id: docs
  name: The docs
  lanes: { max: 2 }                 # optional: without it every item runs at once
```

It is a parallel `each` whose lanes are its children instead of the items of a list, and everything above holds: the lanes' files,
the run's forwarding of `rlt send`, the join in order, a failed lane that keeps its worktree, `--resume` that runs only what is left,
`lanes.target` for lanes elsewhere. `lanes` takes the same keys (`max`, `fail_fast`, `seed`, `target`). A child's `when:`
is read inside its lane: a child that is skipped ends its lane done with nothing to merge. The children are numbered and listed like
an `each`'s (`1.1`, `1.2`), and `--from` naming a child runs that child (its siblings are neither before nor after it). Inside an
`each` (which runs sequentially) a `par` runs once per item, and each of its lanes has the item.

`rlt check` refuses what a lane can't do: a gate, `lanes.max: 0`, and anything parallel inside it (a `par` or an `each`
with `lanes`). A Rust term's `par` (`a & b`) runs on the same lanes ([RUST_API.md](RUST_API.md#parallel-work-lanes)).
`examples/parallel-steps.yaml` runs it without tokens.

#### Where lanes run

By default a lane is a thread of the run, in a linked worktree. `lanes.target` runs the lanes somewhere else:

| `kind` | where | settings |
|---|---|---|
| `local` | a thread of this process (the default) | |
| `container` | a container: the reference image runs `rlt lane` on the lane's clone, mounted at `/lane` | `image` (default `rlt-claude:<version>`: `rlt images build`), `network`, `pass_env` |
| `ssh` | another machine over ssh | `host`, `dir` (required), `user`, `rlt` (the binary there, default `rlt`), `ssh_options`, `pass_env` |
| `command` | your own launcher: a cloud VM, a cluster job, a disposable machine | `launch`, `poll`, `fetch` (required), `kill`, `pass_env` |

```yaml
lanes:
  max: 2
  target: { kind: ssh, host: build-box, user: deploy, dir: /srv/rlt, rlt: ~/.local/bin/rlt, pass_env: [ANTHROPIC_API_KEY] }
```

**The contract**, which every target keeps (the `command` target is the plug-in point for anything else):

- A lane that doesn't run in this process works on a **standalone clone** of the project at `rlt/private/lanes/<each>-<key>/` (the
  project must be at the root of its repository), carrying the run's git identity, the `seed` paths, the workers' memory, a copy of
  the process's home (`rlt/private/lane-home/`) and the lane's spec (`rlt/private/lane-spec.json`).
- `rlt lane --spec rlt/private/lane-spec.json`, run in the clone wherever the target started it, is the lane: the same atoms a thread
  would run. It leaves `rlt/private/lane-result.json` (`ok`, `error`, `stopped`, the repair's re-entry request) and its commits.
- The commands are templates with `{lane_dir}` (the clone, quoted), `{key}` and `{lane}` (its folder name), run by a shell in the
  project's folder with `RLT_LANE_DIR` and `RLT_LANE_KEY` set: `launch` starts the lane **detached** and returns; `poll` exits 0
  when it has ended and 1 while it runs (anything else is tried again, five times in a row end the lane as failed); `kill` ends it
  (run once when the operator stops the run); `fetch` brings the clone back into `{lane_dir}` when it has ended. A resumed run does
  not launch a lane it launched: it polls it again.
- The run then fetches the lane's branch from the clone and joins it as it joins any lane. The operator's `stop` reaches a
  remote lane as `kill`; `pause`, `inject` and the rate-limit barrier don't cross machines, and a remote lane's spend is not counted
  live.

**The built-in targets** write the four commands for you. `ssh` sends the clone as a tar stream, starts `rlt lane` there with
`setsid` where there is one and SIGHUP ignored (so a dropped connection does not end it, on macOS hosts too, which have no `setsid` and where `nohup` does not keep it alive; its log and pid are in `rlt/private/` of the remote clone), polls the
result file, and brings the clone back as a tar stream; `rlt install-remote <host>` installs `rlt` there. `container` runs
`docker run -d` on the image with the clone mounted; the container's state says when it ended. **Credentials** (`pass_env`) are
passed by name: for `container` docker reads the value from this process's environment; for `ssh` the values go in a file of mode 0600
inside the stream, which the lane's shell sources and removes; they are never on a command line or in a log. A key reaches a
remote machine only this way or through the machine's own login. **On a macOS host the machine's own login is in the keychain, which an
ssh session cannot read** (`claude` there says "Not logged in"): pass `CLAUDE_CODE_OAUTH_TOKEN` (made by `claude setup-token`) or an API key by name. Recipes for a plain ssh launcher and for a cloud VM through a
provider's CLI are in [recipes/](recipes/).

A remote `DOCKER_HOST` is not supported for the per-session container tier (`isolation: container`): the engine must see the project's
path. Lane targets are the supported way to run elsewhere. `rlt doctor --containers` says which engine and images there are.

`examples/parallel.yaml` runs eight units at four lanes without tokens.

**`exam`** — its `postcondition` runs first each round; `examinee` (`prompt`, `sections`, `deny`) answers on a fresh copy of what it
may read; `answers` is a check of its result; `grader` is a rubric; `repairer` fixes what the round found (and gets the
evaluators to run and a disputes file); `fresh` lists files removed before each round; `findings_ids: { file, lists }` tells
rounds apart by the ids an evaluation names (the same set twice is a stall: the atom fails); `rounds` (default 5);
`dispute: { reenter: <id> }` sends the run to that atom once when the repairer disputes a finding; a second dispute fails.

#### Settings

Per atom, highest first: the project's settings file (`steps.<id>`, then `defaults`), the atom's own keys, the workflow
file's `defaults`. Keys: `worker {agent, model, effort}`, `critic` (`false`, `true` or a role), `max` (in the project's
file: `repairs`), `reads`/`writes` (in the project's file: `inputs`/`outputs`), `tools`, `first` (a command), `note`,
`retry` (a policy for a worker session that failed for no fault of the work, or `false`; [Retries and
timeouts](#retries-and-timeouts)) and `timeout` (the longest one try may run, e.g. `45m`). The project's file (project
data, not a workflow file: its spelling is its own) also has `choice`, `skip` (replacing the process's), `quality`,
`models`, `managed` (tools a decider may pick besides `tools.available`) and `auto_approve`. Unknown keys are errors;
every id and name it uses must exist in the process.

A **`choice`** of tasks that all share one `id` is one task's tries, first to last: in the workflow file the first is the
atom, each later one sets `worker` and `max`; in the project's file `choice: [{ mode: once | dcr | dccr | converge, model, effort, agent, repairs,
max }, { tool: <name> }, agent]` — a tool try runs `tools.run` (an evaluation with `value: 0` means no tool applied:
recorded `n/a`), `agent` lets a cheap agent pick the next try. The first try that meets the atom's postcondition and
critic ends it; the last fails into the repair. A re-entry with a note starts one try higher.

#### The repair, hooks, the cache

A failed atom goes to the repair (`repair`): an agent that finds the cause, repairs it in place or proposes a
re-entry (`reenter`, an id) or escalates. The limit holds per failed atom and survives restarts; a spent limit exits **6**. Without `repair:` a failed atom halts
the run (exit 3).
`trust` rules let a proposal go ahead without a human. **`checks`** are commands run like an atom's evaluators (in the project, a
evaluation JSON as the last line) after a repair in place that met the failed atom again; they get `RLT_STEP` (the failed
atom's id), `RLT_STEP_KEY`, `RLT_STEP_LABEL`, `RLT_PROCESS_HOME` and `RLT_FIX_BASE` (the commit before the repair; across
attempts at one failure, the commit before the first). An unmet evaluation means the repair is not accepted: the attempt
counts against `max`, the evaluation is recorded (kind `hook`, `repair check <name>: …`) and goes into the next
attempt's brief as the failure. The change stays in the tree for the next attempt to correct. A hooks file has `step:`, `steps: { <id>: … }` and
`phases: { <id>: … }`, each `before`/`after`: scripts that run around every atom or phase and print an evaluation; the project's
file adds to the process's.

`rlt cached [--ignore <path>]… -- <command>…` (`--content` prints the project's content hash instead, for a caller that keeps its own results by content; the process wraps script checks in it) answers a met evaluation from an earlier
run of the same check on exactly the same project content; unmet evaluations are never cached.

#### A stopped session's work

A session cut short (a rate limit, an interrupt, a crash) is never verified or merged, but its work is kept: on a partial ref
(`refs/rlt/partial/<run>/<session>`), or on its session branch, which the next run parks as
`<prefix>/<project>/orphaned-<ts>/session-<N>`. rlt notes which atom a session belonged to when it cuts the branch or saves
the ref (the atom's name, the key a `--from` takes) in the repository's config (`branch.<name>.rlt-step`,
`rlt-partial.<ref>.step`), since the ledger records an atom only once it has ended. When an agent atom starts, or is
re-entered, and such a ref holds work of a session of the same atom, its brief gets a section **`## Work a stopped session
left`**: the ref, the commit it stands on, `git diff --stat` against it (at most 40 lines), and how to take what holds
(`git diff <base> <ref>`, `git show <ref>:<path>`, `git checkout <ref> -- <path>`). At most the three newest refs are named;
a ref whose files HEAD already has as the session left them is not. rlt never merges it itself; a session branch or
ref made before rlt noted the atom is not found.

#### What every run needs

- **Declared evaluators** (`evaluators:`): a postcondition names one by its name (or `{ evaluator: <name>, … }`), a hooks
  entry as `{ evaluator: <name> }`, next to plain commands
  ([Evaluator declarations](#evaluator-declarations)): a `metric:` or `score:` over swe-metrics with its `max:`/`min:`, a
  **`command:`** or a `template:`.
- **Yielding checks** (`yield_after: n`, an agent atom's check): it decides the atom for its first `n` unmet evaluations (or until one repeats), then reads
  like an observe-only check and its reason goes to `run.open_points` for the next gate. See [Evaluators that yield](#evaluators-that-yield--yield_after).
- **Observe-only checks and inline evaluators** (`observe`, `inline`): a check that is a map takes `observe: true` (it runs and is recorded,
  but never decides: for calibrating a new check) and `inline: true` or `inline: { max_blocks: n }` (it also runs when the worker, Claude
  Code, tries to stop, and one that is not met sends it back to work in the same session; the atom's own run of the check is still the
  contract), e.g. `postcondition: [{ run: scripts/check.sh, inline: true }, { evaluator: parse, observe: true }]`. `rlt check` refuses both on one
  check, and `inline` on a `template:` evaluator. See [Observe-only evaluators](#observe-only-evaluators--observe) and
  [Inline evaluators](#inline-evaluators--inline).
- **Declared reads and writes** (`run.declared: true`): before an atom, every path it reads (`reads`) that an
  earlier atom of this run (a met `done`, `tool`, `unchanged` or `refreshed` entry of the record) writes (`writes`) exists; after it,
  every path it writes exists. Globs and paths with names only an atom knows (`{{ item }}`) are left out, an instance of
  an `each`'s child takes its child's declaration. The evaluations are `declared-inputs` and `declared-outputs`, recorded as
  hooks are.
- **Scripts that can run** (`run.scripts_runnable: [<folder>, …]`): after an atom, every file it changed or added under
  those folders (since `refs/rlt/before/<key>`; all of them without a mark) that starts with `#!` is executable, and every
  shell script (`.sh`, or a `#!` line ending in `sh` or `bash`) passes `sh -n` (`bash -n`).
- **Inputs committed** (`run.commit_inputs`): before rlt opens the project, the project is switched to `branch` (a failure
  stops the run, exit 1, with the reason, as a failing `run.start` command does) and everything its folder holds is
  committed with `message`, unless nothing changed; once more after the `run.start` commands. The run's first record entry
  (kind `start`) says which workflow ran: `workflow commit <HEAD of the workflow's folder>` with ` with uncommitted changes`
  where its checkout has some, or `workflow folder not in git`; the line is printed too.
- **History**: `rlt history` lists the runs with their usage like any other.

#### Templates

`{{ name }}` in the file's strings and in the files it reads is filled in from: `vars`/`vars_file`, `home`, `project`,
`step.<id>`, `step.<id>.number`, `step.<id>.name`, `gate.<id>`, `phase.<id>` (`phase.<id>.number`, `.name`); in an atom's strings also `this`, `this.id`, `this.key`,
`this.name`, `this.number`, and in an `each` `item`, `item.yaml`, `item.<field>`, `before`, `base`; in `vars` values
`env.NAME`. In the file's own strings an unknown name is an error; a prompt's own template language (`{{ a.b }}`) is
left alone unless the name is `step.…`/`gate.…`/`phase.…`, which `rlt check` verifies (`phase.…` too).

#### Standing texts

Defaults embedded in the binary apply when the workflow file sets nothing; a text it names **replaces** the default, and
`{ append: <file> }` follows it:

| key | default | notes |
|---|---|---|
| `run.system_prompt` | the worker's brief is `rlt/private/INSTRUCTIONS.md`: read it first, all of it; the final message is one line | `<file>` replaces, `{ append: <file> }` adds |
| `repair.checks` | commands that verify a repair in place (above); none by default | optional |
| `repair.prompt` | the goal, how to find the cause (the record, `git log`), what it never changes (checks, process, decisions), the answer's form (`fixed`, `reenter <step id>`, `escalate`), a flaky failure | the repair exists where `repair:` is set |
| `run.critic_scope` | review only this atom's outputs (`{{ outputs }}`); never an input, a human's approval, or a requirement nobody stated | |
| `run.notes: <file>` | a brief section: read the notes file first; at the end write your own section `## <step id>` of at most five lines; a check after the atom is unmet when it has more (`notes section of <id> has N lines, at most 5`) | no default: off without the key |
| `run.brief.shared_machine: true` | a section: other runs share this machine: your own temp folder, end only processes you started, by their PID | off by default |
| `settings.quality.guide` | the guide file's `{table}` is filled with the score definition's hard limits and parts (`swe-metrics score --describe`), as the `score` evaluator scores | with `{min}`, `{definition}`, `{version}`, `{since}`, `{reports}` |

`rlt show <file> --brief <step> <project>` prints the process's parts of what an atom's worker and critic get, without
running anything: the system prompt, the worker's prompt, the standing sections, the atom's sections, the quality guide, the
critic's scope and rubric (a section's command isn't run); `--brief repair <project>` prints the repair's prompt.

#### Reports — `rlt show --report`

`rlt show <file> --report map|timeline|profile <project> [--json]` (`--since <epoch>`: only the record from then on; `--current <step>` and `--stopped`: what a caller knows better than `state.json`; `--log <driver log>`: the tool calls of the sessions, for the profile) reads what a run left (the record, `rlt/private/calls*.jsonl`,
`asks.jsonl`, `report.json`, `state.json`) and prints it as text, or with `--json` as one JSON document:

- **map**: `{phases: [{n, id, name, off, steps: [{id, n, name, kind, state, runs, failures, rounds, answer, item?, extra: {}}]}], current, ended}`.
  An atom's `state` is `done`, `after_rounds` (met after a round of work), `again` (run again after a re-entry, a second result or a failed
  attempt), `failed`, `skipped`, `off` (the settings' `skip`, the run configuration's `switched_off`, or `condition`/`skip` atoms),
  `running`, `ahead` (not yet reached by a live or stopped run), `notrun` (an ended run never reached it); a gate's `answer`
  is `yes`, `no` or `auto`. An `each`'s atoms appear once per item (`<id>-<item>`). A resumed run's replay is not a second run.
- **timeline**: a row per atom result (`minutes` since the result before it, `paused` between launches, `rounds`), and `wall`,
  `waiting` (for humans), `paused`, `rounds`, `repair` (the repair's calls), `gates_asked`.
- **profile**: per atom its parts (`parts`: do, check, critique, round, hooks, repair, human) with their time on the run's
  axis, evaluation and cost; `segments` for the time axis; `used` (agent and model per session, from `report.json`); `files.outputs`
  (what the atom's commit changed); and `tokens`, `cost`, `repair`, `map`, `pending` (the running atom's parts).

`steps[].extra` is left empty: a caller merges its own facts there (a waived attempt's "unmeasured"), or the process's
`ui.overlay` does (below). `rlt serve` answers `GET /api/process?report=map|timeline|profile` (404 when the project ran no
process: `rlt run` notes a process's file in `rlt/private/process.json`), the web UI has a page for it (`/process`), and
`rlt status` prints the running atom and phase.

#### The web UI of a process

`rlt serve --projects <folder> --process <file>` serves the projects of a folder (each request names one with `?p=<name>`;
the projects listed are those that ran a process) and starts new runs with `<file>`; a project's own run keeps the file it
last ran. The page (`/process`) lists the projects, makes a new one from the process's form, and for one project shows
the controls (Start fresh, Resume, Stop), the gates waiting for a human with their document, the reviewers' open
points and the decisions so far, while it runs what it does now (its atom, agent, current activity, how long it has
been quiet), the session's activity and the critics' last evaluations, and the map and profile. Each action is what a human does in the terminal:

| Endpoint | Does |
|---|---|
| `POST /api/run {action}` | `start`: `rlt run <file> <project>` in the background (output in `rlt/private/run.log`); `resume`: the same with `--resume`; `stop`: SIGTERM to the run (its session is interrupted, `resume` continues). 409 when a run is alive (start, resume) or none is (stop). |
| `GET /api/gate` | while a run is alive: each open ask whose question names a gate's decisions file, with `step`, `doc`, `document`, `decisions_file`, `decisions`, `open_points_file`, `open_points` |
| `POST /api/answer {id, value, decisions?}` | the decisions, one list item per line, are appended to the gate's decisions file, then the ask is answered |
| `GET /api/activity?after=<byte>` | what the workers did since that byte of `rlt/private/activity.jsonl`: `{events, next, reset}` (`reset` when the file is shorter than `after`: a new run); a half-written last line waits for the next call |
| `GET /api/map` | the process's `ui.map` as two graphs and the trace between them: `{configured, peek, before, after, trace}`, each side `{building, graph}` with `graph` `{engine, nodes, edges}` (`engine` is `graphify`, or `tree` where Graphify is not on the PATH); 404 where the process declares no `ui.map` |
| `GET /api/file?path=&from=&to=` | up to 80 lines of a file of the map's folders, `{path, from, lines}`: for the page's code view; 404 for any other file (a link out of the folders included), 403 where `ui.map.peek` is `false` |
| `GET /api/reviews` | the critics' last eight evaluations (`<step>-review` in `rlt/private/evaluations.jsonl`), with `step`, `evaluator`, `met`, `rationale`, `ts` |
| `GET /api/projects`, `GET /api/ui`, `POST /api/projects {name, <fields>}` | the projects; the form; a new project made by the form's command, then its run started |

The workflow file's `ui:` section declares what the page shows beyond rlt's own report:

```yaml
ui:
  new_project:
    command: scripts/new-project.sh   # run with the new project's path; each field as RLT_FIELD_<NAME>; it creates the folder
    fields:
    - { name: task, label: The task, hint: what the run should build, required: true, kind: textarea }
    - { name: size, label: Size, kind: select, options: [small, large] }   # kind: text (default), textarea, select
  overlay: scripts/overlay.sh         # run in the project with <project> <kind>, the report's JSON on stdin
  map:                                # the live map page: the code the run reads, the code it writes
    before: [legacy]                  # folders of the project (a `{{ name }}` is filled in as everywhere in the file)
    after: ["{{ modernized }}"]       # the right graph, which starts empty and grows
    before_name: Legacy               # optional: what the two graphs are called on the page (default: before, after)
    after_name: Modernized
    trace: scripts/trace.sh           # optional: prints [{"before": "<path>", "after": "<path>"}] (what each file of `after` replaces)
    peek: true                        # show the code an agent reads and writes (default); false: only that it did
  brand: { file: ui/brand.yaml }      # the look of the pages, in a file of its own (rlt's own look without it)
```

The brand file (`ui.brand.file`, in the workflow's folder) holds the look: what a process says about its work stays out of it.

```yaml
name: Acme                # beside the logo
accent: "#a100ff"         # links, buttons, highlights (#rgb or #rrggbb, nothing else)
accent_dim: "#7500c0"     # behind a primary button; the accent when left out
logo: brand.svg           # png, svg, jpg or webp beside the brand file, at most 512 KB
```

`rlt check` reads it: a colour that is no hex colour, a logo that is no image or is missing is a problem.

The overlay prints `{"steps": {<step id>: {<key>: <value>}}, "run": {<key>: <value>}}`; rlt merges each atom's facts into its
`extra` (the map's and the profile's) and the run's into the report's `extra`, and the page shows them as key and value rows.
A few keys the page draws in its own way; rlt knows nothing of what they mean:

| where | key | the page shows it as |
| --- | --- | --- |
| an atom | `does`, `done` | the atom's "What it does" and "Done when" |
| an atom | `warnings` (a list of texts) | a ⚠ on the atom in the map, its text under the map, and in the atom's details |
| the run | `kpis` (`[{label, value, unit?}]`) | figures after the generic ones |
| the run | `notes` (a list of texts) | lines under "Where the time goes" |
| the run | `whatif` (`{title?, sub?, goal_s?, options: [{id, title, why?, saves: {<step name>: seconds}}]}`) | a panel of options the reader ticks; the projected run time, the time saved hatched on the time axis, and the options in each atom's details |

A failing overlay leaves the report as rlt made it, with `overlay_error`.

**The map's data.** Every worker session writes what it does to `rlt/private/activity.jsonl`, one JSON line per tool call or
message: `{ts_ms, session, step, agent, kind, paths, lines?, label, text?, snippet?, tokens?}`. `kind` is `read`, `edit`,
`write`, `run`, `search`, `tool`, `think` (the agent's own words, never its thinking) or `result`. `paths` are
project-relative: a path outside the project is dropped, and a shell command is credited with the project files it names
(a leading `cd` is followed; nothing is run). `snippet` is the new text of an edit or a write (at most 4 KB). A value that
looks like a credential (`token=…`, `password: …`, `Authorization: …`, `Bearer …`) is masked before it is written. The
file is private: a worker can't write it. Only a Claude worker records today; an agent whose stream names no tool calls
records nothing and the run is unaffected.
The graphs are built by Graphify (`graphify update`, AST only: no model, and no key for one is passed on) from a COPY of
each side's files in `rlt/state/map/<side>/src/`, in a thread of its own, at most every 20 s; without `graphify` on the
PATH a graph of the file tree stands in. Hidden folders, `node_modules`, `target`, `bin`, `obj`, `dist`, `build` and files
over 512 KB are left out. Not part of it: what the facts mean (a proposals
estimate, waived attempts, the roles an atom ran with) is the process's own.

`--resume` continues the run that was started last, with its arguments (`rlt/private/started.json`): also one a re-entry
started at an atom with its note.

#### Scenarios

`rlt run <file> --scenario <scenario.yaml>… --projects <dir> [--keep]` plays the process with scripted agents, no tokens:
each scenario names a project of `<dir>` (copied to a scratch folder, git history included), the `args` to run
(`--from`, `--until`, …), the `agents` (rules: `when` is a regex on the prompt; `write` files, a `run` shell command, an
`answer` file for an evaluator or critic) and the `answers` to asks (`ask` regex, `say`, `decisions` appended to the file the
question names). Agents are the `claude`/`codex` wrappers `rlt scripted-agent` serves; a rule's `run` sees
`$RLT_SCENARIO_PROMPT` (the prompt's file), and `RLT_SCENARIO` / `RLT_SCENARIO_LOG` name the scenario and its call log.
An ask no answer matches is answered no. `expect` checks the run: `record` (regexes in order over the history lines,
`{label:<id>}` is an atom's label), `never`, `sessions` (`<agent> <role>` lines), `files` (path → regex), `exit`. Prints
`PASS <name>` or `FAIL <name>: <what>` with the run's record and calls; exit 1 if any failed. Unix only.

#### Re-entry and refresh

A run **re-enters** at an atom with `--from <atom>` (with or without `--note`), when the repair proposes it and a human says
yes, and when a gate's yes adds a decision (`--from <owner> --decided`). The re-entry atom always runs; the atoms before it
don't. Every atom after it is **refreshed by its read set** — the algebra's `refresh(s) = u_s + ¬u_s·s`, where `u_s` is
"what `s` reads is unchanged since `s` was last met":

1. The atom declares `reads` (an atom without them reads everything and always runs; `defaults.reads` count for agent
   atoms only, a script or an exam declares its own), this run gave no result of it yet,
   the run is no `--reset`, and the record holds its last met result (`done`, `unchanged`, `tool`, `approval` or
   `refreshed`): the commit that result stands on.
2. Nothing under its `reads` **and its declared `writes`** differs between that commit and the project now: no file
   changed, added or deleted, committed or not (`git diff <commit>` and the files git doesn't ignore). The paths are
   rendered for the instance, so each item of an `each` is checked on its own. A changed `writes` means someone else changed
   the atom's result since it was met (a later atom, a human): it is no longer the atom's own, so it runs again. Writes
   it doesn't declare aren't watched; its postcondition is their only guard.
3. Its postcondition holds now: an agent's or an exam's checks (asked as conditions; not the critic, not the hooks — its
   result was reviewed when it was met); a script has none beyond its run (on the same reads it gives the same result);
   a gate's is the humans' yes, which stands (a gate's read set is its `reads`, else its `doc`, plus the open points
   when there are some). An agent whose instructions (its prompt file) changed since its result fails the check too.

All three hold: the atom doesn't run, is recorded `refreshed`, and counts as met. One fails: the atom is recorded `stale`
with why, then runs as usual — an agent whose reads changed gets them as a diff to adjust its result to (one that then
changes nothing, its checks met, is `unchanged`), an agent whose postcondition no longer holds its task whole. So in a
chain A → B → C (B reads A's output, C reads B's), re-entering at A with A's output unchanged refreshes B and C; with A's
output changed B runs again, and C only when B's output changed. `rlt show <file> --report timeline <project>` lists the
`refreshed` and `stale` lines; the map and the web process page show a refreshed atom as `refreshed`, one that ran again
after a failed check as `again`. `examples/refresh.yaml` plays it with scripted agents.

The executor applies the same rule to every term, read from a file or built in Rust, through the blocks it calls
(`Flow::task`, `Flow::script_atom`, `Flow::approval`).

#### Exit codes and the record

`0` done, `3` not met, blocked or halted (an escalation, a human's no, a failed `--from`, `abort_if`), `4` max sessions,
`5` stopped, `6` an atom's repair limit is spent, `7` free disk below `min_free_disk`, `1` an error. The history is JSON lines of `{step, id, kind, met, rationale, at, commit}`; kinds include `done`, `unchanged` (ran
again over its result and changed nothing), `refreshed`, `stale` (a refresh check that failed: the atom runs again), `tool`,
`skipped`, `approval`, `auto-approval`, `round` (an atom's own round of work), `try`, `n/a`, `repair`, `reentry`, `hook`.

### When it isn't the right tool

A workflow file composes rlt's blocks; beyond its conditions it can't branch on what the run learned, bound a loop by a
computed value or keep state in a variable. A flow that needs that is a Rust program on
[`relentless::workflow`](RUST_API.md#workflow-building-blocks-relentlessworkflow), the general case. A file and a Rust
program run on one executor, so a file's atoms carry over as they are.

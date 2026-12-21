# Different atoms at once

A `par` runs its items at once, each as a lane in a worktree of its own, and joins them in the order they
are listed. Here the guide and the slides are written by two agents at the same time; a script atom then collects both.

Run it on a project (a git repository holding `tools.yaml` and `agents/`; copy `projects/demo`):

```bash
rlt run examples/parallel-steps.yaml path/to/project
```

**Try it without tokens.** The writer is a script that sleeps two seconds, and a scenario plays the process around it:

```bash
rlt run examples/parallel-steps.yaml --scenario examples/parallel-steps/scenario.yaml --projects examples/parallel-steps/projects
```

`lanes: { max: 2 }` is optional (without it every item runs at once) and takes the same keys as a parallel `each`:
`max`, `fail_fast`, `seed` and `target`. Nothing parallel and no gate can be inside a lane. A Rust term's `par` runs on
the same lanes ([the Rust API](../../docs/RUST_API.md#parallel-work-lanes)).

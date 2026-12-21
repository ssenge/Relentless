# The docs

| Read | When you want to |
|---|---|
| [CONCEPTS.md](CONCEPTS.md) | understand the ideas: the algebra of workflows (atoms, combinators, contracts, conditions, modules), the Ralph loop, Loop Engineering, Graph Engineering, Agentic Workflows as Code |
| [GUIDE.md](GUIDE.md) | learn Relentless from the start: install, agents, evaluators, workflows, state and memory, the interfaces, the CLI |
| [RUST_API.md](RUST_API.md) | write a workflow in Rust, the general case: direct style, terms of `relentless::algebra`, the workflow blocks, forks, resume, gates, modules |
| [WORKFLOW_FILES.md](WORKFLOW_FILES.md) | write a workflow file, the YAML form of a term: every key, atoms and their contracts, combinators, evaluators, isolation, the repair, re-entry and refresh, modules, scenarios, the reports and their schemas |
| [BACKENDS.md](BACKENDS.md) | add a coding agent: the contract, the capability flags, fixtures, tests |
| [INSTALL.md](INSTALL.md) | install a binary, build from source, pin a version |
| [schemas/](schemas/) | the JSON Schemas of the run report, the live status, answers and the wiki lint |

Examples live in [`examples/`](../examples/), each workflow file beside the folder of its name: `hello.yaml` (a first
workflow with an agent atom and a gate, runnable without tokens), `hello-loop/` (the smallest loop: a goal `until` over
one atom), `process.yaml` (a full workflow with phases, scripts and prompts), `modules.yaml` (two modules and an import
with a slot), `refresh.yaml` (re-entry and refresh), `quality-gates/`, `p-vs-np/` and
the Rust programs (`fix_add.rs` direct style, `algebra.rs` a term, `graph.rs`, `forks.rs`).

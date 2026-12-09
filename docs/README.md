# The docs

| Read | When you want to |
|---|---|
| [GUIDE.md](GUIDE.md) | learn Relentless from the start: install, agents, verifiers, sequences, state and memory, the interfaces, the CLI |
| [RUST_API.md](RUST_API.md) | write a workflow in Rust, the general case: the driver, the workflow blocks, forks, resume, human asks |
| [WORKFLOW_FILES.md](WORKFLOW_FILES.md) | write a workflow file for the two cases YAML supports: a loop (steps, verifiers, isolation, the reports and their schemas) or a process (phases, step kinds, checks and reviews, ladders, the task force, re-entry, scenarios) |
| [BACKENDS.md](BACKENDS.md) | add a coding agent: the contract, the capability flags, fixtures, tests |
| [INSTALL.md](INSTALL.md) | install a binary, build from source, pin a version |
| [CONCEPTS.md](CONCEPTS.md) | understand the ideas: the Ralph loop, Loop Engineering, Graph Engineering, Agentic Workflows as Code |
| [schemas/](schemas/) | the JSON Schemas of the run report, the live status, answers and the wiki lint |

Examples live in [`examples/`](../examples/): `hello/` (a first process, runnable without tokens), `hello-loop/` (the
smallest loop file), `process/` (a full process file with its scripts and prompts), `quality-gates/`, `p-vs-np/` and
the Rust drivers.

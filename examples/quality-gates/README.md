# quality-gates — evaluators you declare instead of write

Most quality gates measure software: complexity, duplication, secrets, vulnerabilities. With
[swe-metrics](https://github.com/ssenge/swe-metrics) installed, such an evaluator is a few lines of
`rlt/loop.yaml` — no script that runs a tool and parses its output:

```yaml
evaluators:
  cc_max:  { metric: { id: "complexity.cyclomatic", stat: "max", tool: "lizard" }, max: 5 }
  quality: { score: { definition: "swe-default", version: "2" }, min: 70 }
```

`pricing.py` starts with one function of cyclomatic complexity 12, so `cc_max` is unmet and the worker
has something to refactor. Every session, rlt runs **one** `swe-metrics measure` that all six evaluators
share, keeps the report and the tools' SARIF as evidence under `rlt/private/evidence/`, scores the
session against the report of the last kept state, and rolls a session back if it makes `cc_p95` or
the score worse (the ratchet), or leaks a secret (the `secrets` invariant).

## Run it

```bash
cp -r examples/quality-gates /tmp/qg && cd /tmp/qg
git init -q -b main && printf 'rlt/state/\nrlt/private/\n' > .gitignore && git add -A && git commit -qm base
rlt check rlt/loop.yaml          # refuses if swe-metrics is missing or incompatible
rlt evaluate rlt/loop.yaml cc_max  # one evaluator, by hand: {"met":false,"value":12,…}
rlt run rlt/loop.yaml
```

Details: [`docs/WORKFLOW_FILES.md` — evaluators built on swe-metrics](../../docs/WORKFLOW_FILES.md#evaluators-built-on-swe-metrics--metric-and-score).

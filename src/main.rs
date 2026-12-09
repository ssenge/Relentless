//! Relentless (`rlt`) — the CLI entry point.
//!
//! A thin clap front-end over the `rlt` library: it parses subcommands (init/doctor/plan/
//! status/run/dashboard/stop/spawn/send/wiki), resolves the project paths, and dispatches into the
//! harness. The orchestration itself lives in the library crate.

// The harness lives in the library crate (`rlt`); `main.rs` is the thin CLI over it. Only the
// modules the CLI actually touches are imported here.
use relentless::core::{config, engine, verifier};
use relentless::os::{detach, spawns};
use relentless::ui::{dashboard, status};
use relentless::{bus, doctor, init, loop_, project, skills, state, workflow_file};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;

/// What `rlt --version` prints: the version and the agents that are experimental (built from documented output, not yet from a
/// recorded session).
fn long_version() -> &'static str {
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| format!("{}\nexperimental agents: {}", env!("CARGO_PKG_VERSION"), relentless::backend::presets::NAMES.join(", ")))
}

#[derive(Parser)]
#[command(name = "rlt", version, long_version = long_version(), about = "Relentless: the agentic workflow engine that doesn't stop until the job is truly done")]
struct Cli {
    /// project directory (defaults to current dir). `--project` is the same flag, for callers that
    /// name the project they drive from another process (`rlt stop --project <dir>`).
    #[arg(long, global = true, visible_alias = "project")]
    dir: Option<PathBuf>,

    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Scaffold a starter loop (`rlt/loop.yaml`) + RLT.md + state/STATE.md + a verifier in this dir.
    Init {
        /// which agent the scaffold should target (default: the agent whose shell you are in,
        /// else claude). The template differs: codex omits `model:`, and only claude may set `cost:`.
        #[arg(long)]
        agent: Option<String>,
        /// overwrite existing config files
        #[arg(long)]
        force: bool,
    },
    /// Diagnose your setup: without a file the host alone (agent CLIs, isolation tiers, skills); with a
    /// workflow file also what it asks (it parses, its agents are on PATH and can do what it asks).
    Doctor {
        /// a workflow file (a loop or a process) to check against this host
        file: Option<PathBuf>,
        /// only the container side: the engine and which reference images are built (`rlt images build`).
        #[arg(long)]
        containers: bool,
        /// emit a versioned JSON report: every backend (installed, path, version, capability
        /// flags), the isolation tiers this host offers, and every problem with its config path.
        #[arg(long)]
        json: bool,
    },
    /// Evaluate every verifier of a loop file once and print the starting scoreboard (a dry run —
    /// RE-RUNS verifiers).
    Plan {
        /// the loop file
        file: PathBuf,
    },
    /// Print the JSON Schema of a workflow file, generated from the types rlt parses it into.
    Schema {
        /// which type of workflow file
        #[arg(value_parser = ["loop", "process"])]
        which: String,
    },
    /// Validate a workflow file (a loop or a process) exactly as `rlt run` does at startup, listing
    /// EVERY problem at once. Runs no verifier and no agent. Exits 1 if there is any problem.
    Check {
        /// the workflow file
        file: PathBuf,
        /// emit `{schema_version, ok, config, problems: [{path, message}], warnings}` as JSON (a loop file;
        /// a process file's check always ends with its verdict JSON).
        #[arg(long)]
        json: bool,
    },
    /// Show a process file, read-only: its numbered steps, its overview, a step's brief, a run's report
    ///
    /// rlt show <file> --list
    /// rlt show <file> --overview [--columns <key>,…] [--only-with <key>]
    /// rlt show <file> --brief <step> <project>
    /// rlt show <file> --report map|timeline|profile <project> [--json] [--since <epoch>] [--current <step>] [--stopped] [--log <file>]
    #[command(verbatim_doc_comment)]
    Show {
        /// the process file, the view's flags, and the project for `--brief` and `--report`
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 1..)]
        args: Vec<String>,
    },
    /// Print the running loop's latest scoreboard from its published snapshot (cheap — does NOT
    /// re-run verifiers; reads rlt/private/state.json, same as the /rlt:status skill).
    Status {
        /// emit the live status document (docs/schemas/status.v2.json) — the stable interface for a
        /// program watching a run.
        #[arg(long)]
        json: bool,
    },
    /// What the observe-only verifiers (`observe: true`) said, run after run: how often each would have blocked, and why. Reads
    /// `rlt/private/verdicts.jsonl`; runs nothing.
    Observed {
        /// the tally as JSON
        #[arg(long)]
        json: bool,
    },
    /// Run a workflow file: a loop (until `done_if`, or `abort_if` fires) or a process (its phases of
    /// steps). A file whose top level has `phases:` is a process, any other a loop; a flag of the other
    /// type is an error.
    Run(RunArgs),
    /// Run ONE verifier of a loop file once (resolved by NAME next to the file, then the project's
    /// rlt/verifiers/, then ~/.rlt/verifiers/) and print its raw verdict JSON + a human line — for
    /// authoring or debugging a single verifier without running the whole `plan`.
    Verify {
        /// the loop file
        file: PathBuf,
        /// the verifier name to resolve
        name: String,
    },
    /// A check through the verifier cache: `rlt cached [--ignore <path>]... -- <command>...` (what a process run wraps its
    /// script checks in).
    #[command(hide = true)]
    Cached {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// The reference container images: `rlt images build [--rlt <linux binary>] [<agent>…]` builds them (each with the agent's CLI and
    /// `rlt`, tagged with this version); `rlt images list` says which exist.
    Images {
        /// `build [--rlt <path>] [<agent>…]` or `list`
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// Installs `rlt` on a host over ssh (the install script goes on stdin): `rlt install-remote <host> [ssh options…]`.
    InstallRemote {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// One lane of a parallel `each` of a process file, in the current folder (what a lane target starts): `rlt lane --spec <file>`.
    #[command(hide = true)]
    Lane {
        #[arg(long)]
        spec: PathBuf,
    },
    /// What a stop-guarded Claude Code session runs when the agent tries to stop: `rlt guard --spec <file>` prints the block
    /// decision when a guard verifier is not met (`docs/WORKFLOW_FILES.md`, "Stop guards").
    #[command(hide = true)]
    Guard {
        #[arg(long)]
        spec: PathBuf,
    },
    /// A scripted coding agent for `rlt run <process file> --scenario` (installed as `claude` and `codex`).
    #[command(hide = true)]
    ScriptedAgent {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 0..)]
        args: Vec<String>,
    },
    /// Show this project's run history (every `rlt run`, newest first) + lifetime totals.
    History {
        /// emit the history ledger as JSON (the full Project record, with each run's usage totals).
        #[arg(long)]
        json: bool,
    },
    /// Serve a thin JSON HTTP API over this project's live state, for the standalone web UI.
    /// Read-only endpoints (/api/state, /api/history, /api/health) + control (POST /api/send).
    Serve {
        /// port to bind on 127.0.0.1 (the web tool proxies to it)
        #[arg(long, default_value_t = 7878)]
        port: u16,
        /// CORS origin allowed to call the API (the web tool's URL). Defaults to the SvelteKit
        /// dev server (http://localhost:5173).
        #[arg(long, default_value = "")]
        cors_origin: String,
        /// bearer token required on every request (empty = no auth, the local default). Set this
        /// when exposing the API beyond localhost.
        #[arg(long, default_value = "")]
        token: String,
        /// a folder of projects: each request names one with `?p=<name>`, and the page lists them
        #[arg(long)]
        projects: Option<PathBuf>,
        /// the process file a project that ran none yet starts with (and whose `ui:` section the page shows)
        #[arg(long)]
        process: Option<PathBuf>,
    },
    /// Live TUI dashboard — tails the running loop's state. Quit with q.
    Dashboard {
        /// print a one-shot text snapshot to stdout and exit (for headless/CI/SSH — no TUI).
        #[arg(long)]
        once: bool,
    },
    /// Stop a running loop gracefully after its current session (alias of `send stop`).
    /// The ONE blessed top-level alias — every other steering verb lives under `rlt send`.
    Stop {
        /// reason (recorded in the finish banner)
        #[arg(default_value = "operator requested stop")]
        reason: String,
    },
    /// Launch a long-running task that OUTLIVES the worker session, tracked so the straggler
    /// reaper spares it and the next session knows it is running (and why). Use this instead
    /// of a hand-rolled `nohup` for any sim/build that takes longer than a single turn.
    Spawn {
        /// short unique handle for the task, e.g. "scaling-20q".
        #[arg(long)]
        name: String,
        /// WHY it is running — surfaced to the next worker so it polls instead of relaunching.
        #[arg(long)]
        reason: String,
        /// the command to run (everything after `--`), e.g. `-- python -m qcbn.scaling 20`.
        #[arg(last = true, required = true)]
        cmd: Vec<String>,
    },
    /// Send a steering command to a RUNNING workflow's bus (applied at the next session boundary).
    ///
    /// Every `send` requires a workflow to be running — a steering message with nothing to steer is
    /// not queued, it is a landmine that fires at some unrelated future startup.
    #[command(subcommand)]
    Send(SendCmd),
    /// Answer an open human ask (`rlt status` lists the ids).
    ///
    /// NOT under `send`, deliberately: an answer is not a steering message. It is a durable fact
    /// recorded in the ask ledger, it outlives the workflow that asked, and it therefore works
    /// whether or not one is running. For a `choose`/`bool` ask the value must be ON THE LIST —
    /// anything else is refused and the options re-printed, so a driver can never be handed a value
    /// it did not offer. A yes/no ask takes `yes`/`no` (or `1`/`2`).
    Answer {
        /// the ask id, as printed by `rlt status` or by the workflow
        id: String,
        /// the answer: a value, an option name, or the option's 1-based number
        value: String,
        /// who answered (recorded in the ledger for the audit trail)
        #[arg(long, default_value = "operator")]
        by: String,
        /// print `{schema_version, accepted, reason, id, answer}` (docs/schemas/answer.v1.json) on
        /// stdout; a refused answer still exits 1.
        #[arg(long)]
        json: bool,
    },
    /// Ask a human for something — for the WORKER to invoke. Records the ask and exits immediately.
    #[command(subcommand)]
    Hil(HilCmd),
    /// Install the `/rlt:*` setup skills where your agent will actually find them.
    #[command(subcommand)]
    Skills(SkillsCmd),
    /// Check a knowledge wiki (default: the worker's `rlt/state/wiki/`) against OKF v0.2. Read-only.
    #[command(subcommand)]
    Wiki(WikiCmd),
}

/// `rlt run <file> [<project>]` and its flags: a loop's, a process's, and `--resume` for both.
#[derive(clap::Args)]
struct RunArgs {
    /// the workflow file: a loop, or a process (a top-level `phases:`)
    file: PathBuf,
    /// the project (default: `--dir`, else the current folder)
    project: Option<PathBuf>,
    /// continue the project's last interrupted run of this file: same run id, session counter,
    /// ratchet state and call ledger (sound back to its last kept gate). The interrupted session's
    /// work is on `refs/rlt/partial/<run>/<session>`, not verified. Another file is refused.
    #[arg(long)]
    resume: bool,

    /// a loop: stop after this many sessions regardless (0 = unlimited)
    #[arg(long, help_heading = "Loop")]
    max_sessions: Option<u32>,
    /// a loop: run in the background — detach, write rlt/private/run.pid, log to rlt/private/run.log.
    #[arg(long, short = 'd', help_heading = "Loop")]
    detach: bool,
    /// a loop, headless: send every log line to rlt/private/run.log and print ONLY the run report
    /// (rlt/private/report.json) on stdout when the run ends.
    #[arg(long, conflicts_with = "detach", help_heading = "Loop")]
    report_json: bool,
    /// a loop: the branch the run bases its sessions on and merges into; overrides
    /// `session_isolation.base_branch`. Must name an existing commit.
    #[arg(long, help_heading = "Loop")]
    base_branch: Option<String>,

    /// a process: start at this step (its id, number or checkpoint name)
    #[arg(long, help_heading = "Process")]
    from: Option<String>,
    /// a process: end after this step
    #[arg(long, help_heading = "Process")]
    until: Option<String>,
    /// a process: the note the step `--from` starts with
    #[arg(long, help_heading = "Process")]
    note: Option<String>,
    /// a process: the note, read from a file (no shell quoting)
    #[arg(long, conflicts_with = "note", help_heading = "Process")]
    note_file: Option<PathBuf>,
    /// a process: the note is the humans' decision (it doesn't count against the task force's limit)
    #[arg(long, help_heading = "Process")]
    decided: bool,
    /// a process: take back what the steps from `--from` on changed before starting there
    #[arg(long, help_heading = "Process")]
    reset: bool,
    /// a process: the task force's re-entries so far (set by a re-entry's restart)
    #[arg(long, help_heading = "Process")]
    reentries: Option<u32>,
    /// a process: play these scenarios with scripted agents instead of running on a project
    #[arg(long, num_args = 1.., help_heading = "Process")]
    scenario: Vec<PathBuf>,
    /// a process with `--scenario`: the folder of the projects the scenarios copy
    #[arg(long, help_heading = "Process")]
    projects: Option<PathBuf>,
    /// a process with `--scenario`: keep each scenario's folder
    #[arg(long, help_heading = "Process")]
    keep: bool,
}

impl RunArgs {
    /// Every type-specific flag: its name, the type it belongs to, and whether it was given.
    fn typed_flags(&self) -> Vec<(&'static str, workflow_file::Type, bool)> {
        use workflow_file::Type::{Loop, Process};
        vec![
            ("--max-sessions", Loop, self.max_sessions.is_some()),
            ("--detach", Loop, self.detach),
            ("--report-json", Loop, self.report_json),
            ("--base-branch", Loop, self.base_branch.is_some()),
            ("--from", Process, self.from.is_some()),
            ("--until", Process, self.until.is_some()),
            ("--note", Process, self.note.is_some()),
            ("--note-file", Process, self.note_file.is_some()),
            ("--decided", Process, self.decided),
            ("--reset", Process, self.reset),
            ("--reentries", Process, self.reentries.is_some()),
            ("--scenario", Process, !self.scenario.is_empty()),
            ("--projects", Process, self.projects.is_some()),
            ("--keep", Process, self.keep),
        ]
    }

    /// A process run's arguments as the interpreter reads them: the file, the project, then the flags.
    fn process_args(&self, project: &std::path::Path) -> Vec<String> {
        let mut args = vec![self.file.display().to_string(), project.display().to_string()];
        let valued = [("--from", self.from.clone()), ("--until", self.until.clone()), ("--note", self.note.clone()),
                      ("--note-file", self.note_file.as_ref().map(|f| f.display().to_string())),
                      ("--reentries", self.reentries.map(|n| n.to_string()))];
        for (flag, value) in valued {
            if let Some(v) = value {
                args.extend([flag.to_string(), v]);
            }
        }
        for (flag, on) in [("--decided", self.decided), ("--reset", self.reset), ("--resume", self.resume)] {
            if on {
                args.push(flag.to_string());
            }
        }
        args
    }
}

/// The worker's knowledge wiki (`rlt/state/wiki/`, an Open Knowledge Format bundle).
#[derive(Subcommand)]
enum WikiCmd {
    /// Check OKF v0.2 conformance: every concept has frontmatter with a non-empty `type`; `index.md`
    /// lists entries under headings; `log.md` is `## YYYY-MM-DD` groups, newest first. Writes
    /// nothing. Exits 1 on any violation (warnings do not count).
    Lint {
        /// the wiki directory to check (default: the project's `rlt/state/wiki/`; a missing default
        /// wiki has nothing to violate, a missing PATH is an error)
        path: Option<PathBuf>,
        /// emit `{schema_version, ok, wiki, exists, files, concepts, problems, warnings}`
        /// (docs/schemas/wiki_lint.v1.json)
        #[arg(long)]
        json: bool,
    },
}

/// Managing the `/rlt:*` skills (`/rlt:new`, `/rlt:status`, `/rlt:supervise`).
#[derive(Subcommand)]
enum SkillsCmd {
    /// Copy the `/rlt:*` skills into the directory the chosen agent discovers.
    ///
    /// claude reads `.claude/skills/`; codex and copilot read `.agents/skills/`. Claude and Copilot
    /// invoke them as slash commands (`/rlt-new`); codex uses a DOLLAR prefix (`$rlt-new`).
    Install {
        /// which agent to install for. Default: the agent whose shell you are running in.
        /// Installing for the wrong agent puts the files where it will never look, so rlt asks
        /// rather than guess.
        #[arg(long)]
        agent: Option<String>,
        /// install for your whole user account (under $HOME) instead of just this project
        #[arg(long)]
        user: bool,
    },
}

/// Steering commands the operator (or an outer supervisor session) can send to a running loop.
#[derive(Subcommand)]
enum SendCmd {
    /// Prepend a high-priority instruction to the next worker session.
    Inject {
        /// the instruction text
        text: String,
    },
    /// Change the token budget (omit value for unlimited).
    Budget {
        /// total output-token ceiling
        total: Option<u64>,
    },
    /// Pause the loop before the next session.
    Pause,
    /// Resume a paused loop (or, while it waits out a rate limit, end the wait like `wake`).
    Resume,
    /// End a rate-limit wait now and start the next session (still limited ⇒ it waits again).
    Wake,
    /// Stop the loop gracefully after the current session boundary.
    Stop {
        /// reason (recorded in the finish banner)
        #[arg(default_value = "operator requested stop")]
        reason: String,
    },
    /// Send a free-form note (logged; no behavior change).
    Note {
        text: String,
    },
}

/// The WORKER's ask front-end (`internal/HUMAN_LOOP.md` §4.8).
///
/// ⛔ These RECORD AND EXIT. They never wait, and there is deliberately no `--wait`: a worker session
/// is a paid subprocess holding a git branch, so a worker that waits on a human is the exact failure
/// rlt exists to replace. Only a driver author — in Rust, at a call site they wrote — can make the
/// loop block. Ask, end your session, and the answer arrives in the NEXT session's brief.
#[derive(Subcommand)]
enum HilCmd {
    /// Ask a yes/no question.
    Bool { question: String },
    /// Ask the human to pick one of `--option`.
    Choose {
        question: String,
        #[arg(long = "option", required = true)]
        options: Vec<String>,
    },
    /// Ask for a value.
    ///
    /// ⛔ NEVER for a secret. The answer is written to the ask ledger and to the next session's
    /// brief, both files on disk. Ask the human to put the credential where credentials go and
    /// confirm with `rlt hil bool` instead: an answer may NAME a secret, never CONTAIN one.
    Input { question: String },
}

/// A loop file and the project it runs on.
struct Paths {
    /// project root (cwd for verifiers + worker; runtime state lives in `<dir>/rlt/{state,private}/`).
    dir: PathBuf,
    /// the loop file's own folder: its prompt files, verifiers, rubrics and metric definitions resolve
    /// here first (then the project's `rlt/verifiers/`, then `~/.rlt/verifiers/`).
    config_base: PathBuf,
    /// the loop file.
    config: PathBuf,
}

impl Paths {
    /// The loop file `config` on the project `dir`.
    fn of(dir: &std::path::Path, config: &std::path::Path) -> Paths {
        Paths { dir: dir.to_path_buf(), config_base: relentless::paths::inputs_base(config), config: config.to_path_buf() }
    }
}

impl Cli {
    /// The project: `--dir`, else the current folder.
    fn dir(&self) -> PathBuf {
        self.dir.clone().unwrap_or_else(|| PathBuf::from("."))
    }
}

fn main() -> ExitCode {
    match run_cli() {
        Ok(code) => code,
        Err(e) => {
            // hard error (a `?` path): print the chain and exit 1 — distinct from the loop's
            // outcome codes (0 goals-met/stopped, 3 halt, 4 max-sessions).
            eprintln!("error: {e:#}");
            ExitCode::from(1)
        }
    }
}

/// The real CLI body. `rlt run` maps its [`loop_::RunOutcome`] to an exit code so automation can
/// branch on the result; every other subcommand exits 0 on success (errors bubble up as 1).
fn run_cli() -> Result<ExitCode> {
    let cli = Cli::parse();
    let dir = cli.dir();

    match &cli.cmd {
        Cmd::Init { agent, force } => init::run(&dir, *force, agent.as_deref()),
        Cmd::Doctor { containers: true, .. } => {
            print!("{}", relentless::images::report());
            return Ok(ExitCode::SUCCESS);
        }
        Cmd::Doctor { file, json: false, .. } => doctor::run(&dir, file.as_deref()),
        Cmd::Doctor { file, json: true, .. } => {
            let ok = doctor::run_json(&dir, file.as_deref())?;
            return Ok(if ok { ExitCode::SUCCESS } else { ExitCode::from(1) });
        }
        Cmd::Check { file, json } => {
            // a file that can't be read goes the loop's way, whose report names the one root problem
            if workflow_file::type_of(file).ok() == Some(workflow_file::Type::Process) {
                return Ok(relentless::workflow::process::check_command(file));
            }
            let p = Paths::of(&dir, file);
            let ok = relentless::check::run(&p.config_base, &p.config, &p.dir, *json)?;
            return Ok(if ok { ExitCode::SUCCESS } else { ExitCode::from(1) });
        }
        Cmd::Show { args } => return relentless::workflow::process::show(args),
        Cmd::Wiki(WikiCmd::Lint { path, json }) => {
            let ok = relentless::wiki::run(&dir, path.as_deref(), *json)?;
            return Ok(if ok { ExitCode::SUCCESS } else { ExitCode::from(1) });
        }
        Cmd::Cached { args } => return Ok(relentless::workflow::process::cache::command(args)),
        Cmd::InstallRemote { args } => return Ok(relentless::images::install_remote(args)),
        Cmd::Images { args } => {
            return Ok(match args.first().map(String::as_str) {
                Some("build") => relentless::images::build(&args[1..]),
                Some("list") | None => {
                    print!("{}", relentless::images::report());
                    ExitCode::SUCCESS
                }
                Some(other) => {
                    eprintln!("rlt images: `{other}`; use `build [--rlt <path>] [<agent>…]` or `list`");
                    ExitCode::from(2)
                }
            })
        }
        Cmd::Lane { spec } => return Ok(relentless::workflow::process::lane_main::command(spec)),
        Cmd::Guard { spec } => {
            // the hook's input (the stop event) is not needed, but is read so its writer never meets a closed pipe
            let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
            print!("{}", relentless::guard::hook(spec));
            return Ok(ExitCode::SUCCESS);
        }
        #[cfg(unix)]
        Cmd::ScriptedAgent { args } => return Ok(relentless::workflow::process::scripted::command(args)),
        #[cfg(not(unix))]
        Cmd::ScriptedAgent { .. } => anyhow::bail!("rlt scripted-agent needs Unix"),
        Cmd::Schema { which } => {
            let schema = match which.as_str() {
                "process" => relentless::workflow::process::schema(),
                _ => relentless::schema::config_schema(),
            };
            println!("{}", serde_json::to_string_pretty(&schema)?);
            Ok(())
        }
        Cmd::Plan { file } => {
            let p = Paths::of(&dir, file);
            workflow_file::require(&p.config, workflow_file::Type::Loop, "rlt plan")?;
            let cfg = config::RelentlessConfig::load(&p.config, &p.dir)?;
            // build the run-set engine exactly as the loop does (resolves verifiers by name).
            let asm = loop_::assemble(&cfg, &p.config_base, &p.dir)?;
            // `plan` RE-RUNS the verifiers, so an rubric verifier would make a real model call — refuse a
            // config the chosen agent(s) cannot honour first.
            relentless::capability::check(&cfg, &asm.engine.verifiers, &p.dir)?;
            // the verifiers find the run's context dirs (`RLT_CONTEXT_*`) exactly as in a run.
            let _policy = relentless::isolation::run::register(&cfg, &p.dir)?;
            let ruler = cfg.ruler_backend()?;
            let jm = cfg.verifier_model(ruler);
            let mut eng = asm.engine;
            eprintln!("rlt: evaluating {} verifier(s) once (dry run)…", eng.verifiers.len());
            // ponytail: UNCONFINED, unlike the baseline pass (features/setup.rs) which now uses the
            // run-level tier. Two things make that safe here and not there: `plan` never writes
            // `verdicts.jsonl`, so a tampered verifier has no ledger to forge; and it is
            // OPERATOR-invoked, so running it is the same act of trust as running any script in a
            // repo you are working on. The residual is that a verifier tampered with by an earlier
            // sandboxed run is arbitrary code on the operator's host. Upgrade path if that matters:
            // pass `cfg.run_isolation()` here and in `rlt verifier` below, exactly as Baseline does.
            let res = eng.run_step(&p.dir, &engine::RunState::default(), ruler, &jm, cfg.verifier.timeout, "plan", None, false, relentless::isolation::Isolation::None);
            print!("{}", eng.scoreboard());
            // Non-terminal, so it is reported ALONGSIDE the verdict, not instead of it: knowing a
            // detector already fires is worth having before committing to an overnight run.
            if let Some(reason) = &res.notify {
                println!("\n⚑ notify_if is already true: {reason}");
            }
            if res.halt {
                println!("\n⚠ abort_if is already true: {}", res.halt_reason.unwrap_or_default());
            } else if res.stop {
                println!("\n✔ done_if already satisfied — nothing to run.");
            } else {
                let (met, total) = eng.tally();
                println!("\n→ {met}/{total} met; loop would continue. Run `rlt run {}` to start.", p.config.display());
            }
            Ok(())
        }
        // Cheap read of the published snapshot — never re-runs verifiers (that's `plan`).
        Cmd::Status { json } => {
            if *json {
                println!("{}", status::render_json(&dir)?);
            } else {
                print!("{}", status::render(&dir));
            }
            Ok(())
        }
        Cmd::Observed { json } => {
            let tallies = relentless::observed::tally(&dir);
            if *json {
                println!("{}", serde_json::to_string_pretty(&tallies)?);
            } else {
                print!("{}", relentless::observed::render(&tallies));
            }
            Ok(())
        }
        Cmd::History { json } => {
            let proj = project::Project::load(&dir);
            if *json {
                println!("{}", serde_json::to_string_pretty(&proj)?);
            } else {
                print!("{}", proj.render_history());
            }
            Ok(())
        }
        Cmd::Verify { file, name } => {
            let p = Paths::of(&dir, file);
            workflow_file::require(&p.config, workflow_file::Type::Loop, "rlt verify")?;
            // resolve the verifier by NAME from disk (§5.1) — no goals.yaml. Ensure the standard
            // library exists so a library verifier name resolves.
            let _ = relentless::core::verifiers::ensure_library();
            let cfg = config::RelentlessConfig::load(&p.config, &p.dir).ok();
            // a verifier DECLARED in `verifiers:` (a `metric:`/`score:` block) first, else a file.
            let declared = cfg.as_ref().map(|c| relentless::metrics::declare::declare(c, std::slice::from_ref(name), &p.config_base, &p.dir, true));
            let kind = match declared {
                Some(d) if d.kinds.contains_key(name) => {
                    if !d.problems.is_empty() {
                        anyhow::bail!("{}", relentless::problem::render(&d.problems));
                    }
                    d.kinds[name].clone()
                }
                _ => relentless::core::verifiers::resolve(name, &p.config_base, &p.dir)?,
            };
            // a full disk fails a verifier in the wrong place; say so first, as a run would
            let floor = cfg.as_ref().map(|c| c.min_free_disk).unwrap_or_default();
            if let Some(why) = relentless::os::disk::run_shortfall(floor, &p.dir) {
                anyhow::bail!("{why}");
            }
            // run it exactly as the loop would (scripts from the project root, rubric on the RULER).
            let ruler = ruler_for(&p.config)?;
            let (jm, timeout) = match &cfg {
                Some(c) => (c.verifier_model(ruler), c.verifiers.get(name).and_then(|j| j.timeout).unwrap_or(c.verifier.timeout)),
                None => (ruler.default_summary_model().to_string(), 300),
            };
            // the verifier finds the run's context dirs (`RLT_CONTEXT_*`) exactly as in a run.
            let _policy = match &cfg {
                Some(c) => Some(relentless::isolation::run::register(c, &p.dir)?),
                None => None,
            };
            // Manual `rlt verifier` — no worker ran this session, so no confinement is needed.
            // No run-set here (this is one verifier, by hand), so a native verifier's ctx would have
            // nothing to consult — and `rlt verifier` resolves by file extension, which cannot
            // produce one. `None` iso_base ⇒ `diff()` is the working tree against HEAD.
            let (verdict, _spend) = verifier::run(
                &kind,
                name,
                &p.dir,
                ruler,
                &jm,
                "",
                timeout,
                None,
                "verifier",
                relentless::isolation::Isolation::None,
                &relentless::core::verifier::NoVerifiers,
                None,
            );
            // raw verdict JSON (the verifier contract), then a one-line human summary.
            println!("{}", serde_json::to_string(&verdict).unwrap_or_else(|_| "{}".into()));
            let mark = if verdict.met { "✔ met" } else { "✖ not met" };
            eprintln!(
                "  {mark} — {} (value {} / target {}{})",
                if verdict.rationale.is_empty() { "(no rationale)" } else { &verdict.rationale },
                verdict.value.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                verdict.target,
                verdict.error.as_ref().map(|e| format!("; ERROR: {e}")).unwrap_or_default(),
            );
            Ok(())
        }
        Cmd::Run(run) => return run_file(run, run.project.clone().unwrap_or(dir)),
        Cmd::Serve { port, cors_origin, token, projects, process } => {
            let absolute = |p: &Option<PathBuf>| p.as_ref().map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()));
            relentless::ui::serve::run(relentless::ui::serve::ServeConfig {
                dir: dir.clone(),
                port: *port,
                cors_origin: cors_origin.clone(),
                token: token.clone(),
                projects: absolute(projects),
                process: absolute(process),
            })?;
            Ok(())
        }
        Cmd::Dashboard { once } => {
            if *once {
                // headless one-shot: the same snapshot the TUI renders, to stdout, then exit.
                print!("{}", status::render(&dir));
                Ok(())
            } else {
                dashboard::run(&dir)
            }
        }
        Cmd::Stop { reason } => send_to_bus(&dir, bus::Command::Stop { reason: reason.clone() }),
        Cmd::Spawn { name, reason, cmd } => spawn_task(&dir, name, reason, cmd),
        Cmd::Send(send) => {
            let cmd = match send {
                SendCmd::Inject { text } => bus::Command::InjectInstruction { text: text.clone() },
                SendCmd::Budget { total } => bus::Command::SetBudget { total: *total },
                SendCmd::Pause => bus::Command::Pause,
                SendCmd::Resume => bus::Command::Resume,
                SendCmd::Wake => bus::Command::Wake,
                SendCmd::Stop { reason } => bus::Command::Stop { reason: reason.clone() },
                SendCmd::Note { text } => bus::Command::Note { text: text.clone() },
            };
            send_to_bus(&dir, cmd)
        }
        Cmd::Answer { id, value, by, json: false } => answer_ask(&dir, id, value, by),
        Cmd::Answer { id, value, by, json: true } => {
            let accepted = answer_ask_json(&dir, id, value, by)?;
            return Ok(if accepted { ExitCode::SUCCESS } else { ExitCode::from(1) });
        }
        Cmd::Hil(hil) => worker_ask(&dir, hil),
        Cmd::Skills(SkillsCmd::Install { agent, user }) => {
            // Resolving the agent is the whole correctness of this command: install for the wrong
            // one and the files land in a directory that agent never reads, so the user sees no
            // skill and NO ERROR. So: the flag (explicit intent), then the agent we are actually
            // RUNNING inside, and only then give up — never a silent `claude`.
            let agent = match agent.clone() {
                Some(a) => a,
                None => skills::host_agent()
                    .map(str::to_string)
                    .context(
                        "cannot tell which agent to install the skills for: this shell is not \
                         inside a known agent.\n  Name it explicitly:\n    \
                         rlt skills install --agent claude|codex|copilot",
                    )?,
            };
            let root = skills::install(&agent, &dir, *user)?;
            eprintln!("installed the /rlt:* skills for `{agent}` → {}", root.display());
            for (name, _) in skills::SKILLS {
                eprintln!("  ✔ {name}");
            }
            // The PREFIX is not the same on each agent, and telling someone to type a command their
            // agent does not have is the difference between "it works" and "that does nothing".
            // Claude: `/rlt-new` here (the `rlt:` in `/rlt:new` comes from the PLUGIN namespace, so
            // a copy-in install does not get it). Copilot: every skill is a slash command
            // (`userInvocable` in its own SDK = "can be invoked by the user as a slash command").
            // Codex: `$rlt-new` — it uses `$`, NOT `/`; a `/rlt-new` there is "Unrecognized command"
            // (openai/codex#11817, closed as not planned).
            match agent.as_str() {
                "codex" => eprintln!(
                    "\nInvoke them with `$rlt-new`, `$rlt-status`, `$rlt-supervise` \
                     — codex uses `$`, not `/`."
                ),
                "claude" => eprintln!(
                    "\nInvoke them with `/rlt-new`, `/rlt-status`, `/rlt-supervise`.\n\
                     (From the plugin marketplace instead, they are `/rlt:new` etc.)"
                ),
                _ => eprintln!("\nInvoke them with `/rlt-new`, `/rlt-status`, `/rlt-supervise`."),
            }
            eprintln!(
                "Or just ask — every agent also picks a skill by matching your request against its\n\
                 description: \"set up Relentless for this project\" → rlt-new."
            );
            Ok(())
        }
    }
    // Every non-`run` subcommand yields `()` on success → exit 0. `rlt run` returns its outcome
    // code earlier via an explicit `return`, so it never reaches here.
    .map(|()| ExitCode::SUCCESS)
}

/// `rlt run <file> [<project>]`: the file's type decides what runs; a flag of the other type is refused.
fn run_file(run: &RunArgs, dir: PathBuf) -> Result<ExitCode> {
    // a file that can't be read goes the loop's way, whose report says why (also on stdout with `--report-json`)
    let ty = workflow_file::type_of(&run.file).unwrap_or(workflow_file::Type::Loop);
    workflow_file::refuse_foreign_flags(&run.file, ty, &run.typed_flags())?;
    if ty == workflow_file::Type::Process {
        return run_process(run, &dir);
    }
    let p = Paths::of(&dir, &run.file);
    if run.detach {
        // validated in the FOREGROUND — a typo fails loudly here, not inside a detached child
        // the user can't see.
        prepare_run(&p, run.base_branch.as_deref(), run.resume)?;
        return detach::spawn_detached(&p.dir, &detached_args(run, &p)?).map(|_| ExitCode::SUCCESS);
    }
    let opts = loop_::RunOpts { max_sessions: run.max_sessions.unwrap_or(0), resume: run.resume };
    Ok(ExitCode::from(run_reported(&p, opts, run.report_json, run.base_branch.as_deref())))
}

/// The detached child's command: this run's without `--detach`, the file and the project absolute (it runs in the
/// project folder).
fn detached_args(run: &RunArgs, p: &Paths) -> Result<Vec<String>> {
    let absolute = |f: &std::path::Path| std::path::absolute(f).map(|f| f.display().to_string());
    let mut args = vec!["run".to_string(), absolute(&p.config)?, absolute(&p.dir)?];
    if let Some(n) = run.max_sessions {
        args.extend(["--max-sessions".to_string(), n.to_string()]);
    }
    if let Some(b) = &run.base_branch {
        args.extend(["--base-branch".to_string(), b.clone()]);
    }
    if run.resume {
        args.push("--resume".into());
    }
    Ok(args)
}

/// A process run: its scenarios (scripted agents, no project), else the process on the project — a fresh start noting its
/// file, a `--resume` refused for another file.
fn run_process(run: &RunArgs, dir: &std::path::Path) -> Result<ExitCode> {
    if !run.scenario.is_empty() {
        return relentless::workflow::process::scenarios(&run.file, &run.scenario, run.projects.as_deref(), run.keep);
    }
    if run.resume {
        workflow_file::resume_check(dir, &run.file)?;
    } else if dir.is_dir() && detach::live_pid(dir).is_none() {
        workflow_file::record(dir, &run.file, workflow_file::Type::Process)?;
    }
    Ok(relentless::workflow::process::run::start(run.file.clone(), dir.to_path_buf(), run.process_args(dir)))
}

/// Load, override, assemble and preflight a run — everything that can refuse it before it starts.
fn prepare_run(p: &Paths, base_branch: Option<&str>, resume: bool) -> Result<(config::RelentlessConfig, loop_::Assembly)> {
    if resume {
        workflow_file::resume_check(&p.dir, &p.config)?;
    }
    let mut rlt_cfg = config::RelentlessConfig::load(&p.config, &p.dir)?;
    if let Some(b) = base_branch {
        // refused here rather than at the first `git checkout -b`, which would fail every session.
        if relentless::git::rev_parse(&p.dir, b).is_none() {
            anyhow::bail!("--base-branch `{b}` does not name a commit in {}", p.dir.display());
        }
        rlt_cfg.session_isolation.base_branch = b.to_string();
    }
    // build the run-set engine + parse the sequence (validates step names / verifier files / the
    // not-all-skip rule).
    let asm = loop_::assemble(&rlt_cfg, &p.config_base, &p.dir)?;
    // …then REFUSE anything the config asks for that the chosen agent(s) cannot do.
    relentless::capability::check(&rlt_cfg, &asm.engine.verifiers, &p.dir)?;
    // EVERY agent that runs on the host must be on PATH (§7.3), before launching the loop — a
    // container step's agent was checked in its image by `capability::check`.
    for (_, name) in relentless::capability::host_agents(&rlt_cfg, &asm.engine.verifiers) {
        relentless::backend::for_name(&name)?.preflight()?;
    }
    Ok((rlt_cfg, asm))
}

/// A foreground `rlt run`, under the report contract: whatever happens — a refused config, a fault,
/// a panic inside rlt — it ends with `rlt/private/report.json` and the exit code that report states.
fn run_reported(p: &Paths, opts: loop_::RunOpts, report_json: bool, base_branch: Option<&str>) -> u8 {
    use relentless::report::headless::{conclude, Headless};
    // only with a loop file and a project folder: without them there is no run and nowhere to put a log.
    let is_run = p.config.is_file() && p.dir.is_dir();
    let headless = if report_json && is_run {
        match Headless::redirect(&p.dir) {
            Ok(h) => Some(h),
            Err(e) => {
                eprintln!("error: cannot send the logs to {}: {e}", relentless::paths::run_log(&p.dir).display());
                return 1;
            }
        }
    } else {
        None
    };
    // Another live run owns the report file, so a refused second start must not touch it; and a
    // directory that is not a project gets no `rlt/private/` scaffolded into it.
    let may_write = is_run && detach::live_pid(&p.dir).is_none_or(|pid| pid == std::process::id());
    if may_write {
        relentless::report::clear(&p.dir);
    }
    let mut project = String::new();
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if may_write && !opts.resume {
            workflow_file::record(&p.dir, &p.config, workflow_file::Type::Loop)?;
        }
        let (cfg, asm) = prepare_run(p, base_branch, opts.resume)?;
        project = cfg.project.clone();
        loop_::run(cfg, asm, &p.dir, &p.config_base, opts)
    }))
    .unwrap_or_else(|panic| Err(anyhow::anyhow!("panic inside rlt: {}", relentless::report::panic_message(&*panic))));
    // `--report-json` outside a project still answers on stdout, through a printer on the real fds.
    let printer = match (&headless, report_json) {
        (None, true) => Headless::redirect_none().ok(),
        _ => None,
    };
    conclude(&p.dir, &project, res, may_write, headless.as_ref().or(printer.as_ref()))
}

/// The RULER — the backend that runs rubric verifiers — for a command that may have a broken loop
/// file (`verify` resolves the ruler even without a full parse). Reads the inline role `ruler`.
fn ruler_for(config: &std::path::Path) -> Result<&'static dyn relentless::backend::AgentBackend> {
    relentless::backend::for_name(&config::RelentlessConfig::ruler_name(config))
}

/// Queue one steering command onto a running loop's bus. Shared by `rlt send …` and
/// the `rlt stop` convenience alias.
/// `rlt answer <id> <value>` — record a human's answer to an open ask.
///
/// Writes the ask ledger DIRECTLY; nothing goes on the bus. An answer is a durable fact, not a
/// steering message: it outlives the workflow that raised the question (a worker asks, its session
/// ends, the workflow may reach its goal and exit while the question is still open), and a blocked
/// driver polls the ledger rather than the queue. Routing it through the bus is what previously made
/// it the one command needing an exemption from the liveness rule.
///
/// Not a hole in the moat: this is the OPERATOR's command, run outside the worker's jail. A confined
/// worker invoking it is refused by the kernel exactly as before — `rlt/private/` is carved out of
/// its writable set.
fn answer_ask(dir: &std::path::Path, id: &str, value: &str, by: &str) -> Result<()> {
    use relentless::core::asks;
    let canonical = record_answer(dir, id, value, by)?;
    if let Some(ask) = asks::get(dir, id) {
        eprintln!("answered `{id}`: {}", asks::one_line(&ask.question, 100));
    }
    println!("recorded: {canonical}");
    Ok(())
}

/// `rlt answer … --json`: the result as `docs/schemas/answer.v1.json`, printed whether or not the
/// answer was accepted — the caller reads `accepted`, and the exit code (1 when refused) says it too.
fn answer_ask_json(dir: &std::path::Path, id: &str, value: &str, by: &str) -> Result<bool> {
    let recorded = record_answer(dir, id, value, by);
    let (answer, reason) = match &recorded {
        Ok(a) => (Some(a.clone()), None),
        Err(e) => (None, Some(format!("{e:#}"))),
    };
    let doc = serde_json::json!({
        "schema_version": 1, "accepted": recorded.is_ok(), "reason": reason, "id": id, "answer": answer,
    });
    println!("{}", serde_json::to_string_pretty(&doc)?);
    Ok(recorded.is_ok())
}

/// Validate and record one answer; the canonical value recorded, or why it was refused.
fn record_answer(dir: &std::path::Path, id: &str, value: &str, by: &str) -> Result<String> {
    use relentless::core::asks;
    // ONE validator, shared with `POST /api/answer`, so a value off a closed option list is refused
    // identically whichever channel it arrives on.
    let canonical = asks::validate_answer(dir, id, value).map_err(|e| anyhow::anyhow!("{e}"))?;
    asks::answer(dir, id, &canonical, by, relentless::util::now_epoch())?;
    Ok(canonical)
}

/// `rlt hil …` — the worker's ask front-end. Writes a REQUEST and returns immediately.
///
/// The request lands in `rlt/state/asks/` (worker-writable, so it survives `isolation: sandbox`);
/// rlt promotes it into the private ledger at the next session boundary and pages the human. The
/// request is untrusted either way — only the answer's channel decides trust.
fn worker_ask(dir: &std::path::Path, hil: &HilCmd) -> Result<()> {
    use relentless::core::asks::AskCase;

    let (case, question, options) = match hil {
        HilCmd::Bool { question } => (AskCase::Bool, question, Some(vec!["yes".to_string(), "no".to_string()])),
        HilCmd::Choose { question, options } => {
            if options.len() < 2 {
                anyhow::bail!("`hil choose` needs at least two --option values (got {})", options.len());
            }
            (AskCase::Choose, question, Some(options.clone()))
        }
        HilCmd::Input { question } => (AskCase::Input, question, None),
    };

    let req = relentless::core::asks::WorkerRequest {
        case,
        question: question.clone(),
        options,
        ts: relentless::util::now_epoch(),
    };
    let path = relentless::core::asks::write_worker_request(dir, &req)?;

    // What the worker is told to do next is the whole contract: it must NOT wait.
    println!(
        "ask recorded ({}).\n\
         Do NOT wait for it — end your session now. The answer will be in your next session's \
         instructions.",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("?")
    );
    Ok(())
}

fn send_to_bus(dir: &std::path::Path, cmd: bus::Command) -> Result<()> {
    // The "is a workflow running" rule lives in `bus::queue_command`, so this channel and the web
    // API cannot disagree about it — they used to, and did: the CLI queued with a warning while the
    // API refused, for the very same command.
    let path = relentless::bus::queue_command(dir, &cmd)?;
    eprintln!("queued → {} (applied at the next session boundary)", path.display());
    Ok(())
}

/// Launch a long-running task detached, in its OWN process group, with its own log file,
/// and register it so (a) the straggler reaper spares its pgid and (b) the next worker
/// session is told it is running and why. This is the blessed alternative to a hand-rolled
/// `nohup` — rlt launches it, so rlt knows its pid/pgid directly (no env marker needed,
/// which is good because macOS blocks reading a process's env).
fn spawn_task(dir: &std::path::Path, name: &str, reason: &str, cmd: &[String]) -> Result<()> {
    use std::process::{Command, Stdio};
    if cmd.is_empty() {
        anyhow::bail!("nothing to spawn — pass the command after `--`, e.g. `rlt spawn --name x --reason y -- sleep 60`");
    }
    let log_dir = spawns::Registry::log_dir(dir);
    std::fs::create_dir_all(&log_dir).with_context(|| "creating rlt/state/spawns log dir")?;
    let log_path = log_dir.join(format!("{name}.log"));
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .with_context(|| format!("opening spawn log {}", log_path.display()))?;
    let log_err = log.try_clone().with_context(|| "duplicating spawn log handle")?;

    let mut c = Command::new(&cmd[0]);
    c.args(&cmd[1..])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));
    // OWN session (and therefore its own process group, as leader): decoupled from the
    // worker so the worker's post-session group-kill never touches it, AND it survives the
    // launching shell/worker exiting. `setsid()` alone does both — do NOT also call
    // `process_group(0)`, which would make the child a group leader first and then make
    // `setsid()` fail with EPERM (a group leader can't start a new session).
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // new session → new process group (child is leader) → no controlling tty.
        unsafe {
            c.pre_exec(relentless::os::proc::setsid);
        }
    }
    let child = c.spawn().with_context(|| format!("spawning `{}`", cmd.join(" ")))?;
    let pid = child.id();
    // The child is its own group leader, so pgid == pid.
    let pgid = pid;
    // Detach: we do not wait. The child runs on; the registry + next session own its fate.
    std::mem::forget(child);

    // Read the session count from state.json so the breadcrumb says "since session N".
    let started_session = state::DashboardState::read(dir).map(|s| s.session).unwrap_or(0);

    spawns::Registry::register(dir, spawns::SpawnEntry {
        name: name.to_string(),
        pgid,
        pid,
        reason: reason.to_string(),
        cmd: cmd.join(" "),
        log: log_path.to_string_lossy().into_owned(),
        started_session,
        status: "running".into(),
    })
    .with_context(|| "registering spawn in rlt/state/spawns.json")?;

    eprintln!(
        "▶ spawned `{name}` (pid {pid}, pgid {pgid}) — survives session boundaries.\n  \
         reason: {reason}\n  \
         log:    {}\n  \
         poll:   tail -f {}\n  \
         it is now PROTECTED from the straggler reaper and announced to the next session.",
        log_path.display(),
        log_path.display(),
    );
    Ok(())
}

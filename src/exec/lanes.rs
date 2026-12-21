//! A parallel `each` (`parallel: { max, fail_fast, seed }`: its items run at once as lanes) or a `kind: parallel` atom (its
//! children run at once as lanes): each lane in a linked worktree of its own on a thread of its own with an engine instance
//! for its atoms, and the finished lanes joined into the run's branch in the order they are listed.
//!
//! The run waits here while its lanes work: about every second it forwards the operator's commands to them, mirrors their
//! asks, and keeps their views. A lane that fails keeps its worktree for the diagnosis and the resume; the lanes after it
//! are not joined yet, so that the join stays in item order.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::anyhow;

use super::commands::Item;
use super::format::{Parallel, WorkflowSpec};
use super::lane_files as files;
use super::number::Numbered;
use super::context::{Init, Exec};
use super::settings::Settings;
use super::{run, standing};
use crate::driver::{Fatal, Opts, Relentless};
use crate::lanes::forward::Forwarder;
use crate::lanes::join::{self, Joined};
use crate::lanes::record::{forget, note, recorded};
use crate::lanes::schedule::{self, Plan, Reading};
use crate::lanes::services::{Limits, LaneState, LaneView, Shared};
use crate::lanes::worktree::{self, Lane};
use crate::plugin::RunOutcome;
use crate::workflow::term::Workflow;
use crate::workflow::{Roles, Run};

/// What a lane ends with.
pub(super) struct Ended {
    /// the lane's atoms all ended met
    pub(super) result: Result<(), String>,
    /// a stop ended it (resumable), not a failure
    pub(super) stopped: bool,
    pub(super) reentry: Option<crate::workflow::repair::Reentry>,
    pub(super) spent: bool,
    pub(super) redirects: Vec<files::Redirect>,
    pub(super) state_seed: Vec<(std::path::PathBuf, u64)>,
}

/// One lane's work: an item of a parallel `each`, or one item of a `par`, with the item of an enclosing `each` when there
/// is one.
#[derive(Clone)]
pub(super) struct Job {
    /// names the lane: the item's key, or the `par` item's
    pub(super) key: String,
    pub(super) item: Option<Item>,
    /// the `par` item this lane runs; the `each`'s body when none
    pub(super) only: Option<usize>,
}

/// What every lane's thread reads of the run.
pub(super) struct Env<'a> {
    /// the `each` or the `par`
    pub(super) term: &'a Workflow,
    /// its id: what its lanes and their records are named after
    pub(super) id: String,
    pub(super) spec: &'a WorkflowSpec,
    pub(super) list: Vec<Numbered>,
    pub(super) home: &'a Path,
    pub(super) project: &'a Path,
    pub(super) settings: &'a Settings,
    pub(super) vars: BTreeMap<String, String>,
    pub(super) roles: Option<&'a Roles>,
    pub(super) run: &'a Run,
    /// the run had come to its `--from` when it started the lanes: a lane begins where its run already is
    pub(super) begun: bool,
    /// a combinator above takes an unmet lane: a lane's unmet atom ends the lane unmet, not in the repair
    pub(super) handled: bool,
    pub(super) resume: bool,
    pub(super) phase: Option<String>,
    pub(super) base: &'a str,
    pub(super) seed: &'a [String],
    pub(super) target: &'a super::format::Target,
    /// the run settings a workflow file configured the run with: each lane's run takes them too
    pub(super) cfg: Option<crate::core::config::RelentlessConfig>,
}

/// The keys of a `par`'s items: each one's id, a second one with the same id numbered after it.
pub(super) fn par_keys(items: &[Workflow]) -> Vec<String> {
    let mut keys: Vec<String> = vec![];
    for t in items {
        let id = super::listing::id_of(t);
        let n = keys.iter().filter(|k| **k == id || k.starts_with(&format!("{id}-"))).count();
        keys.push(if n == 0 { id } else { format!("{id}-{}", n + 1) });
    }
    keys
}

/// The lanes of the `par` or the parallel `each` `w`: met when every lane ended done and was joined.
pub fn run(p: &Exec, w: &Workflow, item: Option<&Item>) -> Result<bool, Fatal> {
    let id = super::listing::id_of(w);
    match w {
        Workflow::Each { items_source, lanes, .. } => {
            let Some(items) = p.items(&id, items_source, item)? else { return Ok(true) };
            let jobs = items.into_iter().map(|i| Job { key: i.key.clone(), item: Some(i), only: None }).collect();
            let par = lanes.clone().expect("an each with lanes");
            run_jobs(p, w, &id, jobs, &par).map(|()| true)
        }
        Workflow::Par { items, lanes, .. } => {
            let keys = par_keys(items);
            let mut jobs: Vec<Job> = keys.iter().enumerate().map(|(i, k)| Job { key: k.clone(), item: item.cloned(), only: Some(i) }).collect();
            // `--from` naming one of them runs it alone: its siblings are neither before nor after it
            if let Some(from) = p.run.from.as_deref().filter(|f| !p.began() && jobs.iter().any(|j| j.key == *f)) {
                jobs.retain(|j| j.key == from);
            }
            let par = lanes.clone().unwrap_or(Parallel { max: jobs.len().max(1), fail_fast: false, seed: vec![], target: Default::default() });
            let children: Vec<String> = jobs.iter().map(|j| j.key.clone()).collect();
            run_jobs(p, w, &id, jobs, &par)?;
            p.passed(&children);
            Ok(true)
        }
        _ => unreachable!("a par or an each"),
    }
}

/// The lanes of `jobs`: started `par.max` at a time, joined in the order of `jobs` up to the first that did not end done.
fn run_jobs(p: &Exec, w: &Workflow, id: &str, jobs: Vec<Job>, par: &Parallel) -> Result<(), Fatal> {
    let keys: Vec<String> = jobs.iter().map(|j| j.key.clone()).collect();
    if let Some(clash) = crate::lanes::collisions(&keys).first() {
        return Err(anyhow!("atom `{id}`: keys that become one name in a lane's folder and branch: {clash}").into());
    }
    let project = p.project.clone();
    if worktree::toplevel(&project).is_none() {
        return Err(anyhow!("atom `{id}`: a `par` needs the project in a git repository: a lane is a worktree of it").into());
    }
    // the run boots here (its guard, its bus): the operator's stop and pause can reach it while the lanes work
    p.check_limits()?;
    // what an atom of this run staged is kept first: a lane starts from what the run kept
    if p.unattempted_span().is_some() && p.spans.get() == 0 {
        Relentless::attempt(p)?;
    }
    let resume = p.resumes();
    // a `par` inside an `each` runs once per item: its lanes and the record of the joined ones are the item's
    let scope = match jobs.first().and_then(|j| j.item.as_ref()).filter(|_| matches!(w, Workflow::Par { .. })) {
        Some(item) => format!("{id}@{}", item.key),
        None => id.to_string(),
    };
    let joined = if resume { recorded(&project, &scope) } else { forget(&project, &scope) };
    // the ignore rules are committed here, as the first session would: otherwise every lane branch adds the file and the
    // join meets the run's own untracked copy
    crate::git::ensure_rlt_gitignored(&project);
    crate::workflow::commit(&project, &[".gitignore"], "Ignore rlt's runtime folders").map_err(Fatal::Other)?;
    if !resume && !crate::git::is_clean(&project) {
        return Err(anyhow!("atom `{id}`: the project has uncommitted changes, which the lanes' worktrees would not hold: commit them first").into());
    }
    let base = crate::git::git(&project, &["rev-parse", "HEAD"]).1;
    let name = project.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "project".into());
    let lanes: Vec<Lane> = keys.iter().map(|k| Lane::of(&project, &name, &scope, k)).collect();
    let todo: Vec<usize> = (0..keys.len()).filter(|i| !joined.contains(&keys[*i])).collect();
    if !resume {
        // lanes a run before this one left are not this run's: each starts fresh from the run's HEAD
        lanes.iter().filter(|l| l.exists()).for_each(|l| worktree::remove(&project, l));
    }
    let mut vars = p.shared.vars.clone();
    vars.extend(p.scoped.borrow().clone());
    let env = Env { term: w, id: id.to_string(), spec: &p.shared.spec, list: p.list.borrow().clone(), home: &p.home, project: &project,
                    settings: &p.settings, vars, roles: p.roles.as_ref(), run: &p.run, begun: p.began(), handled: p.handled.get() > 0,
                    resume, phase: p.phase_now(), base: &base, seed: &par.seed, target: &par.target, cfg: p.file_config() };
    let services = Shared::new(Limits::default());
    let plan = Plan { keys: todo.iter().map(|i| keys[*i].clone()).collect(), max: par.max, fail_fast: par.fail_fast };
    let forwarder = Forwarder::new(&project, &lanes, &todo, &services);
    p.info(&format!("{id}: {} lane(s), {} at once", todo.len(), par.max));
    let results = schedule::run(
        &plan,
        &services,
        &|running| forwarder.tick(running.iter().map(|r| todo[*r]).collect::<Vec<_>>().as_slice()),
        &|n, _key| lane_body(&env, &lanes[todo[n]], &jobs[todo[n]], &services),
        &Reading { failed: &|e: &Ended| e.result.is_err(),
                   panicked: &|why| Ended { result: Err(format!("panic: {why}")), stopped: false, reentry: None, spent: false,
                                            redirects: vec![], state_seed: vec![] } },
    );
    forwarder.tick(&[]);
    finish(p, id, (&lanes, &todo), results, &services, &forwarder)
}

/// Joins the lanes in item order until the first that isn't done, records them, and ends the `each` as the lanes did.
/// Why the lane's own run ended, from the report it left in its worktree (`stop_reason`), cut to a line or two; none when it left none.
fn lane_reason(lane: &Lane) -> Option<String> {
    let text = std::fs::read_to_string(crate::paths::private_dir(&lane.dir).join("report.json")).ok()?;
    let report: serde_json::Value = serde_json::from_str(&text).ok()?;
    let reason = report["stop_reason"].as_str()?.trim();
    (!reason.is_empty()).then(|| crate::util::truncate(reason, 700))
}

fn finish(p: &Exec, id: &str, (lanes, todo): (&[Lane], &[usize]), results: Vec<Option<Ended>>, services: &Arc<Shared>, forward: &Forwarder)
          -> Result<(), Fatal> {
    let (mut clean, mut failure, mut reentry, mut spent) = (true, None::<String>, None::<crate::workflow::repair::Reentry>, false);
    for (n, result) in results.into_iter().enumerate() {
        let lane = &lanes[todo[n]];
        let Some(ended) = result else {
            clean = false;
            p.record(&format!("{}:{}", id, lane.key), "lane", false, "not started: the run was stopped or a lane failed first");
            continue;
        };
        spent |= ended.spent;
        if let Some(r) = ended.reentry.clone() {
            // the earliest atom in process order any lane asked for; a later request names the lane that made it
            reentry = Some(reentry.map_or(r.clone(), |held| earlier(p, held, r)));
        }
        match (&ended.result, clean) {
            (Ok(()), true) => match join_one(p, id, lane, &ended) {
                Ok(()) => {}
                Err(why) => {
                    clean = false;
                    failure.get_or_insert(why);
                }
            },
            (Ok(()), false) => p.record(&format!("{}:{}", id, lane.key), "lane", true, "done; its join waits for the lane before it"),
            (Err(why), _) => {
                clean = false;
                let state = if ended.stopped { "stopped" } else { "failed" };
                // the lane's own end says why (the atom's reason is in its report, in its kept worktree): the run's record keeps it
                let why = match lane_reason(lane) {
                    Some(reason) => format!("{why}: {reason}"),
                    None => why.clone(),
                };
                p.record(&format!("{}:{}", id, lane.key), "lane", false, &format!("{state}: {why}"));
                if !ended.stopped {
                    failure.get_or_insert(format!("lane `{}` failed: {why}", lane.key));
                } else if services.stop_reason().is_none() {
                    // stopped, and the run was not told to stop: the lane's work is missing, so the run must not go on as if it were done
                    failure.get_or_insert(format!("lane `{}` was stopped, and the run was not: {why}", lane.key));
                }
            }
        }
    }
    forward.finished();
    p.flush()?;
    if let Some(r) = reentry {
        crate::workflow::repair::ask_reentry_from_lanes(r);
    }
    if spent {
        crate::workflow::repair::limit_spent_from_lanes();
    }
    if let Some(why) = services.stop_reason() {
        if services.ceiling_hit().is_some() {
            return p.halt(format!("{}: {why}", id));
        }
        // the operator's stop reaches the run's own bus again, where the run ends the way a stop ends it
        if forward.requeue_stop(&why) {
            p.check_limits()?;
        }
    }
    match failure {
        // a combinator above takes an unmet `par` (a `choice` tries the next)
        Some(why) if p.handled.get() > 0 => Err(Fatal::Unmet(format!("{id}: {why}"))),
        Some(why) => p.halt(format!("{id}: {why}")),
        None => Ok(()),
    }
}

/// Of two re-entry requests, the one whose atom comes first in the workflow.
fn earlier(p: &Exec, a: crate::workflow::repair::Reentry, b: crate::workflow::repair::Reentry) -> crate::workflow::repair::Reentry {
    let list = p.list.borrow();
    let at = |step: &str| list.iter().position(|s| s.id == step || s.number.as_deref() == Some(step)).unwrap_or(usize::MAX);
    if at(&b.0) < at(&a.0) { b } else { a }
}

/// Merges one done lane into the run's branch and takes back what it kept apart; the worktree and the branch go.
fn join_one(p: &Exec, id: &str, lane: &Lane, ended: &Ended) -> Result<(), String> {
    let project = &p.project;
    let label = format!("{}:{}", id, lane.key);
    match join::join(project, lane) {
        Joined::Merged(tip) | Joined::Already(tip) => {
            files::take_back(project, &lane.dir, &lane.key, &ended.redirects);
            files::take_back_state(project, &lane.dir, &lane.key, &ended.state_seed);
            note(project, &lane.each, &lane.key, &tip);
            p.record(&label, "lane", true, &format!("joined at {}", &tip[..tip.len().min(10)]));
            worktree::remove(project, lane);
            Ok(())
        }
        Joined::Conflict(found) => {
            let why = format!("lane `{}` conflicts with the lanes joined before it in {}: merge `{}` by hand (`git merge {}`), then `--resume`",
                              lane.key, found.join(", "), lane.branch, lane.branch);
            p.record(&label, "lane", false, &why);
            Err(why)
        }
        Joined::Failed(err) => {
            let why = format!("lane `{}`: joining it failed: {err}", lane.key);
            p.record(&label, "lane", false, &why);
            Err(why)
        }
    }
}

/// One lane, on its own thread: the worktree, the engine instance and the item's atoms.
fn lane_body(env: &Env, lane: &Lane, job: &Job, services: &Arc<Shared>) -> Ended {
    services.view(LaneView { state: LaneState::Running, started: Some(crate::util::now_epoch()), ..LaneView::queued(&lane.key) });
    if env.target.kind != super::format::TargetKind::Local {
        let ended = super::lane_remote::run(env, lane, job, services, env.target);
        let state = match (&ended.result, ended.stopped) {
            (Ok(()), _) => LaneState::Done,
            (Err(_), true) => LaneState::Stopped,
            (Err(_), false) => LaneState::Failed,
        };
        services.view(LaneView { state, ended: Some(crate::util::now_epoch()), ..LaneView::queued(&lane.key) });
        return ended;
    }
    let existed = lane.exists();
    let setup = worktree::add(env.project, lane, env.base).map_err(Fatal::from_message);
    let mut ended = Ended { result: Ok(()), stopped: false, reentry: None, spent: false, redirects: vec![], state_seed: vec![] };
    let outcome = setup.and_then(|()| {
        if !existed {
            worktree::seed(env.project, &lane.dir, env.seed);
            files::seed_state(env.project, &lane.dir);
        }
        ended.state_seed = files::state_lengths_kept(env.project, &lane.dir);
        let (spec, redirects) = files::redirected(env.spec, env.project, &lane.dir);
        ended.redirects = redirects;
        steps(env, lane, job, &spec, (services, existed))
    });
    let (reentry, spent) = crate::workflow::repair::take_requests();
    (ended.reentry, ended.spent) = (reentry, spent);
    if let Err(e) = outcome {
        ended.stopped = matches!(e, Fatal::Ended(RunOutcome::Stopped | RunOutcome::Disk));
        ended.result = Err(e.to_string());
    }
    let state = match (&ended.result, ended.stopped) {
        (Ok(()), _) => LaneState::Done,
        (Err(_), true) => LaneState::Stopped,
        (Err(_), false) => LaneState::Failed,
    };
    services.view(LaneView { state, ended: Some(crate::util::now_epoch()), ..LaneView::queued(&lane.key) });
    ended
}

/// The lane's engine instance, built here on the lane's thread and made current there (a Rust function in the lane's term
/// runs in the lane's worktree), and the term the job names.
pub(super) fn steps(env: &Env, lane: &Lane, job: &Job, spec: &WorkflowSpec, (services, existed): (&Arc<Shared>, bool)) -> Result<(), Fatal> {
    let svc: Arc<Shared> = services.clone();
    let opts = Opts { resume: env.resume && existed };
    let opened = match &env.cfg {
        Some(cfg) => Relentless::open_configured(&lane.dir, cfg.clone(), opts)?,
        None => Relentless::open_with(&lane.dir, opts)?,
    };
    let mut rlt = opened
        .project_name(&lane.project)
        .lanes(svc, &lane.key)
        .folder(env.home)
        .memory(spec.memory.enabled)
        .vars(env.vars.clone())
        .user_settings(spec.user_settings)
        .user_env(spec.user_env.clone())
        .on_regression(if spec.on_regression == "rollback" { crate::driver::OnRegression::Rollback } else { crate::driver::OnRegression::Annotate })
        .evaluator_timeout(spec.evaluator.timeout)
        .min_free_disk(spec.min_free_disk.unwrap_or_default());
    if let Some(roles) = &spec.roles {
        rlt = rlt.roles(roles.clone());
    }
    rlt = rlt.system_prompt(standing::text(spec.run.system_prompt.as_ref(), standing::SYSTEM, env.home)?);
    let force = run::repair(spec, env.home, &lane.dir, &env.vars, env.roles)?;
    let init = Init { spec: spec.clone(), list: env.list.clone(), home: env.home.to_path_buf(), settings: env.settings.clone(),
                      vars: env.vars.clone(), roles: env.roles.cloned(), force };
    let p = std::rc::Rc::new(Exec::new_lane(rlt, env.run.clone(), init, (env.phase.clone(), env.begun)));
    p.handled.set(u32::from(env.handled));
    let _current = crate::driver::current::enter_exec(p.clone());
    let body = match (env.term, job.only) {
        (Workflow::Each { body, .. }, _) => body.as_ref(),
        (Workflow::Par { items, .. }, Some(i)) => &items[i],
        _ => return Err(Fatal::from_message(format!("lane `{}`: no term to run", lane.key))),
    };
    if !p.term(body, job.item.as_ref())? {
        return Err(Fatal::Unmet(format!("lane `{}` was not met", lane.key)));
    }
    p.finish_lane()?;
    p.finish_with(RunOutcome::GoalsMet, "the lane is done");
    Ok(())
}

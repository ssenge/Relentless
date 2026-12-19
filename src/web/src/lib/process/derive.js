// What the process page computes from a run's profile (`/api/process?report=profile`): times by kind of work, the
// steps' checks, the tool time, notes and hot spots. Pure functions; nothing here knows what a process is for.

export const CATS = [
  ['agent', 'worker session'], ['round', 'round session'], ['critic', 'critic review'], ['check', 'step check'],
  ['hooks', 'entry / exit hooks'], ['repair', 'repair'], ['human', 'human wait'], ['driver', 'driver (git, merge, setup)']
];
export const LABEL = Object.fromEntries(CATS);
export const ROLE_CAT = { do: 'agent', check: 'check', critique: 'critic', round: 'round', hooks: 'hooks', repair: 'repair', human: 'human' };
export const KIND = {
  done: 'done', tool: 'tool step', gate: 'gate', approval: 'gate', unchanged: 'ran again, changed nothing', skipped: 'skipped', repair: 'repair',
  accepted: 'kept by a human', refreshed: 'refreshed: reads unchanged, postcondition met', stale: 'refresh check failed: runs again'
};
export const STATE = {
  done: 'done', after_rounds: 'done after rounds', again: 'done again (re-entered, redone or failed before)', running: 'running now',
  failed: 'failed', refreshed: 'refreshed (re-entered before it, nothing it reads changed)', ahead: 'not reached yet', skipped: "skipped: doesn't apply", notrun: 'not run: the run passed it', off: 'switched off'
};

export const min = (secs) => (secs / 60).toFixed(1);
export const dur = (secs) => (secs < 60 ? `${Math.round(secs)} s` : `${min(secs)} min`);
export const pct = (f) => `${(100 * f).toFixed(0)}%`;
export const short = (m) => (m ? m.replace(/^claude-/, '') : "its default model");

/** A step name "2.1 Fetch" as ["2.1", "Fetch"]. */
export function split(name) {
  const i = name.indexOf(' ');
  return i < 0 ? [name, ''] : [name.slice(0, i), name.slice(i + 1)];
}

/** Seconds per kind of work. */
export function byCat(segments) {
  const out = Object.fromEntries(CATS.map(([c]) => [c, 0]));
  for (const s of segments ?? []) out[s.cat] = (out[s.cat] || 0) + (s.end - s.start);
  return out;
}

/** Time at least one tool ran; calls that overlap (several in one turn) count once. */
export function toolSecs(step) {
  let total = 0;
  let until = -Infinity;
  for (const x of [...(step.tools ?? [])].sort((a, b) => a.start - b.start)) {
    total += Math.max(0, x.end - Math.max(x.start, until));
    until = Math.max(until, x.end);
  }
  return total;
}

export const sessionSecs = (s) => s.cats.agent + s.cats.round + s.cats.repair;

/** The share of an agent step's session time spent waiting on its tools; null without a session or tool calls. */
export function toolShare(s) {
  return sessionSecs(s) > 0 && s.tools?.length ? Math.min(1, toolSecs(s) / sessionSecs(s)) : null;
}

/** "ai" (an agent worked), "human" (a gate) or "script". */
export function typeOf(s) {
  if (['gate', 'approval'].includes(s.kind)) return 'human';
  return s.agent || (s.segments ?? []).some((g) => g.cat === 'agent' || g.cat === 'round') ? 'ai' : 'script';
}

/** A pause longer than this between two stretches of work is a stop of the run (it was ended and started again), not work. */
export const STOP_SECS = 15 * 60;

/** The stops of a run: the gaps longer than `STOP_SECS` between stretches where something ran (a session, a check, a
 *  human's wait, a script), as `[{at, len}]`. The driver's own long waits and a step that spans a whole stop are not work. */
export function stopsOf(steps) {
  const spans = steps.flatMap((s) => ((s.segments ?? []).length ? s.segments : s.end - s.start < 6 * 3600 ? [s] : []))
    .filter((g) => !(g.cat === 'driver' && g.end - g.start > STOP_SECS))
    .map((g) => [g.start, g.end]).sort((a, b) => a[0] - b[0]);
  const out = [];
  let until = spans.length ? spans[0][1] : 0;
  for (const [a, b] of spans) {
    if (a - until > STOP_SECS) out.push({ at: until, len: a - until });
    until = Math.max(until, b);
  }
  return out;
}

const TIME = new Set(['start', 'end', 'round_at', 'at']);

/** The profile on the run's own clock: every time with the stops before it taken out, so a run that was stopped for
 *  days and resumed reads as the work it was. Returns the profile and the stops (their `at` on the new clock). */
export function compress(profile) {
  const stops = stopsOf(profile?.steps ?? []);
  if (!stops.length) return { profile, stops };
  const pos = (t) => t - stops.reduce((a, x) => a + Math.min(Math.max(0, t - x.at), x.len), 0);
  const walk = (v) => (Array.isArray(v) ? v.map(walk) : v && typeof v === 'object'
    ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, TIME.has(k) && typeof x === 'number' ? pos(x) : walk(x)])) : v);
  return {
    profile: { ...profile, start: pos(profile.start), end: pos(profile.end), steps: walk(profile.steps) },
    stops: stops.map((x) => ({ at: pos(x.at), len: x.len }))
  };
}

/** The profile with its totals: steps with their seconds and kinds of work, the phases in order, the names of the phases. */
export function derive(raw) {
  const { profile, stops } = compress(raw);
  const steps = (profile?.steps ?? []).map((s, i) => ({ ...s, i, secs: s.end - s.start, cats: byCat(s.segments), tools: s.tools ?? [], hooks: s.hooks ?? [] }));
  const stopped = stops.reduce((a, x) => a + x.len, 0);
  const wall = Math.max(1, (profile?.end ?? 0) - (profile?.start ?? 0));
  const all = byCat(steps.flatMap((s) => s.segments ?? []));
  const sessions = steps.flatMap((s) => s.segments ?? []).filter((g) => g.cat === 'agent' || g.cat === 'round').length;
  const phases = {};
  for (const s of steps) (phases[s.phase] ||= []).push(s);
  const names = Object.fromEntries((profile?.map?.phases ?? []).map((p) => [String(p.n), p.name]));
  return { steps, wall, stops, stopped, all, sessions, phases, names, start: profile?.start ?? 0, tokens: profile?.tokens ?? 0, cost: profile?.cost ?? 0, repair: profile?.repair ?? 0 };
}

export const phaseName = (d, p) => (p === 'end' ? 'Run end' : `${p} ${d.names[p] ?? ''}`.trim());

/** The figures of the head: the generic ones, then the process's own (`run.extra.kpis`). */
export function kpis(d, own = []) {
  const rounds = d.steps.reduce((a, s) => a + (s.rounds ?? 0), 0);
  return [
    { value: min(d.wall), unit: 'min', label: 'wall time' },
    { value: min(d.wall - d.all.human), unit: 'min', label: 'machine time' },
    { value: min(d.all.agent + d.all.round), unit: 'min', label: 'in agent sessions' },
    { value: d.sessions, label: 'agent sessions' },
    { value: rounds, label: 'rounds' },
    { value: d.repair, label: 'repair calls' },
    { value: (d.tokens / 1000).toFixed(0), unit: 'k', label: 'tokens' },
    { value: `$${Number(d.cost).toFixed(2)}`, label: 'agent cost' },
    ...own
  ];
}

/** A step's checks: the hooks around it (one line per hook with its last evaluation and how often it ran), the step's own checks and critics. */
export function checks(s) {
  const seen = new Map();
  for (const h of s.hooks ?? []) {
    const key = `${h.when}|${h.name}`;
    const prev = seen.get(key);
    seen.set(key, { ...h, runs: (prev?.runs || 0) + 1, failed: (prev?.failed || 0) + (h.met ? 0 : 1) });
  }
  const own = new Map();
  for (const g of (s.segments ?? []).filter((g) => g.cat === 'check' || g.cat === 'critic')) {
    const prev = own.get(g.label);
    own.set(g.label, { name: g.label, kind: g.cat === 'critic' ? 'critic' : 'check', met: g.met, why: g.why, runs: (prev?.runs || 0) + 1, failed: (prev?.failed || 0) + (g.met === false ? 1 : 0) });
  }
  const hooks = [...seen.values()];
  return {
    entry: hooks.filter((h) => h.when.endsWith('before')),
    exit: [...hooks.filter((h) => h.when.endsWith('after')).map((h) => ({ ...h, kind: h.when.startsWith('phase') ? h.when : 'hook' })), ...own.values()]
  };
}

/** The worker sessions per "agent · model", and the critics that ran. */
export function modelsUsed(steps) {
  const per = {};
  for (const s of steps) {
    const worker = (s.used ?? []).find((u) => u.role === 'worker');
    for (const g of (s.segments ?? []).filter((g) => g.cat === 'agent' || g.cat === 'round')) {
      const key = worker ? `${worker.agent} · ${short(worker.model)}` : 'unknown';
      per[key] ||= { n: 0, secs: 0 };
      per[key].n++;
      per[key].secs += g.end - g.start;
    }
  }
  const critics = [...new Set(steps.flatMap((s) => (s.used ?? []).filter((u) => u.role === 'critic').map((u) => `${u.agent} · ${short(u.model)}`)))];
  return { per, critics };
}

/** The notes under "where the time goes", as plain strings: slowest steps, rework, tool wait, models; then the process's own. */
export function notes(d, own = []) {
  if (!d.steps.length) return [...own];
  const slow = [...d.steps].sort((a, b) => b.secs - a.secs);
  const top3 = slow.slice(0, 3);
  const top3secs = top3.reduce((a, s) => a + s.secs, 0);
  const rework = d.all.round + d.all.critic;
  const inRounds = d.steps.filter((s) => s.rounds).map((s) => split(s.name)[0]).join(', ');
  const ai = d.steps.filter((s) => toolShare(s) !== null);
  const waited = ai.reduce((a, s) => a + toolSecs(s), 0);
  const inSessions = ai.reduce((a, s) => a + sessionSecs(s), 0);
  const mostTool = [...ai].sort((a, b) => toolSecs(b) - toolSecs(a)).slice(0, 3).map((s) => `${split(s.name)[0]} ${min(toolSecs(s))} of ${min(sessionSecs(s))} min`).join(', ');
  const { per, critics } = modelsUsed(d.steps);
  const models = Object.entries(per).sort((a, b) => b[1].secs - a[1].secs).map(([k, v]) => `${k} ${v.n}× (${min(v.secs)} min)`).join(', ');
  return [
    `The three slowest steps (${top3.map((s) => s.name).join(', ')}) take ${min(top3secs)} min, ${pct(top3secs / d.wall)} of the run.`,
    `Reviews and rounds take ${min(rework)} min (${pct(rework / d.wall)})${inRounds ? `; in rounds: ${inRounds}` : ''}.`,
    `Checks, hooks and the driver take ${min(d.all.check + d.all.hooks + d.all.driver)} min; humans ${min(d.all.human)} min.`,
    ai.length ? `Agent sessions wait on their tools ${min(waited)} of ${min(inSessions)} min (${pct(waited / Math.max(inSessions, 1))}); the rest is the model's turns. Most: ${mostTool}.` : '',
    models ? `Worker sessions by model: ${models}${critics.length ? `; critic: ${critics.join(', ')}` : ''}.` : '',
    ...own
  ].filter(Boolean);
}

/** One row per phase: seconds in total and by kind of work, and the rounds. */
export function phaseTotals(d) {
  return Object.entries(d.phases).map(([p, list]) => ({
    phase: p, name: phaseName(d, p), secs: list.reduce((a, s) => a + s.secs, 0),
    cats: byCat(list.flatMap((s) => s.segments ?? [])), rounds: list.reduce((a, s) => a + (s.rounds ?? 0), 0)
  }));
}

/** The n slowest steps. */
export const hotSpots = (steps, n = 10) => [...steps].sort((a, b) => b.secs - a.secs).slice(0, n);

/** What the chosen what-if options save in a step: at most its own time, however many options touch it. */
export function savedOf(step, options, chosen) {
  return Math.min(step.secs, options.filter((o) => chosen.has(o.id)).reduce((a, o) => a + (o.saves?.[step.name] || 0), 0));
}

/** The run's time axis ticks (minutes) so that at most about a dozen labels show. */
export function ticks(wall) {
  const every = [5, 10, 15, 30, 60, 120, 240, 480, 1440].find((n) => wall / 60 / n <= 12) ?? Math.ceil(wall / 60 / 12 / 1440) * 1440;
  const out = [];
  for (let m = 0; m * 60 <= wall; m += every) out.push({ at: (100 * m * 60) / wall, label: m < 120 ? `${m}′` : m < 2880 ? `${(m / 60).toFixed(m % 60 ? 1 : 0)} h` : `${Math.round(m / 1440)} d` });
  return out;
}

/** The attempts of a map step (its profile results with their parts), for the folded substeps under the chip. */
export function attemptsOf(map, steps) {
  return steps.filter((x) => split(x.name)[0] === map.n).map((x) => ({ kind: x.kind, met: x.met, parts: x.parts ?? [] })).filter((a) => a.parts.length);
}

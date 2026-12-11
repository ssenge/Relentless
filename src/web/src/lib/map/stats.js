// The numbers on the stats bar, folded from the events played so far. Pure.

/** An empty tally. */
export function empty() {
  return { read: new Set(), written: new Set(), runs: 0, words: 0, tokens: 0, last: new Map(), done: new Set(), events: 0 };
}

/** Fold one event into the tally. */
export function add(s, e) {
  s.events++;
  for (const p of e.paths ?? []) {
    if (e.kind === 'read') s.read.add(p);
    else if (e.kind === 'edit' || e.kind === 'write') s.written.add(p);
  }
  if (e.kind === 'run') s.runs++;
  if (e.kind === 'think') s.words++;
  s.tokens += e.tokens ?? 0;
  if (e.session) {
    s.last.set(e.session, e.ts_ms);
    if (e.kind === 'result') s.done.add(e.session);
  }
  return s;
}

/** Sessions that did something in the last `window` ms of run time and have not finished. */
export function active(s, nowMs, window = 90_000) {
  let n = 0;
  for (const [id, t] of s.last) if (!s.done.has(id) && nowMs - t <= window && nowMs >= t) n++;
  return n;
}

/** Output tokens per second over the last `window` ms, from the events (given with their times). */
export function rate(events, nowMs, window = 30_000) {
  let sum = 0;
  for (let i = events.length - 1; i >= 0 && events[i].ts_ms > nowMs - window; i--) if (events[i].ts_ms <= nowMs) sum += events[i].tokens ?? 0;
  return sum / (window / 1000);
}

/** `1h 05m`, `4m 07s`, `35s`. */
export function duration(ms) {
  const s = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const pad = (n) => String(n).padStart(2, '0');
  return h ? `${h}h ${pad(m)}m` : m ? `${m}m ${pad(s % 60)}s` : `${s}s`;
}

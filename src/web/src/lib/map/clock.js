// The replay clock: the recorded events keep their times, but a quiet stretch plays in a moment and a burst
// plays faster than it happened, so a run of hours fits in minutes. Pure: no DOM, no timers.

/** A gap between two events longer than this (run ms) is a quiet stretch. */
export const GAP = 4000;
/** A quiet stretch plays in this many ms. */
export const GAP_PLAY = 1200;
/** Inside a burst, run time is played this many times faster. */
export const BURST_SPEED = 8;

/** When each event plays, in replay ms from the start: `{at, total}` (`at[i]` for `events[i]`, sorted by `ts_ms`). */
export function timeline(events) {
  const at = [];
  let t = 0;
  for (let i = 0; i < events.length; i++) {
    if (i > 0) {
      const gap = Math.max(0, events[i].ts_ms - events[i - 1].ts_ms);
      t += gap > GAP ? GAP_PLAY : gap / BURST_SPEED;
    }
    at.push(t);
  }
  return { at, total: t };
}

/** How many events have played at replay time `t` (those with `at <= t`). */
export function cursor(tl, t) {
  let lo = 0;
  let hi = tl.at.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (tl.at[mid] <= t) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** The run's own time (ms since the epoch) that replay time `t` stands for, interpolated between two events. */
export function runTime(events, tl, t) {
  const n = cursor(tl, t);
  if (events.length === 0) return 0;
  if (n === 0) return events[0].ts_ms;
  if (n === events.length) return events[n - 1].ts_ms;
  const span = tl.at[n] - tl.at[n - 1];
  const frac = span > 0 ? (t - tl.at[n - 1]) / span : 0;
  return events[n - 1].ts_ms + frac * (events[n].ts_ms - events[n - 1].ts_ms);
}

/** The replay time of the phase marks: the first event of each step, as `{step, at}` in order. */
export function marks(events, tl) {
  const out = [];
  events.forEach((e, i) => {
    if (e.step && out[out.length - 1]?.step !== e.step) out.push({ step: e.step, at: tl.at[i] });
  });
  return out;
}

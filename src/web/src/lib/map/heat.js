// Heat: a node an agent touches lights up and cools slowly, over minutes of the run's own time, so a quiet
// stretch still shows where the work was. Pure.

/** The run time (ms) in which a touch loses half its heat. */
export const HALF_LIFE = 180_000;

/** 1 at the touch, halving every `half` ms; 0 for no touch or a touch still to come. */
export function heat(touchMs, nowMs, half = HALF_LIFE) {
  if (touchMs == null || nowMs < touchMs) return 0;
  return Math.pow(0.5, (nowMs - touchMs) / half);
}

/** A touch's colour at heat `h` (0..1): reads white-gold, writes hot orange; the colder, the nearer the node's own. */
export function lit(kind, h, base) {
  const hot = kind === 'read' ? [255, 232, 160] : [255, 120, 40];
  const from = parse(base);
  const mix = from.map((c, i) => Math.round(c + (hot[i] - c) * Math.min(1, h)));
  return `rgb(${mix[0]},${mix[1]},${mix[2]})`;
}

/** `#rrggbb` or `rgb(r,g,b)` as [r, g, b]. */
export function parse(color) {
  if (color.startsWith('#')) {
    const n = parseInt(color.slice(1), 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  }
  return color.match(/\d+/g).slice(0, 3).map(Number);
}

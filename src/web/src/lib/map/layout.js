// Where graph nodes start: one disc per community on a golden-angle spiral, each node at a fixed pseudo-random spot of
// its disc (seeded by its id), so the same graph always starts the same way and a node added later lands beside its own
// community. A force layout then relaxes this in the Graph component. Pure.

/** A stable 0..1 number from a string. */
export function unit(s, salt = 0) {
  let h = 2166136261 ^ salt;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return ((h >>> 0) % 100000) / 100000;
}

/** Start positions `Map<id, {x, y}>` for `nodes` (`{id, community}`); `keep` holds positions already settled, which stay. */
export function seed(nodes, keep = new Map()) {
  const sizes = new Map();
  for (const n of nodes) sizes.set(n.community, (sizes.get(n.community) ?? 0) + 1);
  const order = [...sizes.keys()].sort((a, b) => sizes.get(b) - sizes.get(a) || String(a).localeCompare(String(b)));
  const centre = new Map();
  let r = 0;
  order.forEach((c, i) => {
    const radius = 3 + 1.6 * Math.sqrt(sizes.get(c));
    const angle = i * 2.399963;
    r = i === 0 ? 0 : 14 * Math.sqrt(i) + 6;
    centre.set(c, { x: r * Math.cos(angle), y: r * Math.sin(angle), radius });
  });
  const out = new Map();
  for (const n of nodes) {
    if (keep.has(n.id)) {
      out.set(n.id, keep.get(n.id));
      continue;
    }
    const c = centre.get(n.community);
    const a = unit(n.id, 1) * Math.PI * 2;
    const d = Math.sqrt(unit(n.id, 2)) * c.radius;
    out.set(n.id, { x: c.x + d * Math.cos(a), y: c.y + d * Math.sin(a) });
  }
  return out;
}

/** A node colour for a community: muted, so the touch colours stand out. */
export function communityColor(c) {
  const hue = (Number(c) * 47 + 190) % 360;
  return hsl(Number.isFinite(hue) ? hue : 200, 0.32, 0.3);
}

/** `#rrggbb` from hue (0..360), saturation, lightness. */
export function hsl(h, s, l) {
  const k = (n) => (n + h / 30) % 12;
  const a = s * Math.min(l, 1 - l);
  const f = (n) => Math.round(255 * (l - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)))));
  return '#' + [f(0), f(8), f(4)].map((v) => v.toString(16).padStart(2, '0')).join('');
}

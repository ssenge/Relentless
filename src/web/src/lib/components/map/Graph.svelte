<script>
  // One side of the map: a graph of symbols (WebGL, sigma), grouped by community, lit by what the agents touch.
  // The page owns the clock and calls `render(frame)` every animation frame; this component owns only drawing.
  import { onMount, onDestroy } from 'svelte';
  import Graphology from 'graphology';
  import Sigma from 'sigma';
  import forceAtlas2 from 'graphology-layout-forceatlas2';
  import { seed, communityColor } from '$lib/map/layout.js';
  import { heat, lit } from '$lib/map/heat.js';
  import { brand } from '$lib/brand.svelte.js';

  let { graph = null, title = '', hideUntilWritten = false } = $props();

  let box;
  let sigma;
  let g;
  let frame = { now: 0, touches: new Map(), reveal: null, carried: null, sweeps: [] };
  let settled = new Map();
  let movedAt = 0;
  let followedAt = 0;
  let nodeCount = $state(0);
  let firstOf = new Map();   // file -> its first node, where a trace line attaches

  onMount(() => {
    g = new Graphology();
    sigma = new Sigma(g, box, {
      renderLabels: false,
      enableEdgeEvents: false,
      zIndex: true,
      defaultEdgeColor: '#2a3342',
      minCameraRatio: 0.05,
      maxCameraRatio: 4,
      nodeReducer: (id, a) => reduceNode(id, a),
      edgeReducer: (e, a) => reduceEdge(e, a)
    });
    // the human takes the camera: following waits 10 s after the last drag or wheel
    const moved = () => (movedAt = performance.now());
    box.addEventListener('mousedown', moved);
    box.addEventListener('wheel', moved, { passive: true });
  });

  onDestroy(() => sigma?.kill());

  // a new graph (the first, or a rebuilt one): settled nodes stay, new ones start beside their community
  $effect(() => {
    if (!g || !graph) return;
    const nodes = graph.nodes ?? [];
    const start = seed(nodes, settled);
    const known = new Set(nodes.map((n) => n.id));
    for (const id of g.nodes()) if (!known.has(id)) g.dropNode(id);
    for (const n of nodes) {
      const p = start.get(n.id);
      if (!g.hasNode(n.id)) {
        const base = communityColor(n.community);
        g.addNode(n.id, { x: p.x, y: p.y, size: n.kind === 'class' || n.kind === 'file' ? 2.6 : 1.4, color: base, base, file: n.file, line: n.line, name: n.label, zIndex: 0 });
      }
    }
    const edges = new Set();
    g.clearEdges();
    for (const e of graph.edges ?? []) {
      const key = e.source + '>' + e.target;
      if (edges.has(key) || !g.hasNode(e.source) || !g.hasNode(e.target) || e.source === e.target) continue;
      edges.add(key);
      g.addEdge(e.source, e.target, { size: 0.3 });
    }
    const fresh = nodes.filter((n) => !settled.has(n.id)).length;
    if (fresh > 0 && g.order > 1) {
      forceAtlas2.assign(g, { iterations: fresh === g.order ? 150 : 25, settings: { ...forceAtlas2.inferSettings(g), barnesHutOptimize: g.order > 400, gravity: 0.6, scalingRatio: 6, slowDown: 4 } });
    }
    g.forEachNode((id, a) => settled.set(id, { x: a.x, y: a.y }));
    firstOf = new Map();
    g.forEachNode((id, a) => a.file && !firstOf.has(a.file) && firstOf.set(a.file, id));
    nodeCount = g.order;
    sigma.refresh();
  });

  function hidden(a) {
    return hideUntilWritten && !(frame.reveal && frame.reveal.has(a.file));
  }

  function reduceNode(id, shown) {
    const a = { ...shown, ...g.getNodeAttributes(id) };   // sigma hands over its display data; the node's own come from the graph
    if (hidden(a)) return { ...shown, visibility: 'hidden' };
    const t = frame.touches.get(id);
    const h = t ? heat(t.t, frame.now) : 0;
    let color = a.base;
    if (frame.carried?.has(a.file)) color = brand.accentDim;
    if (h > 0.02) color = lit(t.kind, h, color);
    const sweep = frame.sweeps.find((s) => s.files.has(a.file));
    if (sweep) color = sweep.met ? '#3fb950' : '#d29922';
    return { ...shown, color, size: a.size * (1 + 0.9 * h) + (sweep ? 1 : 0), zIndex: h > 0.05 || sweep ? 2 : 0 };
  }

  function reduceEdge(e, a) {
    const [s, t] = g.extremities(e);
    if (hidden(g.getNodeAttributes(s)) || hidden(g.getNodeAttributes(t))) return { ...a, visibility: 'hidden' };
    const hs = frame.touches.get(s);
    const ht = frame.touches.get(t);
    const h = Math.max(hs ? heat(hs.t, frame.now) : 0, ht ? heat(ht.t, frame.now) : 0);
    return h > 0.05 ? { ...a, color: lit(hs && heat(hs.t, frame.now) >= (ht ? heat(ht.t, frame.now) : 0) ? hs.kind : ht.kind, h, '#2a3342'), size: 0.3 + 1.2 * h, zIndex: 1 } : a;
  }

  /** Draw one frame: `{now, touches: Map<id, {t, kind}>, reveal: Set<file>|null, carried: Set<file>|null, sweeps}`. */
  export function render(f) {
    frame = f;
    sigma?.refresh({ skipIndexation: true });
  }

  /** Where node `id` is on screen, relative to this graph's box; null when it is not drawn. */
  export function pointOf(id) {
    if (!sigma || !g?.hasNode(id) || hidden(g.getNodeAttributes(id))) return null;
    const d = sigma.getNodeDisplayData(id);
    return d ? sigma.framedGraphToViewport(d) : null;
  }

  /** The first node id of `file`, to attach a trace line to. */
  export function nodeOfFile(file) {
    return firstOf.get(file) ?? null;
  }

  /** Bring the camera to the nodes `ids` (at most every 1.5 s, and not within 10 s of the human moving it). */
  export function follow(ids) {
    const now = performance.now();
    if (!sigma || !ids.length || now - movedAt < 10_000 || now - followedAt < 1500) return;
    const ds = ids.map((id) => sigma.getNodeDisplayData(id)).filter(Boolean);
    if (!ds.length) return;
    followedAt = now;
    const x = ds.reduce((s, d) => s + d.x, 0) / ds.length;
    const y = ds.reduce((s, d) => s + d.y, 0) / ds.length;
    sigma.getCamera().animate({ x, y, ratio: 0.45 }, { duration: 900 });
  }

  /** The graph's box (for the trace layer's offsets). */
  export function element() {
    return box;
  }
</script>

<div class="side">
  <div class="title"><span>{title}</span><span class="n">{nodeCount ? nodeCount.toLocaleString() + ' nodes' : 'empty'}</span></div>
  <div class="canvas" bind:this={box}></div>
</div>

<style>
  .side { position: relative; overflow: hidden; min-width: 0; min-height: 0; display: flex; flex-direction: column; }
  .title { position: absolute; z-index: 3; top: 10px; left: 14px; right: 14px; display: flex; justify-content: space-between; pointer-events: none;
           font: 600 13px var(--font-sans); letter-spacing: 0.22em; text-transform: uppercase; color: var(--ink-2); }
  .n { letter-spacing: 0.05em; color: var(--ink-3); font-weight: 400; }
  .canvas { position: relative; overflow: hidden; flex: 1; min-height: 0; background: radial-gradient(ellipse at 50% 50%, #0b1018 0%, #05070b 80%); }
</style>

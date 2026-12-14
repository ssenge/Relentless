<script>
  // One side of the map: a graph of symbols (WebGL, sigma), grouped by community, lit by what the agents touch.
  // The page owns the clock and calls `render(frame)` every animation frame; this component owns only drawing.
  import { onMount, onDestroy } from 'svelte';
  import Graphology from 'graphology';
  import Sigma from 'sigma';
  import { sdfCircle, sdfSquare, sdfTriangle, sdfDiamond, sdfRectangle } from 'sigma/rendering';
  import forceAtlas2 from 'graphology-layout-forceatlas2';
  import { seed, communityColor } from '$lib/map/layout.js';
  import { heat, lit } from '$lib/map/heat.js';
  import { linkGroups, phrase } from '$lib/map/nodes.js';
  import { describeClass, edgeType } from '$lib/map/kinds.js';
  import { brand } from '$lib/brand.svelte.js';

  // `side` is 'before' or 'after'; `trace` pairs the files of the two sides; `query` and `peek` fetch the code of a picked node.
  let { graph = null, title = '', hideUntilWritten = false, side = 'before', trace = [], query = '', peek = true } = $props();

  let box;
  let sigma;
  let g;
  let frame = { now: 0, touches: new Map(), seen: new Map(), reveal: null, carried: null, sweeps: [] };
  let settled = new Map();
  let movedAt = 0;
  let followedAt = 0;
  let nodeCount = $state(0);
  let firstOf = new Map();   // file -> its first node, where a trace line attaches
  let picked = null;         // the node the human clicked
  let near = new Set();      // its neighbours
  let card = $state(null);   // what the panel shows of it
  let code = $state(null);   // the lines of the node's code: {from, lines}
  let activity = $state(null);   // what the run did with it: {reads, writes, last, step}
  let activitySig = '';
  let revealSig = -1;
  let tip = $state(null);    // the label under the pointer: {x, y, text}

  onMount(() => {
    g = new Graphology();
    sigma = new Sigma(g, box, {
      renderLabels: false,
      primitives: { nodes: { shapes: [sdfCircle(), sdfSquare(), sdfTriangle(), sdfDiamond(), sdfRectangle()] } },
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
    sigma.on('clickNode', ({ node }) => pick(node));
    sigma.on('clickStage', () => pick(null));
    sigma.on('enterNode', ({ node, event }) => {
      const a = g.getNodeAttributes(node);
      tip = { x: event.x, y: event.y, text: a.name, sub: [a.kind, a.file && a.file.split('/').pop()].filter(Boolean).join(' · ') };
      box.style.cursor = 'pointer';
    });
    sigma.on('leaveNode', () => { tip = null; box.style.cursor = ''; });
    sigma.on('moveBody', () => { if (tip) tip = null; });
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
        const cls = describeClass(n.kind, n.label);
        g.addNode(n.id, { x: p.x, y: p.y, size: cls.size, shape: cls.shape, cls: cls.id, color: base, base, file: n.file, line: n.line, name: n.label, kind: n.kind, group: n.group, zIndex: 0 });
      }
    }
    const edges = new Map();   // one edge per pair of nodes, which keeps every relation the pair has
    g.clearEdges();
    for (const e of graph.edges ?? []) {
      if (!g.hasNode(e.source) || !g.hasNode(e.target) || e.source === e.target) continue;
      const key = e.source + '>' + e.target;
      const have = edges.get(key);
      if (have) {
        const rel = g.getEdgeAttribute(have, 'relations');
        if (!rel.includes(e.relation)) rel.push(e.relation);
      } else {
        const t = edgeType([e.relation]);   // sigma draws an edge the moment it is added, so it has its colour at once
        edges.set(key, g.addEdge(e.source, e.target, { size: 1, relations: [e.relation], color: t.color, base: t.color }));
      }
    }
    g.forEachEdge((e, ea) => { const t = edgeType(ea.relations); g.mergeEdgeAttributes(e, { color: t.color, base: t.color, size: t.id === 'contains' ? 0.5 : 1 }); });
    if (picked && !g.hasNode(picked)) pick(null);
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
    if (id === picked) return { ...shown, shape: a.shape, color: '#ffffff', size: a.size * (1 + 0.9 * h) + 4, zIndex: 4 };
    const next = near.has(id);
    return { ...shown, shape: a.shape, color, size: a.size * (1 + 0.9 * h) * (next ? 1.5 : 1) + (sweep ? 1 : 0), zIndex: h > 0.05 || sweep || next ? 2 : 0 };
  }

  function reduceEdge(e, a) {
    const [s, t] = g.extremities(e);
    if (hidden(g.getNodeAttributes(s)) || hidden(g.getNodeAttributes(t))) return { ...a, visibility: 'hidden' };
    if (picked && (s === picked || t === picked)) return { ...a, color: '#a9bdd6', size: 1.1, zIndex: 3 };
    const hs = frame.touches.get(s);
    const ht = frame.touches.get(t);
    const h = Math.max(hs ? heat(hs.t, frame.now) : 0, ht ? heat(ht.t, frame.now) : 0);
    return h > 0.05 ? { ...a, color: lit(hs && heat(hs.t, frame.now) >= (ht ? heat(ht.t, frame.now) : 0) ? hs.kind : ht.kind, h, g.getEdgeAttribute(e, 'base') ?? '#4a5668'), size: 0.3 + 1.2 * h, zIndex: 1 } : a;
  }

  /** Draw one frame: `{now, touches: Map<id, {t, kind}>, reveal: Set<file>|null, carried: Set<file>|null, sweeps}`. */
  export function render(f) {
    frame = f;
    if (picked) keepPicked();
    sigma?.refresh({ skipIndexation: true });
  }

  /** The panel follows the run: a node that is hidden again leaves it, new neighbours join it, and its activity counts up. */
  function keepPicked() {
    if (hidden(g.getNodeAttributes(picked))) return pick(null);
    const size = frame.reveal?.size ?? -1;
    if (size !== revealSig) { revealSig = size; describe(picked); }
    const s = frame.seen?.get(picked);
    const sig = s ? `${s.reads}/${s.writes}` : '';
    if (sig !== activitySig) { activitySig = sig; activity = s ? { ...s } : null; }
  }

  /** Pick node `id` (null: nothing): its panel, its neighbours lit, its code. */
  function pick(id) {
    picked = id;
    code = null;
    if (!id) {
      near = new Set();
      card = null;
    } else {
      activitySig = '';
      describe(id);
      loadCode(g.getNodeAttributes(id));
    }
    sigma?.refresh({ skipIndexation: true });
  }

  /** The panel's facts of node `id`: what it is, where, what it links to (what the page shows of the graph) and its namesake across. */
  function describe(id) {
    const a = g.getNodeAttributes(id);
    const links = [];
    const take = (dir) => (_e, ea, s, t) => {
      const other = dir === 'out' ? t : s;
      if (hidden(g.getNodeAttributes(other))) return;
      for (const relation of ea.relations) links.push({ dir, relation, id: other });
    };
    g.forEachOutEdge(id, take('out'));
    g.forEachInEdge(id, take('in'));
    near = new Set(links.map((l) => l.id));
    const groups = linkGroups(links).map((gr) => ({ text: phrase(gr), n: gr.ids.length, more: Math.max(0, gr.ids.length - 6),
      items: [...new Set(gr.ids)].slice(0, 6).map((i) => ({ id: i, label: g.getNodeAttribute(i, 'name') })) }));
    const mine = side === 'before' ? 'before' : 'after';
    const pair = trace.find((p) => p[mine] === a.file);
    card = { label: a.name, kind: a.kind, cls: a.cls, group: a.group, file: a.file, line: a.line, links: links.length, groups, pair: pair ? pair[mine === 'before' ? 'after' : 'before'] : null };
  }

  async function loadCode(a) {
    if (!peek || !a.file) return;
    const from = a.line ?? 1;
    const r = await fetch(`/api/file${query ? query + '&' : '?'}path=${encodeURIComponent(a.file)}&from=${from}&to=${from + 13}`).catch(() => null);
    const j = r?.ok ? await r.json().catch(() => null) : null;
    if (j && picked && g.getNodeAttribute(picked, 'file') === a.file) code = { from: j.from, lines: j.lines };
  }

  /** The activity's last touch as a time of day. */
  const at = (ms) => new Date(ms).toLocaleTimeString();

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
  {#if tip && !card}<div class="tip" style="left:{tip.x + 12}px;top:{tip.y + 52}px"><b>{tip.text}</b><span>{tip.sub}</span></div>{/if}
  {#if card}
    <div class="panel" class:right={side === 'after'}>
      <button class="x" aria-label="close" onclick={() => pick(null)}>×</button>
      <div class="kind">{card.kind}{card.group ? ` · cluster “${card.group}”` : ''}</div>
      <h4>{card.label}</h4>
      {#if card.file}<div class="path">{card.file}{card.line ? ':' + card.line : ''}</div>{/if}
      {#if card.pair}<div class="pair">{side === 'before' ? 'replaced by' : 'replaces'} <b>{card.pair}</b></div>{/if}
      {#if activity}
        <div class="act">read {activity.reads}×, written {activity.writes}× in this run · last {at(activity.last)}{activity.step ? ` (${activity.step})` : ''}</div>
      {:else}<div class="act dim">no agent has touched it yet</div>{/if}
      {#if card.groups.length}
        <div class="links">
          {#each card.groups as gr (gr.text + gr.n)}
            <div><span class="rel">{gr.text} {gr.n}</span>
              {#each gr.items as it (it.id)}<button class="to" onclick={() => pick(it.id)}>{it.label}</button>{/each}{#if gr.more}<span class="dim"> and {gr.more} more</span>{/if}</div>
          {/each}
        </div>
      {:else}<div class="act dim">no links to other symbols</div>{/if}
      {#if code}<pre>{#each code.lines as l, i}<span><i>{code.from + i}</i>{l}
</span>{/each}</pre>{/if}
    </div>
  {/if}
</div>

<style>
  .side { position: relative; overflow: hidden; min-width: 0; min-height: 0; display: flex; flex-direction: column; }
  .title { position: absolute; z-index: 3; top: 10px; left: 14px; right: 14px; display: flex; justify-content: space-between; pointer-events: none;
           font: 600 13px var(--font-sans); letter-spacing: 0.22em; text-transform: uppercase; color: var(--ink-2); }
  .n { letter-spacing: 0.05em; color: var(--ink-3); font-weight: 400; }
  .tip { position: absolute; z-index: 4; pointer-events: none; display: flex; flex-direction: column; gap: 1px; max-width: 320px; padding: 5px 9px;
         background: #0d141c; border: 1px solid var(--border-strong); border-radius: 6px; font: 13px var(--font-sans); color: var(--ink); }
  .tip span { color: var(--ink-3); font-size: 12px; }
  .panel { position: absolute; z-index: 4; left: 10px; bottom: 38px; width: min(340px, 90%); max-height: 62%; overflow: auto; padding: 10px 12px 12px;
           background: rgba(10, 15, 22, 0.95); border: 1px solid var(--border-strong); border-radius: 8px; font: 13px/1.4 var(--font-sans); color: var(--ink-2); }
  .panel.right { left: auto; right: 10px; }
  .panel h4 { margin: 2px 0 2px; font-size: 16px; color: var(--ink); overflow-wrap: anywhere; }
  .panel .kind { font-size: 11px; letter-spacing: 0.08em; text-transform: uppercase; color: var(--ink-3); padding-right: 22px; }
  .panel .path { font: 12px var(--font-mono); color: var(--ink-3); overflow-wrap: anywhere; }
  .panel .pair { margin-top: 3px; } .panel .pair b { color: var(--ink); font: 12px var(--font-mono); overflow-wrap: anywhere; }
  .panel .act { margin-top: 5px; } .dim { color: var(--ink-3); }
  .panel .links { margin-top: 7px; display: grid; gap: 4px; }
  .rel { color: var(--ink-3); margin-right: 6px; }
  .to { font: inherit; font-size: 12px; color: var(--ink); background: #172130; border: 1px solid var(--border); border-radius: 10px; padding: 0 7px; margin: 0 4px 2px 0; cursor: pointer; }
  .to:hover { border-color: var(--border-strong); background: #1f2c40; }
  .x { position: absolute; right: 6px; top: 4px; font-size: 18px; line-height: 1; color: var(--ink-3); background: none; border: 0; cursor: pointer; }
  .panel pre { margin: 8px 0 0; padding: 6px 8px; background: #05070b; border-radius: 6px; font: 12px/1.35 var(--font-mono); color: var(--ink-2); overflow: auto; }
  .panel pre span { display: block; white-space: pre; } .panel pre i { display: inline-block; width: 3em; margin-right: 0.8em; text-align: right; color: var(--ink-3); font-style: normal; }
  .canvas { position: relative; overflow: hidden; flex: 1; min-height: 0; background: radial-gradient(ellipse at 50% 50%, #0b1018 0%, #05070b 80%); }
</style>

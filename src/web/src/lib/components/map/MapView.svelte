<script>
  // The live map as a component: on its own page (`/map`) or inside the run profile. The live map: the code a run reads (left) and the code it writes (right), lit by what the agents touch, with what
  // the agent is doing now and the run's numbers. `?replay=1` plays the recorded activity back, compressed; without it
  // the page follows the run that is going. Every light is a recorded event.
  import { onMount, onDestroy } from 'svelte';
  import { brand } from '$lib/brand.svelte.js';
  import { Feed, projectQuery } from '$lib/map/feed.svelte.js';
  import { timeline, cursor, runTime, marks as markList } from '$lib/map/clock.js';
  import { indexByFile, idsFor } from '$lib/map/nodes.js';
  import * as S from '$lib/map/stats.js';
  import Graph from '$lib/components/map/Graph.svelte';
  import TraceLayer from '$lib/components/map/TraceLayer.svelte';
  import ProcessRail from '$lib/components/map/ProcessRail.svelte';
  import LaneCards from '$lib/components/map/LaneCards.svelte';
  import Ticker from '$lib/components/map/Ticker.svelte';
  import CodePeek from '$lib/components/map/CodePeek.svelte';
  import Subtitles from '$lib/components/map/Subtitles.svelte';
  import GoalChecks from '$lib/components/map/GoalChecks.svelte';
  import StatsBar from '$lib/components/map/StatsBar.svelte';
  import Legend from '$lib/components/map/Legend.svelte';
  import Scrubber from '$lib/components/map/Scrubber.svelte';

  let { embedded = false, replay: replayAsked = null } = $props();
  const OTHERS = ['#ffb454', '#c792ea', '#7ee787', '#ff7b72', '#79c0ff'];
  const palette = () => [brand.accent, ...OTHERS];
  let feed = $state(null);
  let replay = $state(false);
  let query = $state('');
  let t = $state(0);               // replay time, ms
  let playing = $state(true);
  let speed = $state(1);
  let before, after, trace;        // component handles
  let raf = 0, lastTs = 0;

  // what has played so far
  let applied = 0;
  let touches = { before: new Map(), after: new Map() };
  let seen = { before: new Map(), after: new Map() };   // per node: how often it was read and written, and when last
  let reveal = new Set();
  let wrote = new Map();           // file -> run time of its last write
  let tally = S.empty();
  let sweptReviews = new Set();
  let sweeps = [];
  let lanes = {};
  let followIds = { before: [], after: [] };
  let tl = $state({ at: [], total: 0 });

  let nowMs = $state(0);
  let ticker = $state([]);
  let peekEvent = $state(null);
  let said = $state({ text: '', agent: '' });
  let laneList = $state([]);
  let statItems = $state([]);
  let steps = $state([]);
  let step = $state('');
  let frame = 0;

  const idxBefore = $derived(indexByFile(feed?.map?.before?.graph));
  const idxAfter = $derived(indexByFile(feed?.map?.after?.graph));
  const stepMarks = $derived(replay ? markList(feed?.events ?? [], tl) : []);
  const ask = $derived(feed?.live?.asks?.[0] ?? null);

  onMount(async () => {
    const params = new URLSearchParams(location.search);
    replay = replayAsked ?? params.has('replay');
    query = projectQuery(location.search);
    feed = new Feed(query);
    await feed.refreshMap();
    if (replay) {
      await feed.loadAll();
      tl = timeline(feed.events);
      feed.untilBuilt();
      t = Math.min(tl.total, 1000 * Number(params.get('at') ?? 0));
    } else feed.follow();
    feed.refreshState();
    if (!embedded) window.addEventListener('keydown', keys);
    raf = requestAnimationFrame(loop);
  });

  onDestroy(() => {
    cancelAnimationFrame(raf);
    feed?.stop();
    if (typeof window !== 'undefined') window.removeEventListener('keydown', keys);
  });

  function keys(e) {
    if (e.key === ' ' && replay) { e.preventDefault(); playing = !playing; }
    if (e.key === 'f') document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen();
  }

  function reset() {
    applied = 0;
    touches = { before: new Map(), after: new Map() };
    seen = { before: new Map(), after: new Map() };
    reveal = new Set(); wrote = new Map(); tally = S.empty(); lanes = {}; ticker = []; steps = [];
    peekEvent = null; said = { text: '', agent: '' };
  }

  const kindOf = (k) => (k === 'edit' || k === 'write' ? 'write' : 'read');

  /** Node `id`'s tally of reads and writes, for its panel. */
  function count(side, id, k, e) {
    const s = seen[side].get(id) ?? { reads: 0, writes: 0 };
    s[k === 'write' ? 'writes' : 'reads']++;
    Object.assign(s, { last: e.ts_ms, step: e.step });
    seen[side].set(id, s);
  }

  /** Fold one recorded event into everything the page shows. */
  function apply(e) {
    S.add(tally, e);
    const k = kindOf(e.kind);
    const hit = (side, idx) => idsFor(idx, e).map((id) => (touches[side].set(id, { t: e.ts_ms, kind: k }), count(side, id, k, e), id));
    followIds = { before: hit('before', idxBefore), after: hit('after', idxAfter) };
    if (k === 'write') for (const p of e.paths ?? []) { reveal.add(p); wrote.set(p, e.ts_ms); }
    if (e.step && !steps.includes(e.step)) steps = [...steps, e.step];
    if (e.kind !== 'think' && e.kind !== 'result') ticker = [e, ...ticker].slice(0, 12);
    if (e.kind === 'think') said = { text: e.text, agent: e.agent };
    if (['read', 'edit', 'write'].includes(e.kind) && e.paths?.length) peekEvent = e;
    const l = lanes[e.session] ?? (lanes[e.session] = { session: e.session, agent: e.agent, since: e.ts_ms, tokens: 0, color: palette()[Object.keys(lanes).length % 6] });
    Object.assign(l, { step: e.step, label: e.label, last: e.ts_ms, done: e.kind === 'result' });
    l.tokens += e.tokens ?? 0;
  }

  function checkReviews() {
    for (const r of feed.reviews ?? []) {
      const key = `${r.step}|${r.ts}`;
      if (sweptReviews.has(key)) continue;
      sweptReviews.add(key);
      const files = new Set(feed.events.filter((e) => e.step && r.step && e.step.includes(r.step) && ['edit', 'write'].includes(e.kind)).flatMap((e) => e.paths));
      if (files.size) sweeps.push({ files, met: !!r.met, until: performance.now() + 4000 });
    }
    sweeps = sweeps.filter((s) => s.until > performance.now());
  }

  function loop(ts) {
    raf = requestAnimationFrame(loop);
    if (!feed) return;
    const dt = lastTs ? ts - lastTs : 0;
    lastTs = ts;
    const events = feed.events;
    let n;
    if (replay) {
      if (playing && t < tl.total) t = Math.min(tl.total, t + dt * speed);
      n = cursor(tl, t);
      nowMs = runTime(events, tl, t);
    } else {
      n = events.length;
      nowMs = Date.now();
    }
    if (n < applied) reset();
    const moved = n > applied;
    while (applied < n) apply(events[applied++]);
    if (moved) { before?.follow(followIds.before); after?.follow(followIds.after); }
    if (!replay) checkReviews();
    draw(events, n);
  }

  function draw(events, n) {
    const carried = new Set();
    const pairs = [];
    const pts = feed.map?.trace ?? [];
    const origin = trace?.origin();
    const be = before?.element().getBoundingClientRect();
    const ae = after?.element().getBoundingClientRect();
    for (const p of pts.slice(0, 600)) {
      if (!reveal.has(p.after)) continue;
      carried.add(p.before);
      const a = before?.pointOf(before.nodeOfFile(p.before));
      const b = after?.pointOf(after.nodeOfFile(p.after));
      if (a && b && be && ae && origin) pairs.push({ a: { x: a.x + be.left - origin.x, y: a.y + be.top - origin.y }, b: { x: b.x + ae.left - origin.x, y: b.y + ae.top - origin.y }, t: wrote.get(p.after) });
    }
    const active = sweeps.filter((s) => s.until > performance.now());
    before?.render({ now: nowMs, touches: touches.before, seen: seen.before, reveal: null, carried, sweeps: active });
    after?.render({ now: nowMs, touches: touches.after, seen: seen.after, reveal, carried: null, sweeps: active });
    trace?.draw({ pairs, now: nowMs });
    if (frame++ % 6 === 0) refreshTexts(events, n);
  }

  function refreshTexts(events, n) {
    const first = events[0]?.ts_ms ?? nowMs;
    const goals = feed.live?.goals_total ? `${feed.live.goals_met}/${feed.live.goals_total}` : '—';
    laneList = Object.values(lanes).filter((l) => !l.done && nowMs - l.last < 120_000).slice(-4);
    step = events[Math.max(0, n - 1)]?.step ?? '';
    statItems = [
      { label: 'files read', value: tally.read.size.toLocaleString() },
      { label: 'files written', value: tally.written.size.toLocaleString() },
      { label: 'commands', value: tally.runs.toLocaleString() },
      { label: 'tokens', value: tally.tokens.toLocaleString() },
      { label: 'tokens / s', value: S.rate(events.slice(0, n), nowMs).toFixed(1) },
      { label: 'agents working', value: S.active(tally, nowMs) },
      { label: 'goals met', value: goals },
      { label: 'elapsed', value: S.duration(nowMs - first) }
    ];
  }
</script>

<div class="map" class:frozen={!!ask} class:embedded>
  <ProcessRail {steps} current={step} />
  <div class="stage">
    <Graph bind:this={before} graph={feed?.map?.before?.graph} title={feed?.map?.names?.before ?? 'before'} side="before" trace={feed?.map?.trace ?? []} {query} peek={feed?.map?.peek !== false} />
    <Graph bind:this={after} graph={feed?.map?.after?.graph} title={feed?.map?.names?.after ?? 'after'} side="after" hideUntilWritten={true} trace={feed?.map?.trace ?? []} {query} peek={feed?.map?.peek !== false} />
    <TraceLayer bind:this={trace} />
    <Legend />
    {#if feed?.error}<div class="err">{feed.error}</div>{/if}
    {#if replay && feed?.loaded && feed.events.length === 0}
      <div class="banner idle"><b>No activity recorded</b><span>This run ran before rlt recorded what its agents do (0.8.2 and later). A new run lights this map up and can be replayed here.</span></div>
    {/if}
    {#if ask}<div class="banner"><b>A human decides</b><span>{ask.question}</span></div>{/if}
  </div>
  <div class="now">
    <div class="col lane"><LaneCards lanes={laneList} now={nowMs} /><Subtitles text={said.text} agent={said.agent} /></div>
    <div class="col"><Ticker items={ticker} /></div>
    {#if feed?.map?.peek !== false}<div class="col wide"><CodePeek event={peekEvent} {query} /></div>{/if}
    <div class="col goal"><GoalChecks live={feed?.live} /></div>
  </div>
  {#if replay && tl.total > 0}<Scrubber bind:t total={tl.total} bind:playing bind:speed marks={stepMarks} />{/if}
  <StatsBar items={statItems} />
</div>

<style>
  .map { --ink: #e6edf3; --ink-2: #adb7c2; --ink-3: #7d8894; --border: #2a313c; --border-strong: #3a4250; 
          --good: #3fb950; --warning: #d29922; --critical: #f0645a; --font-mono: ui-monospace, 'SFMono-Regular', Menlo, monospace; --font-sans: -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif;
          display: grid; grid-template-rows: auto 1fr 24vh auto auto; height: 100vh; color: var(--ink); background: #05070b; }
  .map.embedded { height: min(80vh, 780px); border-radius: var(--radius); overflow: hidden; border: 1px solid var(--border); grid-template-rows: auto 1fr 170px auto auto; }
  .stage { position: relative; display: grid; grid-template-columns: 1fr 1fr; gap: 2px; min-height: 0; overflow: hidden; background: #1a2230; }
  .now { display: grid; grid-template-columns: 1.1fr 1fr 1.6fr 0.9fr; gap: 20px; padding: 12px 20px; border-top: 1px solid var(--border); min-height: 0; overflow: hidden; }
  .col { min-width: 0; min-height: 0; overflow: hidden; }
  .lane { display: flex; flex-direction: column; gap: 10px; }
  .frozen .stage { filter: saturate(0.3) brightness(0.55); }
  .banner { position: absolute; z-index: 5; left: 50%; top: 18px; transform: translateX(-50%); display: flex; flex-direction: column; gap: 4px; max-width: 70%; padding: 12px 22px;
            background: #1b1406; border: 1px solid var(--warning); border-radius: 8px; box-shadow: var(--shadow); }
  .banner.idle { background: #0d141c; border-color: var(--border-strong); top: auto; bottom: 18px; }
  .banner.idle b { color: var(--ink-2); }
  .banner.idle span { font-size: 15px; color: var(--ink-2); }
  .banner b { font-size: 13px; letter-spacing: 0.22em; text-transform: uppercase; color: var(--warning); }
  .banner span { font-size: 20px; color: var(--ink); }
  .err { position: absolute; z-index: 5; bottom: 12px; left: 50%; transform: translateX(-50%); padding: 8px 16px; background: #2a1210; color: var(--critical); border-radius: 6px; font-size: 16px; }
</style>

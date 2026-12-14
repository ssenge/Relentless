<script>
  import { onMount, onDestroy } from 'svelte';
  import Breakdown from '$lib/components/process/Breakdown.svelte';
  import Checkpoints from '$lib/components/process/Checkpoints.svelte';
  import Facts from '$lib/components/process/Facts.svelte';
  import HotSpots from '$lib/components/process/HotSpots.svelte';
  import Kpis from '$lib/components/process/Kpis.svelte';
  import Live from '$lib/components/process/Live.svelte';
  import PhaseMap from '$lib/components/process/PhaseMap.svelte';
  import Projects from '$lib/components/process/Projects.svelte';
  import RunControls from '$lib/components/process/RunControls.svelte';
  import StepDetail from '$lib/components/process/StepDetail.svelte';
  import TimeAxis from '$lib/components/process/TimeAxis.svelte';
  import WhatIf from '$lib/components/process/WhatIf.svelte';
  import MapView from '$lib/components/map/MapView.svelte';
  import { brand } from '$lib/brand.svelte.js';
  import { derive, kpis, notes, split } from '$lib/process/derive.js';

  // A process run (rlt run <process file>): the projects of `rlt serve --projects` and the new-project form; for one project where
  // the run is (the map and its substeps), what waits for a human, the controls, the figures, where the time went, a step in
  // full and the process's own what-if. What a process adds comes through its overlay (`ui.overlay`); rlt knows nothing of it.
  let map = $state(null);
  let profile = $state(null);
  let checkpoints = $state([]);
  let running = $state(false);
  let live = $state(null);        // the running session's state (`/api/state`)
  let reviews = $state([]);       // the critics' last verdicts
  let projects = $state(null);    // {projects, folder} of a projects folder
  let form = $state(null);        // the process's new-project form
  let selected = $state(null);    // the number of the step whose details are open
  let chosen = $state(new Set()); // the what-if options that count
  let showSaved = $state(true);
  let error = $state('');
  let query = $state('');         // `?p=<project>`, passed on to every call
  let listing = $state(false);    // the projects page, not a run's
  let mapOn = $state(false);      // the process declares a live map (`ui.map`)
  let mapReady = $state(false);   // the first load is done: whether the run still goes decides live or replay
  let timer;
  let signature = '';
  let loading = false;
  let fetchingProfile = false;

  const get = (path) => fetch(path).then(async (r) => ({ status: r.status, ok: r.ok, body: await r.json().catch(() => null) }));
  const join = (path, more) => `${path}${query ? query + '&' : '?'}${more}`;

  const d = $derived(derive(profile));
  const own = $derived(profile?.extra ?? {});
  const whatif = $derived(own.whatif?.options?.length ? own.whatif : null);
  const generic = ['kpis', 'notes', 'whatif'];
  const facts = $derived(Object.fromEntries(Object.entries(own).filter(([k]) => !generic.includes(k))));
  const mapSteps = $derived((map?.phases ?? []).flatMap((p) => p.steps));
  const mapStep = $derived(mapSteps.find((s) => s.n === selected) ?? null);
  const step = $derived(d.steps.findLast((s) => split(s.name)[0] === selected) ?? null);
  const stopLen = (s) => (s >= 172800 ? `${Math.round(s / 86400)} days` : s >= 7200 ? `${Math.round(s / 3600)} h` : `${Math.round(s / 60)} min`);
  const project = $derived(query ? decodeURIComponent(query.slice(3)) : profile?.project);
  const when = $derived(profile ? `${new Date(profile.start * 1000).toLocaleString()} – ${new Date(profile.end * 1000).toLocaleTimeString()} · ${d.steps.length} step results · ${Object.keys(d.phases).length} phases${d.stops.length ? ` · stopped ${d.stops.length}× for ${stopLen(d.stopped)} (not counted)` : ''}` : '');

  async function loadProjects() {
    const [list, ui] = await Promise.all([get('/api/projects'), get('/api/ui')]);
    if (list.status === 0 || list.status === 502) throw new Error('rlt serve is not reachable');
    projects = list.body;
    form = ui.body?.new_project ?? null;
  }

  /** The profile takes seconds to build: fetch it when the map changed (a step ran, repaired or failed), one fetch at a time. */
  async function loadProfile() {
    if (fetchingProfile) return;
    fetchingProfile = true;
    const p = await get(join('/api/process', 'report=profile'));
    fetchingProfile = false;
    if (!p.ok) return;
    profile = p.body;
    const first = [...d.steps].sort((a, b) => b.secs - a.secs)[0];
    if (!selected && first) selected = split(first.name)[0];
    if (whatif && chosen.size === 0) chosen = new Set(whatif.options.map((o) => o.id));
  }

  async function loadRun() {
    const [m, c, h] = await Promise.all([get(join('/api/process', 'report=map')), get(`/api/checkpoint${query}`), get(`/api/health${query}`)]);
    running = !!h.body?.running;
    if (running) {
      const [st, rv] = await Promise.all([get(`/api/state${query}`), get(`/api/reviews${query}`)]);
      live = st.ok && !st.body?.waiting ? st.body : null;
      reviews = rv.body?.reviews ?? [];
    }
    checkpoints = c.body?.checkpoints ?? [];
    if (m.status === 404) {
      error = 'This project has run no process yet.';
      return;
    }
    if (!m.ok) throw new Error(`rlt serve answered ${m.status}`);
    map = m.body;
    error = '';
    const steps = m.body.phases.flatMap((p) => p.steps);
    const now = JSON.stringify([m.body.current, m.body.ended, steps.map((s) => [s.state, s.runs, s.failures, s.repairs, s.answer])]);
    if (now !== signature || !profile) {
      signature = now;
      loadProfile();
    }
  }

  async function load() {
    if (loading) return;
    loading = true;
    try {
      if (listing) await loadProjects();
      else await loadRun();
    } catch (e) {
      error = `Can't reach rlt serve: ${e?.message ?? e}`;
    }
    loading = false;
  }

  // every 3 s while the run goes or waits for a human, every 15 s otherwise (a run started elsewhere shows up)
  function again() {
    timer = setTimeout(async () => { await load(); again(); }, running || checkpoints.length ? 3000 : 15000);
  }

  onMount(async () => {
    const p = new URL(location.href).searchParams.get('p');
    query = p ? `?p=${encodeURIComponent(p)}` : '';
    if (!p) {
      const list = await get('/api/projects');
      listing = !!list.body?.folder;
    }
    if (!listing) mapOn = !!(await get(`/api/ui${query}`)).body?.map;
    await load();
    mapReady = true;
    again();
  });
  onDestroy(() => clearTimeout(timer));

  function toggleTheme() {
    const dark = document.documentElement.dataset.theme ? document.documentElement.dataset.theme === 'dark' : matchMedia('(prefers-color-scheme: dark)').matches;
    document.documentElement.dataset.theme = dark ? 'light' : 'dark';
  }
  function openCheckpoint(s) {
    document.getElementById(`cp-${s.id}`)?.scrollIntoView({ block: 'center', behavior: 'smooth' });
  }
</script>

<div class="app">
  <header>
    <div>
      <div class="brand">{#if brand.logo}<img src={brand.logo} alt="" width="22" height="22" />{/if}<span>{brand.name}</span></div>
      <a class="back" href={query ? '/process' : '/'}>← {query ? 'projects' : 'run'}</a>
      <h1>{listing ? 'Projects' : 'Run profile'}{#if !listing && project}<span class="pill">{project}</span>{/if}</h1>
      {#if when}<div class="sub">{when}</div>{/if}
    </div>
    <div class="tools">
      {#if !listing}<RunControls {running} {query} onchange={load} />{/if}
      <button class="ghost" onclick={toggleTheme}>Switch light / dark</button>
    </div>
  </header>

  {#if error}<div class="card notice">{error}</div>{/if}

  {#if listing}
    {#if projects}<Projects projects={projects.projects} {form} />{/if}
  {:else}
    <Checkpoints {checkpoints} {query} onchange={load} />
    {#if running}<Live state={live} {reviews} waiting={checkpoints[0]?.step ?? ''} />{/if}
    {#if mapOn && mapReady}
      <section class="card mapcard">
        <div class="maphead"><h2>The code the run reads and the code it writes</h2><a href={`/map${query}${running ? '' : (query ? '&' : '?') + 'replay=1'}`}>full screen ↗</a></div>
        <MapView embedded replay={!running} />
      </section>
    {/if}
    {#if map}<PhaseMap {map} steps={d.steps} {selected} onselect={(n) => (selected = n)} waiting={checkpoints} onopen={openCheckpoint} />{/if}
    {#if profile && d.steps.length}
      <Kpis items={kpis(d, own.kpis ?? [])} />
      <Breakdown {d} notes={notes(d, own.notes ?? [])} />
      {#if whatif}<WhatIf {whatif} {d} bind:chosen bind:showSaved onselect={(n) => (selected = n)} />{/if}
      <div class="prof">
        <TimeAxis {d} {selected} onselect={(n) => (selected = n)} options={whatif?.options ?? []} {chosen} {showSaved} />
        <StepDetail {step} {mapStep} {d} folder={profile?.folder ?? ''} briefUrl={(id) => join('/api/process', `report=brief&step=${encodeURIComponent(id)}`)} options={whatif?.options ?? []} {chosen} />
      </div>
      <HotSpots {d} onselect={(n) => (selected = n)} />
      {#if Object.keys(facts).length}<section class="card"><h2>The process's own facts</h2><Facts {facts} /></section>{/if}
    {:else if map && !error}
      <div class="card notice">The run's profile is loading …</div>
    {/if}
  {/if}
</div>

<style>
  .app {
    --label: 300px;
    --cat-agent: var(--accent); --cat-repair: var(--serious); --cat-critic: #a371f7; --cat-check: var(--good);
    --cat-hooks: #58a6ff; --cat-force: var(--critical); --cat-human: var(--warning); --cat-driver: var(--muted);
    max-width: 1360px; margin: 0 auto; padding: 24px 16px 72px; display: grid; gap: 16px;
  }
  header { display: flex; align-items: flex-end; justify-content: space-between; gap: 16px; flex-wrap: wrap; }
  .brand { display: flex; align-items: center; gap: 8px; font-weight: 600; font-size: 14px; margin-bottom: 6px; }
  .brand img { height: 22px; width: auto; }
  .maphead { display: flex; justify-content: space-between; align-items: baseline; }
  .maphead a { font-size: 12.5px; color: var(--ink-3); text-decoration: none; }
  .mapcard { padding: 12px 14px; }
  .back { color: var(--ink-3); text-decoration: none; font-size: 0.85rem; }
  h1 { font-size: 24px; margin: 2px 0 0; letter-spacing: -0.015em; }
  .pill { font-size: 13px; font-weight: 500; color: var(--ink-3); background: var(--surface); border: 1px solid var(--border); border-radius: 20px; padding: 2px 10px; margin-left: 8px; vertical-align: 4px; }
  .sub { color: var(--ink-3); font-size: 13px; margin-top: 4px; }
  .tools { display: flex; gap: 12px; align-items: center; flex-wrap: wrap; }
  .ghost { font: inherit; font-size: 12.5px; color: var(--ink); background: var(--surface); border: 1px solid var(--border); border-radius: 8px; padding: 5px 11px; cursor: pointer; }
  .prof { display: grid; grid-template-columns: minmax(0, 1fr) 380px; gap: 16px; align-items: start; }
  @media (max-width: 1000px) { .prof { grid-template-columns: 1fr; } }
  .app :global(.card) { padding: 16px 18px; }
  .app :global(h2) { font-size: 14px; margin: 0 0 12px; font-weight: 600; color: var(--ink); text-transform: none; letter-spacing: 0; }
  .notice { color: var(--ink-2); }
</style>

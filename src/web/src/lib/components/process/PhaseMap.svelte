<!-- Where the run is: every step of the process in its phase with what the run did with it; a step folds open to its substeps
     (do, check, critique, round, hooks, repair). A step's `warnings` (the process's own) show as ⚠ and are listed below the map. -->
<script>
  import { STATE, KIND, ROLE_CAT, attemptsOf, dur, split } from '$lib/process/derive.js';
  let { map, steps, selected, onselect, waiting = [], onopen } = $props();

  const KEY = 'rlt-process-fold';
  let fold = $state(read());
  function read() {
    try { return JSON.parse(sessionStorage.getItem(KEY) || '{}'); } catch { return {}; }
  }
  function set(n, open) {
    fold = { ...fold, [n]: open };
    try { sessionStorage.setItem(KEY, JSON.stringify(fold)); } catch { /* storage may be off */ }
  }
  const attempts = (s) => attemptsOf(s, steps);
  const isOpen = (s) => fold[s.n] ?? s.state === 'running';
  const all = $derived(map.phases.flatMap((p) => p.steps));
  const foldable = $derived(all.filter((s) => attempts(s).length));
  const warned = $derived(all.filter((s) => s.extra?.warnings?.length));
  const present = $derived(Object.keys(STATE).filter((k) => all.some((s) => s.state === k)));

  function badge(s) {
    if (s.extra?.warnings?.length) return { t: '⚠' };
    if (s.answer) return { t: s.answer, c: s.answer };
    if (s.runs > 1) return { t: `↻${s.runs}` };
    if (s.failures) return { t: `✗${s.failures}` };
    if (s.rounds) return { t: `⟳${s.rounds}` };
    return null;
  }
  function click(s) {
    if (s.kind === 'gate' && waiting.some((w) => w.step === s.id)) onopen(s);
    else onselect(s.n);
  }
  const allOpen = () => foldable.some((s) => !isOpen(s));
</script>

<section class="card">
  <div class="head">
    <h2>Where the run is{map.current ? ` · now ${map.current}` : map.ended ? ' · ended' : ' · stopped'}</h2>
    {#if foldable.length}
      <button class="ghost" onclick={() => { const open = allOpen(); for (const s of foldable) set(s.n, open); }}>Open or close all substeps</button>
    {/if}
  </div>
  <div class="grid">
    {#each map.phases as ph (ph.id)}
      <div class="col" class:off={ph.off}>
        <h3>{ph.n} {ph.name}</h3>
        {#each ph.steps as s (s.id)}
          {@const subs = attempts(s)}
          {@const b = badge(s)}
          <div class="ms {s.state}" class:sel={selected === s.n} title="{s.n} {s.name}: {STATE[s.state] ?? s.state}{s.extra?.warnings?.length ? ': ' + s.extra.warnings.join('; ') : ''}">
            <button class="tg" class:none={!subs.length} onclick={(e) => { e.stopPropagation(); set(s.n, !isOpen(s)); }} aria-label="substeps">{isOpen(s) ? '▾' : '▸'}</button>
            <button class="line" onclick={() => click(s)}><i></i><span>{s.n} {s.name}</span>{#if b}<b class={b.c}>{b.t}</b>{/if}</button>
          </div>
          {#if subs.length && isOpen(s)}
            <div class="subs">
              {#each subs as a, ai (ai)}
                {#if subs.length > 1}<div class="sa">{ai + 1}. {KIND[a.kind] ?? a.kind}{a.met === false ? ' ✗' : ''}</div>{/if}
                {#each a.parts as p, pi (pi)}
                  <div class="sp" title={[p.label, p.why].filter(Boolean).join(' · ')}>
                    <i style="background:var(--cat-{ROLE_CAT[p.role] ?? 'driver'})"></i>
                    <span>{p.role}{p.role === 'check' ? ` ${p.label}` : ''}{p.count > 1 ? ` ×${p.count}` : ''}</span>
                    <b class:no={p.met === false}>{p.met === true ? '✓ ' : p.met === false ? '✗ ' : ''}{p.secs == null ? '' : dur(p.secs)}</b>
                  </div>
                {/each}
              {/each}
            </div>
          {/if}
        {/each}
      </div>
    {/each}
  </div>
  <div class="key">
    {#each present as k (k)}<span class="ms {k}"><i></i><span>{STATE[k]}</span></span>{/each}
  </div>
  {#if warned.length}
    <div class="warned">
      {#each warned as s (s.id)}<div><b>⚠ {s.n} {s.name}:</b> {s.extra.warnings.join(' · ')}</div>{/each}
    </div>
  {/if}
  {#if map.overlay_error}<p class="oerr">{map.overlay_error}</p>{/if}
</section>

<style>
  .head { display: flex; justify-content: space-between; align-items: baseline; gap: 12px; }
  .ghost { font: inherit; font-size: 12.5px; color: var(--ink); background: var(--surface); border: 1px solid var(--border); border-radius: 8px; padding: 4px 10px; cursor: pointer; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); gap: 14px 16px; }
  .col.off { opacity: 0.45; }
  h3 { font-size: 12px; margin: 0 0 4px; color: var(--ink-2); text-transform: uppercase; letter-spacing: 0.04em; }
  .ms { display: flex; align-items: center; font-size: 12px; border-radius: 6px; }
  .ms.sel { background: var(--surface-2); }
  .ms button { font: inherit; color: inherit; background: none; border: 0; cursor: pointer; padding: 2px 0; text-align: left; }
  .tg { width: 14px; flex: none; font-size: 11px; color: var(--ink-3); }
  .tg.none { visibility: hidden; }
  .line { display: flex; align-items: center; gap: 6px; flex: 1; min-width: 0; padding: 2px 4px !important; }
  .line span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .line b { margin-left: auto; flex: none; font-weight: 500; font-size: 10.5px; color: var(--ink-3); }
  .line b.no { color: var(--critical); }
  .ms i { flex: none; width: 9px; height: 9px; border-radius: 50%; background: var(--good); display: inline-block; }
  .ms.after_rounds i { box-shadow: 0 0 0 2px var(--surface), 0 0 0 3.5px var(--serious); }
  .ms.again i { background: var(--serious); }
  .ms.refreshed i { background: transparent; border: 2px solid var(--good); }
  .ms.failed i { background: var(--critical); }
  .ms.running { font-weight: 600; background: var(--surface-2); }
  .ms.running i { background: var(--accent); animation: pulse 1.1s ease-in-out infinite; }
  .ms.ahead i { background: transparent; border: 1.5px solid var(--muted); }
  .ms.skipped, .ms.notrun, .ms.off { color: var(--ink-3); }
  .ms.skipped i, .ms.notrun i, .ms.off i { background: var(--muted); opacity: 0.5; }
  .ms.notrun span, .ms.off span { text-decoration: line-through; }
  @keyframes pulse { 50% { opacity: 0.25; } }
  .subs { margin: 0 0 4px 14px; padding-left: 6px; border-left: 1.5px solid var(--border); }
  .sa { font-size: 10.5px; color: var(--ink-3); margin-top: 2px; }
  .sp { display: flex; align-items: center; gap: 5px; font-size: 11px; color: var(--ink-3); white-space: nowrap; overflow: hidden; }
  .sp i { width: 7px; height: 7px; border-radius: 2px; flex: none; }
  .sp span { overflow: hidden; text-overflow: ellipsis; }
  .sp b { margin-left: auto; flex: none; font-weight: 500; font-size: 10px; }
  .sp b.no { color: var(--critical); }
  .key { display: flex; flex-wrap: wrap; gap: 4px 14px; margin-top: 12px; font-size: 12px; color: var(--ink-3); }
  .key .ms { display: inline-flex; gap: 5px; }
  .warned { margin-top: 10px; padding: 8px 10px; border: 1.5px solid var(--critical); border-radius: 8px; color: var(--critical); font-size: 13px; }
  .oerr { color: var(--critical); font-size: 0.8rem; }
</style>

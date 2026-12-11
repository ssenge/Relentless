<!-- The run's steps on its time axis: each step a bar split by kind of work, tool calls under it, substeps folded under the row,
     as run or slowest first, short steps hidden; what a what-if option would save is hatched. -->
<script>
  import { CATS, LABEL, ROLE_CAT, dur, min, pct, phaseName, split, ticks, toolSecs, toolShare, typeOf, savedOf } from '$lib/process/derive.js';
  let { d, selected, onselect, options = [], chosen = new Set(), showSaved = true } = $props();

  let order = $state('run');
  let hideShort = $state(false);
  let open = $state({});
  let tip = $state(null);
  const TYPE = { ai: 'AI', script: 'script', human: 'human' };

  const shown = $derived(d.steps.filter((s) => !hideShort || s.secs >= 12));
  const ordered = $derived(order === 'slow' ? [...shown].sort((a, b) => b.secs - a.secs) : shown);
  const groups = $derived(
    order === 'slow' ? [{ head: null, list: ordered }]
      : Object.entries(d.phases).map(([p, list]) => ({ head: p, list: list.filter((s) => shown.includes(s)), secs: list.reduce((a, s) => a + s.secs, 0) })).filter((g) => g.list.length)
  );
  const grid = $derived(Array.from({ length: Math.floor(d.wall / 60 / 5) }, (_, k) => (100 * (k + 1) * 300) / d.wall).filter((x) => x < 100));
  const axis = $derived(ticks(d.wall));
  const hasSubs = (s) => (s.parts ?? []).length > 0;
  const allOpen = () => shown.filter(hasSubs).some((s) => !open[s.i]);
  const fmtStop = (s) => (s >= 172800 ? `${Math.round(s / 86400)} days` : s >= 7200 ? `${Math.round(s / 3600)} h` : `${Math.round(s / 60)} min`);
  const left = (t) => (100 * (t - d.start)) / d.wall;

  function key(e) {
    if (!['ArrowDown', 'ArrowUp'].includes(e.key)) return;
    const rows = [...e.currentTarget.querySelectorAll('.row:not(.sub)')];
    const at = rows.findIndex((r) => r === document.activeElement);
    const next = rows[Math.max(0, Math.min(rows.length - 1, at + (e.key === 'ArrowDown' ? 1 : -1)))];
    if (next) { e.preventDefault(); next.focus(); }
  }
  function move(e, s) {
    tip = { s, x: Math.min(e.clientX + 14, innerWidth - 360), y: e.clientY + 14 };
  }
</script>

<section class="card">
  <h2>Steps on the run's time axis</h2>
  <div class="controls">
    <div class="seg">
      <button aria-pressed={order === 'run'} onclick={() => (order = 'run')}>as run</button>
      <button aria-pressed={order === 'slow'} onclick={() => (order = 'slow')}>slowest first</button>
    </div>
    <label><input type="checkbox" bind:checked={hideShort} /> hide steps under 0.2 min</label>
    <button class="ghost" onclick={() => { const on = allOpen(); open = Object.fromEntries(shown.filter(hasSubs).map((s) => [s.i, on])); }}>Open or close all substeps</button>
    <span class="hint">The faint % after an agent step: how much of its session time it waited on tools. Click a step for its details; ↑ ↓ to move.</span>
  </div>
  <div class="axis">{#each axis as t (t.at)}<span style="left:{t.at}%">{t.label}</span>{/each}</div>
  <div role="listbox" tabindex="-1" onkeydown={key}>
    {#each groups as g (g.head ?? 'all')}
      {#if g.head !== null}
        <div class="phase"><div>Phase {phaseName(d, g.head)}</div><div></div><div class="dur">{min(g.secs)}</div></div>
      {/if}
      {#each g.list as s (s.i)}
        {@const kind = typeOf(s)}
        {@const share = toolShare(s)}
        {@const cut = savedOf(s, options, chosen)}
        {@const [num, title] = split(s.name)}
        <div class="row" class:sel={selected === num} class:bad={!s.met} class:off={s.inactive} role="option" aria-selected={selected === num} tabindex="0"
          onclick={() => onselect(num)} onkeydown={(e) => e.key === 'Enter' && onselect(num)} onfocus={() => onselect(num)} onmousemove={(e) => move(e, s)} onmouseleave={() => (tip = null)}>
          <div class="name" title={s.inactive ? `${s.name}: ${s.rationale}` : s.name}>
            <button class="tg" class:none={!hasSubs(s)} onclick={(e) => { e.stopPropagation(); open = { ...open, [s.i]: !open[s.i] }; }} aria-label="substeps">{open[s.i] ? '▾' : '▸'}</button>
            <span class="type {kind}">{TYPE[kind]}</span><span class="t"><span class="n">{num}</span>{title}</span>
            {#if s.repairs}<span class="badge">{s.repairs}×</span>{/if}
            {#if ['task-force', 'triage'].includes(s.kind)}<span class="badge t">task force</span>{/if}
            {#if share !== null}<span class="tw" title="share of its agent sessions' time spent waiting on tools">{pct(share)}</span>{/if}
            {#if cut > 0 && showSaved}<span class="save">−{min(cut)}</span>{/if}
          </div>
          <div class="track">
            {#each grid as x (x)}<div class="grid" style="left:{x}%"></div>{/each}
            {#each d.stops as x (x.at)}<div class="stop" style="left:{left(x.at)}%" title="the run was stopped here for {fmtStop(x.len)}, not counted"></div>{/each}
            <div class="bar" style="left:{left(s.start)}%;width:{(100 * s.secs) / d.wall}%">
              {#each [...(s.segments ?? [])].sort((a, b) => a.start - b.start) as g, gi (gi)}
                <div style="width:{(100 * (g.end - g.start)) / Math.max(s.secs, 1)}%;background:var(--cat-{g.cat})"></div>
              {/each}
              {#if cut > 0 && showSaved}<div class="saved" style="width:{(100 * cut) / Math.max(s.secs, 1)}%" title="would save {min(cut)} min"></div>{/if}
            </div>
            {#each s.tools as x, xi (xi)}<div class="tl" style="left:{left(x.start)}%;width:{(100 * (x.end - x.start)) / d.wall}%"></div>{/each}
          </div>
          <div class="dur">{min(s.secs)}</div>
        </div>
        {#if open[s.i]}
          {#each s.parts ?? [] as p, pi (pi)}
            {@const c = `var(--cat-${ROLE_CAT[p.role] ?? 'driver'})`}
            <div class="row sub" title={[p.label, p.why, p.cost ? `$${p.cost.toFixed(2)}` : ''].filter(Boolean).join(' · ')}>
              <div class="name"><i style="background:{c}"></i>{#if p.met === true}✓ {:else if p.met === false}<b class="no">✗</b> {/if}{p.role}{p.count > 1 ? ` ×${p.count}` : ''}{p.label ? ` ${p.label}` : ''}</div>
              <div class="track">{#if p.start != null}<div class="bar" style="left:{left(p.start)}%;width:{(100 * (p.end - p.start)) / d.wall}%;background:{c}"></div>{/if}</div>
              <div class="dur">{p.secs == null ? '' : min(p.secs)}</div>
            </div>
          {/each}
        {/if}
      {/each}
    {/each}
  </div>
</section>

{#if tip}
  <div class="tip" style="left:{tip.x}px;top:{tip.y}px">
    <b>{tip.s.name}</b> · {min(tip.s.secs)} min{tip.s.repairs ? ` · ${tip.s.repairs} repairs` : ''}
    <div class="tipparts">
      {#each CATS.filter(([c]) => tip.s.cats[c] > 0) as [c, label] (c)}
        <div><i style="background:var(--cat-{c})"></i> {label}: <b>{min(tip.s.cats[c])}</b> min</div>
      {/each}
    </div>
    {#if tip.s.tools.length}<div>tools: {tip.s.tools.length} calls, <b>{toolSecs(tip.s).toFixed(0)}</b> s{toolShare(tip.s) !== null ? `, ${pct(toolShare(tip.s))} of its agent sessions` : ''}</div>{/if}
  </div>
{/if}

<style>
  .controls { display: flex; flex-wrap: wrap; gap: 8px 12px; align-items: center; margin-bottom: 10px; font-size: 12.5px; color: var(--ink-3); }
  label { display: inline-flex; align-items: center; gap: 5px; }
  label input { width: auto; margin: 0; }
  .seg { display: inline-flex; border: 1px solid var(--border); border-radius: 8px; overflow: hidden; }
  .seg button, .ghost { font: inherit; font-size: 12.5px; background: var(--surface); color: var(--ink); border: 0; padding: 4px 10px; cursor: pointer; }
  .seg button[aria-pressed='true'] { background: var(--ink); color: var(--bg); }
  .ghost { border: 1px solid var(--border); border-radius: 8px; }
  .axis { position: relative; height: 18px; margin-left: var(--label, 300px); margin-right: 48px; color: var(--ink-3); font-size: 11px; }
  .axis span { position: absolute; transform: translateX(-50%); }
  .row { display: grid; grid-template-columns: var(--label, 300px) 1fr 48px; align-items: center; min-height: 24px; cursor: pointer; border-radius: 6px; padding: 0 2px; outline: none; }
  .row:hover, .row:focus-visible { background: var(--surface-2); }
  .row.sel { background: var(--surface-2); }
  .row.sub { min-height: 18px; cursor: default; }
  .row.sub .name { padding-left: 52px; font-size: 11.5px; color: var(--ink-3); }
  .row.sub .name i { display: inline-block; width: 7px; height: 7px; border-radius: 2px; margin-right: 5px; }
  .row.sub .bar { height: 8px; top: 3px; }
  .no { color: var(--critical); font-weight: 500; }
  .name { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; padding-right: 10px; font-size: 12.5px; display: flex; align-items: center; gap: 4px; }
  .name .n { color: var(--ink-3); margin-right: 4px; font-variant-numeric: tabular-nums; }
  .row.bad .name { color: var(--critical); }
  .row.off .t { text-decoration: line-through; color: var(--ink-3); }
  .tg { font: inherit; font-size: 11px; width: 14px; flex: none; background: none; border: 0; color: var(--ink-3); cursor: pointer; padding: 0; }
  .tg.none { visibility: hidden; }
  .type { display: inline-block; width: 44px; flex: none; text-align: center; font-size: 10px; font-weight: 600; letter-spacing: 0.03em; border-radius: 4px; padding: 0 3px; }
  .type.ai { background: var(--accent); color: #0d1117; }
  .type.script { background: var(--surface-2); color: var(--ink-3); border: 1px solid var(--border); }
  .type.human { background: var(--warning); color: #0d1117; }
  .badge { font-size: 10.5px; font-weight: 600; padding: 0 6px; border-radius: 9px; background: var(--serious); color: #0d1117; }
  .badge.t { background: var(--critical); }
  .tw { color: var(--ink-3); font-size: 11px; opacity: 0.8; }
  .save { color: var(--good); font-size: 11px; }
  .track { position: relative; height: 14px; }
  .stop { position: absolute; top: -5px; bottom: -5px; width: 0; border-left: 2px dashed var(--warning); }
  .grid { position: absolute; top: -5px; bottom: -5px; width: 1px; background: var(--border); }
  .bar { position: absolute; top: 0; height: 14px; display: flex; border-radius: 3px; overflow: hidden; min-width: 2px; }
  .bar > div { height: 100%; }
  .saved { position: absolute; top: 0; bottom: 0; right: 0; background: repeating-linear-gradient(135deg, var(--good) 0 4px, transparent 4px 8px); border-left: 1px solid var(--good); }
  .tl { position: absolute; bottom: -5px; height: 3px; min-width: 2px; background: var(--ink); opacity: 0.55; border-radius: 1px; }
  .dur { text-align: right; font-size: 12px; color: var(--ink-3); font-variant-numeric: tabular-nums; }
  .phase { display: grid; grid-template-columns: var(--label, 300px) 1fr 48px; margin-top: 12px; padding: 6px 2px 4px; border-top: 1px solid var(--border); font-weight: 600; font-size: 12.5px; }
  .tip { position: fixed; pointer-events: none; background: var(--surface); border: 1px solid var(--border); border-radius: 10px; padding: 9px 11px; font-size: 12px; max-width: 340px; box-shadow: var(--shadow); z-index: 10; }
  .tipparts { margin: 6px 0; }
  .tipparts i { display: inline-block; width: 10px; height: 10px; border-radius: 3px; }
  @media (max-width: 760px) { .row, .phase { grid-template-columns: 128px 1fr 40px; } .axis { margin-left: 128px; margin-right: 40px; } .hint { display: none; } }
</style>

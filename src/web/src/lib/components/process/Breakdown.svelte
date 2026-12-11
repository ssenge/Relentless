<!-- Where the time goes: the run split by kind of work, notes on it, and the phases as bars. -->
<script>
  import Stack from './Stack.svelte';
  import { CATS, min, phaseTotals } from '$lib/process/derive.js';
  let { d, notes } = $props();
  const phases = $derived(phaseTotals(d));
  const longest = $derived(Math.max(1, ...phases.map((p) => p.secs)));
</script>

<div class="two">
  <section class="card">
    <h2>Where the time goes</h2>
    <Stack totals={d.all} whole={d.wall} />
    <div class="legend">
      {#each CATS.filter(([c]) => d.all[c] > 0) as [c, label] (c)}
        <div><i style="background:var(--cat-{c})"></i>{label}<b>{min(d.all[c])}</b><em>{((100 * d.all[c]) / d.wall).toFixed(0)}%</em></div>
      {/each}
    </div>
    {#if notes.length}<ul class="notes">{#each notes as n (n)}<li>{n}</li>{/each}</ul>{/if}
  </section>
  <section class="card">
    <h2>Phases <span>minutes, by kind of work</span></h2>
    {#each phases as p (p.phase)}
      <div class="pbar">
        <div class="n">{p.name}{#if p.repairs}<span class="badge">{p.repairs}×</span>{/if}</div>
        <div class="t">
          {#each CATS as [c] (c)}{#if p.cats[c] > 0}<div style="width:{(100 * p.cats[c]) / longest}%;background:var(--cat-{c})"></div>{/if}{/each}
        </div>
        <div class="m">{min(p.secs)}</div>
      </div>
    {/each}
  </section>
</div>

<style>
  .two { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 16px; }
  @media (max-width: 760px) { .two { grid-template-columns: 1fr; } }
  h2 span { color: var(--ink-3); font-weight: 400; margin-left: 6px; }
  .legend { display: grid; grid-template-columns: repeat(auto-fill, minmax(170px, 1fr)); gap: 6px 14px; margin-top: 12px; font-size: 12.5px; }
  .legend div { display: flex; align-items: center; gap: 7px; }
  .legend i { width: 10px; height: 10px; border-radius: 3px; flex: none; }
  .legend b { margin-left: auto; font-weight: 600; font-variant-numeric: tabular-nums; }
  .legend em { color: var(--ink-3); font-style: normal; width: 32px; text-align: right; }
  .notes { margin: 16px 0 0; padding: 14px 0 0 18px; border-top: 1px solid var(--border); font-size: 13px; }
  .notes li { margin-bottom: 6px; }
  .pbar { display: grid; grid-template-columns: 116px 1fr 44px; align-items: center; gap: 10px; padding: 4px 0; font-size: 12.5px; }
  .pbar .t { height: 14px; background: var(--progress-track); border-radius: 4px; overflow: hidden; display: flex; }
  .pbar .t > div { height: 100%; }
  .pbar .m { text-align: right; color: var(--ink-3); font-variant-numeric: tabular-nums; }
  .pbar .n { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .badge { font-size: 10.5px; font-weight: 600; padding: 0 6px; border-radius: 9px; margin-left: 6px; background: var(--serious); color: #0d1117; }
</style>

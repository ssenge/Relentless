<!-- The ten slowest steps, with where their time goes; a click opens the step. -->
<script>
  import Stack from './Stack.svelte';
  import { hotSpots, min, pct, short, split, toolShare } from '$lib/process/derive.js';
  let { d, onselect } = $props();
  const rows = $derived(hotSpots(d.steps, 10));
</script>

<section class="card">
  <h2>Hot spots <span>the ten slowest steps</span></h2>
  <table>
    <thead><tr><th>Step</th><th>worker model</th><th class="r">min</th><th class="r">share</th><th>where it goes</th><th class="r" title="share of its agent sessions' time spent waiting on tools">tool wait</th><th class="r">repairs</th></tr></thead>
    <tbody>
      {#each rows as s (s.i)}
        {@const worker = (s.used ?? []).find((u) => u.role === 'worker')}
        {@const share = toolShare(s)}
        <tr onclick={() => onselect(split(s.name)[0])}>
          <td>{s.name}</td>
          <td>{worker ? short(worker.model) : '—'}</td>
          <td class="r">{min(s.secs)}</td>
          <td class="r">{pct(s.secs / d.wall)}</td>
          <td class="bars"><Stack totals={s.cats} whole={Math.max(s.secs, 1)} mini /></td>
          <td class="r">{share === null ? '—' : pct(share)}</td>
          <td class="r">{s.repairs || ''}</td>
        </tr>
      {/each}
    </tbody>
  </table>
</section>

<style>
  h2 span { color: var(--ink-3); font-weight: 400; margin-left: 6px; }
  table { width: 100%; border-collapse: collapse; font-size: 13px; }
  th { text-align: left; font-weight: 500; color: var(--ink-3); font-size: 12px; padding: 6px 8px; border-bottom: 1px solid var(--border); }
  td { padding: 7px 8px; border-bottom: 1px solid var(--border); font-variant-numeric: tabular-nums; }
  .r { text-align: right; }
  .bars { width: 22%; }
  tbody tr { cursor: pointer; }
  tbody tr:hover td { background: var(--surface-2); }
</style>

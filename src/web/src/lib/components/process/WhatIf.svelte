<!-- What-if options a process offers (`run.extra.whatif`): each with the seconds it would save in this run, per step. The reader
     picks which count; the projection and the time axis follow. rlt knows nothing of what an option is. -->
<script>
  import { min, split, savedOf } from '$lib/process/derive.js';
  let { whatif, d, chosen = $bindable(), showSaved = $bindable(), onselect } = $props();
  const options = $derived(whatif.options ?? []);
  const saved = $derived(d.steps.reduce((a, s) => a + savedOf(s, options, chosen), 0));
  const then = $derived(d.wall - saved);
  const goal = $derived(whatif.goal_s ?? 0);

  function toggle(id, on) {
    const next = new Set(chosen);
    if (on) next.add(id); else next.delete(id);
    chosen = next;
  }
  const total = (o) => Object.values(o.saves ?? {}).reduce((a, b) => a + b, 0);
</script>

<section class="card">
  <h2>{whatif.title ?? 'What if'} <span>{whatif.sub ?? "estimated from this run's own timings"}</span></h2>
  <div class="proj">
    <div>
      <div class="big">{min(then)}<small> min</small></div>
      <div class="l">projected, from {min(d.wall)} min: {min(saved)} min saved by {chosen.size} of {options.length}</div>
    </div>
    <div class="projbar">
      <div class="now"></div>
      <div class="then" style="width:{(100 * then) / d.wall}%"></div>
      {#if goal}<div class="goal" class:end={goal >= 0.8 * d.wall} style="left:{Math.min(100, (100 * goal) / d.wall)}%" data-l="{goal / 60} min goal"></div>{/if}
    </div>
  </div>
  <table>
    <thead><tr><th></th><th>Option</th><th>Steps it affects</th><th class="r">saves</th></tr></thead>
    <tbody>
      {#each options as o (o.id)}
        <tr>
          <td><input type="checkbox" checked={chosen.has(o.id)} onchange={(e) => toggle(o.id, e.currentTarget.checked)} /></td>
          <td><b>{o.id}</b> {o.title}<div class="why">{o.why ?? ''}</div></td>
          <td>
            {#each Object.entries(o.saves ?? {}) as [name, secs] (name)}
              <button class="pill" title="{min(secs)} min" onclick={() => onselect(split(name)[0])}>{split(name)[0]}</button>
            {:else}—{/each}
          </td>
          <td class="r">{total(o) ? `${min(total(o))} min` : 'not in this run'}</td>
        </tr>
      {/each}
    </tbody>
  </table>
  <label class="toggle"><input type="checkbox" bind:checked={showSaved} /> show the saved time on the time axis</label>
</section>

<style>
  h2 span { color: var(--ink-3); font-weight: 400; margin-left: 6px; }
  .proj { display: grid; grid-template-columns: 240px 1fr; gap: 18px; align-items: center; margin-bottom: 12px; }
  .big { font-size: 30px; font-weight: 650; letter-spacing: -0.02em; }
  small { font-size: 15px; color: var(--ink-3); font-weight: 400; }
  .l { color: var(--ink-3); font-size: 12.5px; }
  .projbar { position: relative; height: 18px; background: var(--progress-track); border-radius: 6px; }
  .now { position: absolute; inset: 0; border-radius: 6px; background: repeating-linear-gradient(135deg, var(--good) 0 5px, transparent 5px 10px); opacity: 0.5; }
  .then { position: absolute; left: 0; top: 0; bottom: 0; border-radius: 6px; background: var(--accent); }
  .goal { position: absolute; top: -5px; bottom: -5px; width: 2px; background: var(--ink); }
  .goal.end::after { left: auto; right: 4px; }
  .goal::after { content: attr(data-l); position: absolute; top: -16px; left: 4px; font-size: 11px; color: var(--ink-3); white-space: nowrap; }
  table { width: 100%; border-collapse: collapse; font-size: 13px; }
  th { text-align: left; font-weight: 500; color: var(--ink-3); font-size: 12px; padding: 6px 8px; border-bottom: 1px solid var(--border); }
  td { padding: 7px 8px; border-bottom: 1px solid var(--border); vertical-align: middle; }
  td:first-child { width: 28px; }
  .r { text-align: right; white-space: nowrap; }
  .toggle input { width: auto; margin: 0; }
  .why { color: var(--ink-3); font-size: 12px; }
  .pill { font: inherit; font-size: 11.5px; border: 1px solid var(--border); background: var(--surface); color: var(--ink); border-radius: 10px; padding: 0 7px; margin: 1px 3px 1px 0; cursor: pointer; }
  .toggle { display: inline-flex; align-items: center; gap: 6px; width: auto; margin-top: 10px; font-size: 12.5px; color: var(--ink-3); }
  @media (max-width: 760px) { .proj { grid-template-columns: 1fr; } }
</style>

<script>
  // The steps in the order the run reached them; the one working now pulses.
  let { steps = [], current = '' } = $props();
  let rail;
  // the newest steps stay in view: a long run's rail is wider than the page
  $effect(() => { steps.length; if (rail) rail.scrollLeft = rail.scrollWidth; });
</script>

<div class="rail" bind:this={rail}>
  {#each steps as s, i (s + i)}
    <span class="chip" class:now={s === current}>{s}</span>
  {/each}
</div>

<style>
  .rail { display: flex; gap: 6px; padding: 8px 18px; overflow: hidden; flex-wrap: nowrap; border-bottom: 1px solid var(--border); background: #070a10; min-height: 22px; }
  .chip { font-size: 12px; letter-spacing: 0.08em; padding: 3px 9px; border-radius: 999px; background: #121823; color: var(--ink-3); white-space: nowrap; flex: none; }
  .now { background: color-mix(in srgb, var(--accent) 16%, #0d131c); color: var(--accent); animation: pulse 1.6s ease-in-out infinite; }
  @keyframes pulse { 50% { box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 25%, transparent); } }
</style>

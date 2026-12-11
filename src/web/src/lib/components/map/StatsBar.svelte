<script>
  // The numbers, as they tick.
  let { items = [] } = $props();
</script>

<div class="bar">
  {#each items as s (s.label)}
    <div class="s"><b>{s.value}</b><span>{s.label}</span></div>
  {/each}
</div>

<style>
  .bar { display: flex; gap: 34px; padding: 10px 24px; border-top: 1px solid var(--border); background: #070a10; overflow: hidden; }
  .s { display: flex; flex-direction: column; min-width: 0; }
  b { font: 600 30px/1.1 var(--font-mono); color: var(--ink); font-variant-numeric: tabular-nums; }
  span { font-size: 12px; letter-spacing: 0.16em; text-transform: uppercase; color: var(--ink-3); }
</style>

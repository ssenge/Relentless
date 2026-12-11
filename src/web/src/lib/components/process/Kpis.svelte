<!-- The run's figures: the generic ones and the process's own (`run.extra.kpis`). -->
<script>
  let { items } = $props();
</script>

<div class="kpis">
  {#each items as k (k.label)}
    <div class="kpi"><div class="v">{k.value}{#if k.unit}<small>{k.unit}</small>{/if}</div><div class="l">{k.label}</div></div>
  {/each}
</div>

<style>
  .kpis { display: grid; grid-template-columns: repeat(auto-fit, minmax(128px, 1fr)); gap: 10px; }
  .kpi { background: var(--surface); border: 1px solid var(--border); border-radius: var(--radius); padding: 12px 14px; }
  .v { font-size: 24px; font-weight: 650; letter-spacing: -0.02em; font-variant-numeric: tabular-nums; }
  small { font-size: 13px; font-weight: 500; color: var(--ink-3); margin-left: 2px; }
  .l { color: var(--ink-3); font-size: 12px; }
</style>

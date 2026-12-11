<!-- A bar split by kind of work: seconds per kind against a whole. -->
<script>
  import { CATS, LABEL, min } from '$lib/process/derive.js';
  let { totals, whole, mini = false } = $props();
</script>

<div class="stack" class:mini>
  {#each CATS as [c] (c)}
    {#if totals[c] > 0}<div style="width:{(100 * totals[c]) / whole}%;background:var(--cat-{c})" title="{LABEL[c]}: {min(totals[c])} min"></div>{/if}
  {/each}
</div>

<style>
  .stack { display: flex; height: 26px; border-radius: 6px; overflow: hidden; background: var(--progress-track); }
  .stack.mini { height: 8px; border-radius: 4px; }
  .stack > div { height: 100%; }
</style>

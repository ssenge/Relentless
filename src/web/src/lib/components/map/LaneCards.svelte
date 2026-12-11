<script>
  // One card per agent session that is working now: its step, what it does, how long it has been at it.
  import { duration } from '$lib/map/stats.js';
  let { lanes = [], now = 0 } = $props();
</script>

<div class="lanes">
  {#each lanes as l (l.session)}
    <div class="card" style="--c: {l.color}">
      <div class="top"><b>{l.agent}</b><span>{l.step || '—'}</span></div>
      <div class="act">{l.label}</div>
      <div class="foot">{duration(now - l.since)} · {l.tokens.toLocaleString()} tokens</div>
    </div>
  {:else}
    <div class="none">no agent is working</div>
  {/each}
</div>

<style>
  .lanes { display: flex; gap: 10px; overflow: hidden; }
  .card { border: 1px solid var(--border-strong); border-left: 4px solid var(--c); border-radius: 6px; padding: 8px 12px; min-width: 210px; max-width: 280px; background: #0b1018; }
  .top { display: flex; justify-content: space-between; gap: 8px; font-size: 13px; letter-spacing: 0.1em; text-transform: uppercase; color: var(--ink-2); }
  .top b { color: var(--c); }
  .act { margin: 4px 0; font: 16px/1.25 var(--font-mono); color: var(--ink); height: 2.5em; overflow: hidden; }
  .foot { font-size: 13px; color: var(--ink-3); }
  .none { color: var(--ink-3); font-size: 16px; align-self: center; }
</style>

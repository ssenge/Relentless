<script>
  // What the run is after and how its checks stand now (a live run; a replay carries no check history).
  let { live = null } = $props();
</script>

<div class="goal">
  {#if live && live.goals_total > 0}
    <div class="h">{live.step || 'between atoms'}</div>
    <div class="m"><b>{live.goals_met}</b> / {live.goals_total} goals met</div>
    <ul>
      {#each (live.evaluators ?? []).slice(0, 8) as v (v.name)}
        <li class={v.met ? 'met' : v.verified ? 'miss' : 'wait'}>{v.met ? '✓' : v.verified ? '✗' : '·'} {v.name}</li>
      {/each}
    </ul>
  {:else}
    <div class="m dim">the run has no goals to check: the recorded activity plays back</div>
  {/if}
</div>

<style>
  .goal { min-width: 0; overflow: hidden; }
  .h { font-size: 13px; letter-spacing: 0.14em; text-transform: uppercase; color: var(--accent); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .m { font-size: 18px; color: var(--ink); margin: 4px 0; } .m b { font-size: 26px; }
  .dim { color: var(--ink-3); font-size: 15px; }
  ul { list-style: none; margin: 0; padding: 0; font: 14px/1.5 var(--font-mono); }
  li { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .met { color: var(--good); } .miss { color: var(--critical); } .wait { color: var(--ink-3); }
</style>

<script>
  // What the agents did last, one line each: the newest at the top.
  let { items = [] } = $props();
  const ICON = { read: '◉', edit: '✎', write: '✚', run: '▶', search: '⌕', tool: '◆', think: '“', result: '■' };
</script>

<ol class="ticker">
  {#each items as e (e.ts_ms + e.label + e.session)}
    <li class={e.kind}><span class="i">{ICON[e.kind] ?? '·'}</span><span class="t">{e.label}</span></li>
  {/each}
</ol>

<style>
  .ticker { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 3px; font: 18px/1.25 var(--font-mono); overflow: hidden; }
  li { display: flex; gap: 10px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; color: var(--ink-3); }
  li:first-child { color: var(--ink); }
  li:nth-child(2) { color: var(--ink-2); }
  .i { width: 1.2em; text-align: center; flex: none; }
  .read .i { color: #ffe8a0; } .edit .i, .write .i { color: #ff7828; } .run .i { color: #7aa2ff; } .result .i { color: #3fb950; }
  .t { overflow: hidden; text-overflow: ellipsis; }
</style>

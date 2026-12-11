<script>
  // The code an agent is reading (the lines it asked for, highlighted) or writing (the new text, typed in line by line).
  let { event = null, query = '' } = $props();
  let lines = $state([]);
  let from = $state(1);
  let shown = $state(0);
  let marked = $state([0, 0]);
  let typing;

  $effect(() => {
    const e = event;
    clearInterval(typing);
    if (!e) return void (lines = []);
    if (e.kind === 'read') {
      const [a, b] = e.lines ?? [1, 40];
      const q = `${query ? query + '&' : '?'}path=${encodeURIComponent(e.paths[0])}&from=${Math.max(1, a - 3)}&to=${b + 3}`;
      fetch('/api/file' + q).then((r) => (r.ok ? r.json() : null)).then((j) => {
        if (event !== e || !j) return;
        lines = j.lines; from = j.from; shown = j.lines.length; marked = [a, b];
      });
    } else if (e.snippet) {
      lines = e.snippet.split('\n').slice(0, 40); from = 1; shown = 0; marked = [0, 0];
      typing = setInterval(() => { shown = Math.min(lines.length, shown + 1); if (shown >= lines.length) clearInterval(typing); }, 60);
    }
  });
</script>

<div class="peek">
  {#if event && lines.length}
    <div class="file"><span class={event.kind}>{event.kind === 'read' ? 'reads' : 'writes'}</span> {event.paths[0]}</div>
    <pre>{#each lines.slice(0, shown) as l, i}<span class="ln" class:hot={from + i >= marked[0] && from + i <= marked[1]}><i>{from + i}</i>{l}
</span>{/each}</pre>
  {:else}
    <div class="empty">the code the agents work on appears here</div>
  {/if}
</div>

<style>
  .peek { min-width: 0; overflow: hidden; display: flex; flex-direction: column; gap: 4px; }
  .file { font: 14px var(--font-mono); color: var(--ink-2); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .read { color: #ffe8a0; } .edit, .write { color: #ff7828; }
  pre { margin: 0; font: 15px/1.35 var(--font-mono); color: var(--ink-2); overflow: hidden; flex: 1; }
  .ln { display: block; white-space: pre; overflow: hidden; }
  .ln i { display: inline-block; width: 3.5em; color: var(--ink-3); font-style: normal; text-align: right; margin-right: 1em; }
  .hot { background: rgba(255, 232, 160, 0.12); color: var(--ink); }
  .empty { color: var(--ink-3); font-size: 16px; }
</style>

<script>
  // Replay controls: play, pause, speed, a bar to move in time, and the steps as marks on it.
  let { t = $bindable(0), total = 0, playing = $bindable(true), speed = $bindable(1), marks = [] } = $props();
</script>

<div class="scrub">
  <button onclick={() => (playing = !playing)} aria-label={playing ? 'pause' : 'play'}>{playing ? '❚❚' : '▶'}</button>
  <div class="bar">
    <input type="range" min="0" max={Math.max(1, total)} step="10" bind:value={t} />
    {#each marks as m (m.at + m.step)}<i style="left: {(100 * m.at) / Math.max(1, total)}%" title={m.step}></i>{/each}
  </div>
  {#each [1, 2, 4] as s (s)}<button class:on={speed === s} onclick={() => (speed = s)}>{s}×</button>{/each}
</div>

<style>
  .scrub { display: flex; align-items: center; gap: 12px; padding: 6px 18px; background: #070a10; border-top: 1px solid var(--border); }
  button { background: #121823; border: 1px solid var(--border); color: var(--ink-2); border-radius: 6px; padding: 4px 12px; font-size: 15px; cursor: pointer; }
  button.on { color: var(--accent); border-color: var(--accent-dim); }
  .bar { position: relative; flex: 1; height: 22px; }
  input { width: 100%; margin: 0; position: absolute; inset: 0; accent-color: var(--accent); }
  i { position: absolute; top: 0; width: 1px; height: 6px; background: var(--ink-3); pointer-events: none; }
</style>

<script>
  // What the two graphs are made of and when they light up: the legend of shapes and colours, always on, and a key that opens over the map.
  import { CLASSES, EDGES } from '$lib/map/kinds.js';
  let open = $state(false);
  const PATH = { circle: 'M6 1.5a4.5 4.5 0 1 0 0 9a4.5 4.5 0 0 0 0-9Z', square: 'M2 2h8v8H2Z', triangle: 'M6 1.5l5 9H1Z', diamond: 'M6 .8l5.2 5.2L6 11.2.8 6Z', rectangle: 'M.8 3.2h10.4v5.6H.8Z' };
</script>

<div class="legend">
  {#each CLASSES as c (c.id)}
    <span title={c.hint}><svg viewBox="0 0 12 12" width="12" height="12"><path d={PATH[c.shape]} fill="#aab6c6" /></svg>{c.label}</span>
  {/each}
  <i></i>
  {#each EDGES as e (e.id)}
    <span title={e.relations.join(', ')}><b style="background:{e.color}"></b>{e.label}</span>
  {/each}
  <button class="key" onclick={() => (open = !open)} aria-expanded={open}>{open ? 'close' : 'how to read this'}</button>
</div>
{#if open}
  <div class="sheet">
    <section>
      <h4>Nodes</h4>
      <p>A <b>symbol of the code</b>, drawn in a shape by what it is: a square for a class or type, a circle for a method or function, a triangle for a field or property, a bar for a file,
        a diamond for something outside the code (a package, a library type, an event).
        Left, the legacy code; right, the new code. Graphify reads the code's syntax tree offline (nothing is sent to a model), so every node exists in a real file (without Graphify, folders and files stand in).
        Files and classes are drawn larger than their members. A node's colour is its <b>cluster</b>: symbols that are closely linked, found by Graphify. Click a node for its details.</p>
      <h4>Edges</h4>
      <p>A <b>relation</b> between two symbols, taken from the code: calls, contains, imports, inherits, implements, handles an event, references.
        Its colour says which: pink inherits or implements, blue calls, teal references or handles, violet imports, grey contains. Two symbols with several relations share one line, in the colour of the strongest. Nodes that are linked sit close together, so a cluster is a part of the program that belongs together.</p>
    </section>
    <section>
      <h4>When they light up</h4>
      <p>Every light is a recorded move of an agent, never a guess. A file an agent <b class="r">reads</b> lights its symbols white-gold (only those in the lines it read, when it named lines);
        a file it <b class="w">writes or edits</b> lights its symbols orange. The light cools with a half-life of three minutes of the run's own time, and the line between two hot nodes glows.</p>
      <p>The right graph starts empty: a symbol <b>appears when its file is written</b>. The cursor, the ticker and the code below follow the agents.</p>
      <p>A legacy file that has a counterpart in the new code is tinted in the accent colour once the counterpart exists, and a curve joins the pair (when the process names the pairs).
        In a live run an evaluator's evaluation flashes the files of its atom: green met, amber not met.</p>
    </section>
  </div>
{/if}

<style>
  .legend { position: absolute; z-index: 6; left: 50%; bottom: 8px; transform: translateX(-50%); max-width: 98%; display: flex; flex-wrap: wrap; align-items: center; justify-content: center;
            gap: 4px 14px; padding: 3px 12px; background: rgba(8, 12, 18, 0.88); border: 1px solid var(--border); border-radius: 14px; font: 12px var(--font-sans); color: var(--ink-2); }
  .legend span { display: inline-flex; align-items: center; gap: 5px; white-space: nowrap; }
  .legend b { display: inline-block; width: 18px; height: 3px; border-radius: 2px; }
  .legend i { width: 1px; height: 14px; background: var(--border-strong); }
  .key { font: inherit; color: var(--ink-2); background: #0d141c; border: 1px solid var(--border-strong); border-radius: 12px; padding: 0 10px; cursor: pointer; }
  .key:hover { color: var(--ink); }
  .sheet { position: absolute; z-index: 5; left: 50%; bottom: 44px; transform: translateX(-50%); width: min(920px, 92%); max-height: 85%; overflow: auto; display: grid;
           grid-template-columns: 1fr 1fr; gap: 6px 28px; padding: 14px 20px; background: rgba(8, 12, 18, 0.97); border: 1px solid var(--border-strong); border-radius: 10px;
           font: 14px/1.5 var(--font-sans); color: var(--ink-2); box-shadow: var(--shadow); }
  h4 { margin: 8px 0 3px; font-size: 12px; letter-spacing: 0.1em; text-transform: uppercase; color: var(--ink-3); }
  p { margin: 0 0 6px; } b { color: var(--ink); } b.r { color: #ffe8a0; } b.w { color: #ff7828; }
  @media (max-width: 900px) { .sheet { grid-template-columns: 1fr; } }
</style>

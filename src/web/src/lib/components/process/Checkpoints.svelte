<!-- The checkpoints waiting for a human: the document to read, the reviewers' open points, the decisions so far, and the
     answer — the humans' decisions are written into the decisions file before the yes or no. -->
<script>
  import { mdHtml } from '$lib/process/md.js';
  let { checkpoints, query, onchange } = $props();

  let decisions = $state({});   // per ask
  let error = $state({});
  let busy = $state({});

  async function answer(c, value) {
    if (value === 'no' && !confirm('Answer no? The run halts at this checkpoint.')) return;
    busy = { ...busy, [c.ask]: true };
    const r = await fetch(`/api/answer${query}`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ id: c.ask, value, decisions: decisions[c.ask] ?? '', by: 'web' })
    });
    const body = await r.json().catch(() => ({}));
    error = { ...error, [c.ask]: r.ok ? '' : body.error || `failed (HTTP ${r.status})` };
    busy = { ...busy, [c.ask]: false };
    if (r.ok) decisions = { ...decisions, [c.ask]: '' };
    onchange?.();
  }
</script>

{#each checkpoints as c (c.ask)}
  <section class="card checkpoint" id="cp-{c.step}">
    <h2>Waiting for you · {c.step}</h2>
    <p class="question">{c.question}</p>
    <details open>
      <summary>{c.doc}</summary>
      <div class="doc">{@html mdHtml(c.document) || '<p>(the document is empty)</p>'}</div>
    </details>
    {#if c.open_points?.trim()}
      <details open>
        <summary>Open points · {c.open_points_file}</summary>
        <div class="doc">{@html mdHtml(c.open_points)}</div>
      </details>
    {/if}
    {#if c.decisions?.trim()}
      <details>
        <summary>Decisions so far · {c.decisions_file}</summary>
        <div class="doc">{@html mdHtml(c.decisions)}</div>
      </details>
    {/if}
    <label for="d-{c.ask}">Your decisions <span>one per line; added to {c.decisions_file} before the answer</span></label>
    <textarea id="d-{c.ask}" bind:value={decisions[c.ask]}></textarea>
    <div class="answer">
      <button disabled={busy[c.ask]} onclick={() => answer(c, 'yes')}>Yes, approve</button>
      <button class="no" disabled={busy[c.ask]} onclick={() => answer(c, 'no')}>No</button>
      {#if error[c.ask]}<span class="error">{error[c.ask]}</span>{/if}
    </div>
  </section>
{/each}

<style>
  .checkpoint { border-color: var(--warning); }
  .question { margin: 0 0 8px; color: var(--ink-2); }
  details { margin: 6px 0; }
  summary { cursor: pointer; color: var(--ink-3); font-size: 0.85rem; }
  .doc { font-size: 13.5px; max-height: 60vh; overflow: auto; }
  .doc :global(table) { border-collapse: collapse; margin: 6px 0; }
  .doc :global(td) { border: 1px solid var(--border); padding: 3px 7px; vertical-align: top; }
  .doc :global(code) { font: 12px var(--font-mono); background: var(--surface-2); padding: 1px 4px; border-radius: 4px; }
  label { display: block; margin-top: 10px; font-size: 0.85rem; }
  label span { color: var(--ink-3); margin-left: 4px; }
  textarea { width: 100%; min-height: 80px; box-sizing: border-box; font: inherit; padding: 8px; margin-top: 4px;
    background: var(--surface-2); color: var(--ink); border: 1px solid var(--border); border-radius: var(--radius-sm); }
  .answer { display: flex; gap: 8px; align-items: center; margin-top: 8px; }
  button { font: inherit; padding: 6px 14px; border-radius: var(--radius-sm); border: 0; background: var(--good); color: #0d1117; cursor: pointer; }
  button.no { background: var(--critical); }
  button:disabled { opacity: 0.5; }
  .error { color: var(--critical); font-size: 0.85rem; }
</style>

<!-- One step in full: what it does and when it is done (the process's own `does` and `done`), its models, entry and exit checks, repair
     rounds, files, tool calls and where its time went. Other facts of the process show as plain rows. -->
<script>
  import Facts from './Facts.svelte';
  import Stack from './Stack.svelte';
  import { CATS, KIND, STATE, checks, dur, min, pct, phaseName, short, split, toolSecs, toolShare, typeOf } from '$lib/process/derive.js';
  let { step, mapStep, d, folder = '', briefUrl = null, options = [], chosen = new Set() } = $props();

  const own = $derived({ ...(mapStep?.extra ?? {}), ...(step?.extra ?? {}) });
  const rest = $derived(Object.fromEntries(Object.entries(own).filter(([k]) => !['does', 'done', 'warnings'].includes(k))));
  const c = $derived(step ? checks(step) : { entry: [], exit: [] });
  const kind = $derived(step ? typeOf(step) : null);
  const share = $derived(step ? toolShare(step) : null);
  const worker = $derived((step?.used ?? []).filter((u) => u.role === 'worker'));
  const critic = $derived((step?.used ?? []).filter((u) => u.role === 'critic'));
  const hits = $derived(step ? options.filter((o) => o.saves?.[step.name]) : []);
  const byTool = $derived.by(() => {
    const by = {};
    for (const x of step?.tools ?? []) { const b = (by[x.tool] ||= { n: 0, secs: 0 }); b.n++; b.secs += x.end - x.start; }
    return Object.entries(by).sort((a, b) => b[1].secs - a[1].secs);
  });
  const span = $derived(Math.max(step?.secs ?? 1, 1));
  const files = $derived(step?.files ?? {});
  /** A file of the project opens in VS Code (its absolute path is the project's folder and the file's own). */
  const open = (f) => (folder ? 'vscode://file' + encodeURI(`${folder}/${f}`) : null);
  /** A file outside the project (the process's own prompt or rubric) is already an absolute path. */
  const openAbs = (f) => 'vscode://file' + encodeURI(f);
  const tail = (f) => f.split('/').slice(-2).join('/');
  const prompts = $derived(step?.prompts ?? null);

  // The brief a worker gets is assembled by rlt from the standing texts and the step's own: fetched when it is asked for.
  let brief = $state(null);   // {parts: [{heading, text}]} or {error}
  let busy = $state(false);
  $effect(() => { step?.id; brief = null; });
  async function showBrief() {
    if (brief) { brief = null; return; }
    busy = true;
    const r = await fetch(briefUrl(step.id));
    const body = await r.json().catch(() => null);
    brief = r.ok ? body : { error: body?.error ?? `HTTP ${r.status}` };
    busy = false;
  }
</script>

<aside class="card detail">
  {#if !step && !mapStep}
    <p class="empty">Click a step.</p>
  {:else if !step}
    <div class="ph">Phase {mapStep.n.split('.')[0]}</div>
    <h3>{mapStep.n} {mapStep.name}</h3>
    <div class="chips"><span class="chip">{STATE[mapStep.state] ?? mapStep.state}</span><span class="chip">{mapStep.kind}</span></div>
    {#if own.does}<h4>What it does</h4><p>{own.does}</p>{/if}
    {#if own.done}<h4>Done when</h4><p>{own.done}</p>{/if}
    <Facts facts={rest} />
    <p class="empty">No result recorded for this step yet.</p>
  {:else}
    {@const [num, title] = split(step.name)}
    <div class="ph">Phase {phaseName(d, step.phase)}</div>
    <h3>{num} {title}</h3>
    <div class="chips">
      <span class="chip" class:ok={step.met} class:bad={!step.met}>{KIND[step.kind] ?? step.kind}{step.met ? '' : ', not met'}</span>
      <span class="chip">{{ ai: 'agent step', script: 'deterministic step', human: 'human checkpoint' }[kind]}</span>
      <span class="chip">{min(step.secs)} min</span>
      {#if share !== null}<span class="chip" title="of its agent sessions' time spent waiting on tools">{pct(share)} tool wait</span>{/if}
      <span class="chip">{new Date(step.start * 1000).toLocaleTimeString()}</span>
    </div>
    <h4>What it does</h4>
    <p>{#if own.does}{own.does}{:else}<span class="empty">not described</span>{/if}</p>
    {#if own.done}<h4>Done when</h4><p>{own.done}</p>{/if}
    {#if own.warnings?.length}<h4>Warnings</h4>{#each own.warnings as w (w)}<p class="warn">⚠ {w}</p>{/each}{/if}

    {#if worker.length || critic.length}
      <h4>Models</h4>
      <ul class="checks">
        {#each [['Worker', worker], ['Critic', critic]] as [label, list] (label)}
          {#if list.length}<li><span class="mark ok">·</span><div>{label}: <b>{list[0].agent}</b> · {[...new Set(list.map((u) => short(u.model)))].join(', ')}</div></li>{/if}
        {/each}
      </ul>
    {/if}
    {#if prompts}
      <h4>Prompts</h4>
      <ul class="files">
        {#if prompts.prompt}<li><span class="what">worker</span><a href={openAbs(prompts.prompt)} title="opens {prompts.prompt} in VS Code">{tail(prompts.prompt)}</a></li>{/if}
        {#if prompts.rubric}<li><span class="what">critic</span><a href={openAbs(prompts.rubric)} title="opens {prompts.rubric} in VS Code">{tail(prompts.rubric)}</a></li>{/if}
      </ul>
      {#if prompts.brief && briefUrl}
        <button class="link" onclick={showBrief} disabled={busy}>{brief ? 'Hide the brief' : busy ? 'Loading…' : 'Show the brief the worker gets'}</button>
        {#if brief?.error}<p class="warn">{brief.error}</p>{/if}
        {#each brief?.parts ?? [] as part (part.heading)}
          <details class="part"><summary>{part.heading}</summary><pre>{part.text}</pre></details>
        {/each}
      {/if}
    {/if}
    <h4>Entry checks</h4>
    {@render checkList(c.entry)}
    <h4>Exit checks</h4>
    {@render checkList(c.exit)}
    {#if step.why_repaired?.length}
      <h4>Repair rounds</h4>
      <ol class="repairs">{#each step.why_repaired as w (w)}<li>{w}</li>{/each}</ol>
    {/if}
    {#if hits.length}
      <h4>What-if options for this step</h4>
      <ul class="checks">
        {#each hits as o (o.id)}<li><span class="mark ok">{chosen.has(o.id) ? '✓' : '·'}</span><div>{o.id} {o.title}<span class="kind">would save {min(o.saves[step.name])} min</span></div></li>{/each}
      </ul>
    {/if}
    {#each [['Read (by its agents)', files.inputs], ['Written (changed by its commits)', files.outputs]] as [label, list] (label)}
      {#if list?.files?.length}
        <h4>{label}</h4>
        <ul class="files">{#each list.files as f (f)}<li>{#if open(f)}<a href={open(f)} title="opens {folder}/{f} in VS Code">{f}</a>{:else}{f}{/if}</li>{/each}</ul>
        {#if list.more}<div class="empty">and {list.more} more</div>{/if}
      {/if}
    {/each}
    {#if rest && Object.keys(rest).length}<h4>Facts</h4><Facts facts={rest} />{/if}
    <h4>Tools the agent ran <span class="kind">on the step's own time axis</span></h4>
    {#if !step.tools.length}
      <div class="empty">no agent tool calls logged</div>
    {:else}
      <p class="why">{step.tools.length} calls, {toolSecs(step).toFixed(0)} s: {byTool.map(([k, v]) => `${k} ${v.n}× ${v.secs.toFixed(0)} s`).join(' · ')}</p>
      <div class="gantt">
        {#each step.tools as x, xi (xi)}
          <div class="g" title={x.label}>
            <div class="l"><b>{x.tool}</b>{x.label}</div><div class="s">{(x.end - x.start).toFixed(0)} s</div>
            <div class="lane"><i style="left:{(100 * (x.start - step.start)) / span}%;width:{(100 * (x.end - x.start)) / span}%"></i></div>
          </div>
        {/each}
      </div>
    {/if}
    <h4>Time</h4>
    <Stack totals={step.cats} whole={span} mini />
    <div class="parts">
      {#each CATS.filter(([k]) => step.cats[k] > 0) as [k, l] (k)}
        <div><i style="background:var(--cat-{k})"></i><span>{l}</span><b>{dur(step.cats[k])}</b></div>
      {:else}<span class="empty">no calls logged</span>{/each}
    </div>
    <h4>Result</h4>
    <p class="why">{step.rationale}</p>
  {/if}
</aside>

{#snippet checkList(items)}
  {#if !items.length}
    <div class="empty">none ran</div>
  {:else}
    <ul class="checks">
      {#each items as ch, i (i)}
        <li>
          <span class="mark" class:ok={ch.met !== false} class:bad={ch.met === false}>{ch.met === false ? '✗' : '✓'}</span>
          <div>{ch.name}<span class="kind">{ch.kind ?? ch.when}{ch.runs > 1 ? ` · ran ${ch.runs}×${ch.failed ? `, failed ${ch.failed}×` : ''}` : ''}</span>
            {#if ch.why}<div class="why">{ch.why}</div>{/if}</div>
        </li>
      {/each}
    </ul>
  {/if}
{/snippet}

<style>
  .detail { position: sticky; top: 14px; max-height: calc(100vh - 28px); overflow: auto; }
  .ph { color: var(--ink-3); font-size: 12px; text-transform: uppercase; letter-spacing: 0.06em; }
  h3 { margin: 2px 0 6px; font-size: 18px; letter-spacing: -0.01em; color: var(--ink); }
  h4 { font-size: 12px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--ink-3); margin: 16px 0 6px; font-weight: 600; }
  p { margin: 0 0 6px; font-size: 13px; }
  .chips { display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 12px; }
  .chip { font-size: 12px; border: 1px solid var(--border); border-radius: 20px; padding: 1px 9px; color: var(--ink-3); }
  .chip.ok { color: var(--good); border-color: currentColor; }
  .chip.bad { color: var(--critical); border-color: currentColor; }
  .checks { list-style: none; margin: 0; padding: 0; font-size: 13px; }
  .checks li { display: grid; grid-template-columns: 18px 1fr; gap: 6px; padding: 4px 0; border-bottom: 1px solid var(--border); }
  .checks li:last-child { border-bottom: 0; }
  .mark { font-weight: 700; }
  .ok { color: var(--good); }
  .bad { color: var(--critical); }
  .kind { color: var(--ink-3); font-size: 11.5px; margin-left: 4px; font-weight: 400; text-transform: none; letter-spacing: 0; }
  .why { color: var(--ink-3); font-size: 12px; }
  .warn { color: var(--critical); }
  .repairs { margin: 0; padding-left: 18px; font-size: 12.5px; }
  .repairs li { margin-bottom: 6px; }
  .files { list-style: none; margin: 0 0 4px; padding: 0; font-size: 12px; font-family: var(--font-mono); }
  .files li { padding: 1px 0; overflow-wrap: anywhere; }
  .files a { color: var(--accent); text-decoration: none; }
  .files a:hover { text-decoration: underline; }
  .files .what { display: inline-block; width: 52px; color: var(--ink-3); font-family: var(--font-sans, inherit); }
  .link { background: none; border: 0; padding: 0; color: var(--accent); font-size: 12.5px; cursor: pointer; }
  .link:hover { text-decoration: underline; }
  .part { margin-top: 6px; font-size: 12.5px; }
  .part summary { cursor: pointer; color: var(--ink); }
  .part pre { margin: 4px 0 0; padding: 8px; max-height: 260px; overflow: auto; white-space: pre-wrap; overflow-wrap: anywhere; font-size: 11.5px; border: 1px solid var(--border); border-radius: 6px; background: var(--progress-track); }
  .parts { font-size: 12.5px; margin-top: 6px; }
  .parts div { display: grid; grid-template-columns: 14px 1fr auto; gap: 6px; align-items: center; padding: 2px 0; }
  .parts i { width: 10px; height: 10px; border-radius: 3px; }
  .empty { color: var(--ink-3); font-size: 12.5px; }
  .gantt { font-size: 11.5px; }
  .g { display: grid; grid-template-columns: 1fr 34px; gap: 6px; align-items: center; padding: 1px 0; }
  .g .l { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; color: var(--ink-3); }
  .g .l b { color: var(--ink); font-weight: 600; margin-right: 4px; }
  .g .s { text-align: right; color: var(--ink-3); }
  .lane { grid-column: 1 / -1; position: relative; height: 4px; background: var(--progress-track); border-radius: 2px; margin-bottom: 3px; }
  .lane i { position: absolute; top: 0; bottom: 0; min-width: 2px; background: var(--ink); opacity: 0.6; border-radius: 2px; }
  @media (max-width: 1000px) { .detail { position: static; max-height: none; } }
</style>

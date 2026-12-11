<script>
  // The agent's own words, as the last thing it said between two actions.
  let { text = '', agent = '' } = $props();
</script>

<p class="sub">{#if text}<span class="who">{agent}</span> “{text}”{/if}</p>

<style>
  .sub { margin: 0; font: italic 22px/1.3 var(--font-sans); color: var(--ink); min-height: 2.6em; display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .who { font-style: normal; font-size: 13px; letter-spacing: 0.18em; text-transform: uppercase; color: var(--accent); margin-right: 8px; }
</style>

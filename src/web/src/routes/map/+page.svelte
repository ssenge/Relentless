<script>
  // The live map on its own page, for a screen: `?replay=1` plays the recorded activity back (see MapView).
  import MapView from '$lib/components/map/MapView.svelte';
</script>

<svelte:head><title>rlt · map</title></svelte:head>

<MapView />

<style>
  :global(body) { margin: 0; background: #05070b; overflow: hidden; }
</style>

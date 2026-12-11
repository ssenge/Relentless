<script>
  import '../app.css';
  import { onMount } from 'svelte';
  import { loadBrand } from '$lib/brand.svelte.js';
  let { children } = $props();
  onMount(loadBrand);
</script>

{@render children()}

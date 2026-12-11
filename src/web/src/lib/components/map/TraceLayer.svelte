<script>
  // Curves from the legacy file to the file that replaces it, drawn across the gap between the two graphs; each fades
  // with the time since its new file was last written.
  import { heat } from '$lib/map/heat.js';
  import { brand, rgbOf } from '$lib/brand.svelte.js';
  let canvas;

  /** @param {{pairs: {a: {x:number,y:number}, b: {x:number,y:number}, t: number}[], now: number}} f in the layer's own pixels */
  export function draw({ pairs, now }) {
    if (!canvas) return;
    const r = canvas.getBoundingClientRect();
    if (canvas.width !== r.width || canvas.height !== r.height) { canvas.width = r.width; canvas.height = r.height; }
    const c = canvas.getContext('2d');
    c.clearRect(0, 0, canvas.width, canvas.height);
    c.lineWidth = 1.2;
    for (const p of pairs) {
      const h = 0.18 + 0.82 * heat(p.t, now, 90_000);
      c.strokeStyle = `rgba(${rgbOf(brand.accent)}, ${(0.12 + 0.6 * h).toFixed(3)})`;
      c.beginPath();
      c.moveTo(p.a.x, p.a.y);
      const mid = (p.a.x + p.b.x) / 2;
      c.bezierCurveTo(mid, p.a.y, mid, p.b.y, p.b.x, p.b.y);
      c.stroke();
    }
  }

  /** The layer's top-left on the page. */
  export function origin() {
    const r = canvas.getBoundingClientRect();
    return { x: r.left, y: r.top };
  }
</script>

<canvas bind:this={canvas}></canvas>

<style>
  canvas { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; z-index: 2; }
</style>

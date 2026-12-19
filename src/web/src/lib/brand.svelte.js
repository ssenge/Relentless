// The look a process brings (`ui.brand` in its workflow file): name, accent colour, logo. rlt's own look is the
// default; a process that belongs to someone wears theirs. The colours are checked again here: they go into a style.
const HEX = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i;

export const brand = $state({ name: 'Relentless', accent: '#39c5cf', accentDim: '#2b8f96', logo: '/logo.png', custom: false });

/** Fetch the process's brand and put it on the page: the colour variables and the name; the default stays on a failure. */
export async function loadBrand() {
  try {
    const p = new URL(location.href).searchParams.get('p');
    const q = p ? `?p=${encodeURIComponent(p)}` : '';
    const ui = await (await fetch(`/api/ui${q}`)).json();
    const b = ui?.brand;
    if (!b || !HEX.test(b.accent) || !HEX.test(b.accent_dim)) return;
    Object.assign(brand, { name: String(b.name), accent: b.accent, accentDim: b.accent_dim, logo: b.logo ? `/api/brand/logo${q}` : '', custom: true });
    const root = document.documentElement.style;
    root.setProperty('--accent', b.accent);
    root.setProperty('--accent-dim', b.accent_dim);
  } catch {
    /* no rlt serve, or none of this: the default look */
  }
}

/** `#rgb` or `#rrggbb` as `r, g, b`, for canvas colours with an alpha. */
export function rgbOf(hex) {
  const h = hex.slice(1);
  const f = h.length === 3 ? [...h].map((c) => c + c).join('') : h;
  return [0, 2, 4].map((i) => parseInt(f.slice(i, i + 2), 16)).join(', ');
}

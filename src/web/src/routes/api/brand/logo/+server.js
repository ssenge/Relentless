import { rltBytes } from '$lib/server/rlt.js';

// Proxy: /api/brand/logo → rlt serve, the image of the process's `ui.brand.logo`. An SVG is served with a
// sandboxing policy: it is only ever shown through <img>, and never runs script.
export async function GET({ url }) {
  const { status, type, bytes } = await rltBytes(`/api/brand/logo${url.search}`);
  if (status !== 200) return new Response(null, { status: status === 0 ? 502 : status });
  return new Response(bytes, { headers: { 'Content-Type': type, 'Cache-Control': 'max-age=300', 'Content-Security-Policy': "sandbox; default-src 'none'; style-src 'unsafe-inline'" } });
}

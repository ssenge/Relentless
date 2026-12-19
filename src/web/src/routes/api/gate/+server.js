import { json } from '@sveltejs/kit';
import { rltGet } from '$lib/server/rlt.js';

// Proxy: /api/gate → rlt serve, with the query (`p`, the project) passed on.
export async function GET({ url }) {
  const { status, body } = await rltGet(`/api/gate${url.search}`);
  return json(body ?? {}, { status: status === 0 ? 502 : status });
}


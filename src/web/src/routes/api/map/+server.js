import { json } from '@sveltejs/kit';
import { rltGet } from '$lib/server/rlt.js';

// Proxy: /api/map<query> → rlt serve /api/map (see docs/WORKFLOW_FILES.md)
export async function GET({ url }) {
  const { status, body } = await rltGet(`/api/map${url.search}`);
  return json(body ?? {}, { status: status === 0 ? 502 : status });
}

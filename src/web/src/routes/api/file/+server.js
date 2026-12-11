import { json } from '@sveltejs/kit';
import { rltGet } from '$lib/server/rlt.js';

// Proxy: /api/file<query> → rlt serve /api/file (see docs/WORKFLOW_FILES.md)
export async function GET({ url }) {
  const { status, body } = await rltGet(`/api/file${url.search}`);
  return json(body ?? {}, { status: status === 0 ? 502 : status });
}

import { json } from '@sveltejs/kit';
import { rltGet } from '$lib/server/rlt.js';

// Proxy: /api/activity<query> → rlt serve /api/activity (see docs/WORKFLOW_FILES.md)
export async function GET({ url }) {
  const { status, body } = await rltGet(`/api/activity${url.search}`);
  return json(body ?? {}, { status: status === 0 ? 502 : status });
}

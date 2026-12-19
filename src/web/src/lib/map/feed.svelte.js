// The map page's data: the recorded activity (all of it for a replay, the new lines for a live run), the two graphs, the
// trace, and the run's live state. Polls the BFF; the browser never calls rlt directly.

const get = (path) => fetch(path).then(async (r) => ({ ok: r.ok, status: r.status, body: await r.json().catch(() => null) }));

export class Feed {
  events = $state([]);      // every event so far, in the order recorded
  map = $state(null);       // /api/map: {peek, before, after, trace}
  live = $state(null);      // /api/state: the run's dashboard (steps, asks, goals, tokens)
  reviews = $state([]);     // the critics' last evaluations
  error = $state('');
  loaded = $state(false);
  #next = 0;
  #timers = [];
  #q = '';

  /** @param {string} query `?p=<project>` or '' */
  constructor(query = '') {
    this.#q = query;
  }

  #url(path, more = '') {
    const parts = [this.#q.replace(/^\?/, ''), more].filter(Boolean).join('&');
    return parts ? `${path}?${parts}` : path;
  }

  /** Read every recorded event (a replay): pages of the activity file until it ends. */
  async loadAll() {
    this.events = [];
    this.#next = 0;
    for (let guard = 0; guard < 1000; guard++) {
      const got = await this.#more();
      if (!got) break;
    }
    this.loaded = true;
  }

  async #more() {
    const r = await get(this.#url('/api/activity', `after=${this.#next}`));
    if (!r.ok) {
      this.error = r.body?.error ?? `rlt serve answered ${r.status}`;
      return 0;
    }
    if (r.body.reset) this.events = [];
    const fresh = r.body.events ?? [];
    this.#next = r.body.next;
    if (fresh.length) this.events = this.events.concat(fresh);
    return fresh.length;
  }

  /** Follow a live run: new events every second, the graphs and the state a little less often. */
  follow() {
    const every = (ms, f) => {
      f();
      this.#timers.push(setInterval(f, ms));
    };
    every(1000, () => this.#more());
    every(5000, () => this.refreshMap());
    every(2000, () => this.refreshState());
    this.loaded = true;
  }

  async refreshMap() {
    const r = await get(this.#url('/api/map'));
    if (r.ok) {
      this.map = r.body;
      this.error = '';
    } else this.error = r.body?.error ?? `rlt serve answered ${r.status}`;
  }

  async refreshState() {
    const [s, v] = await Promise.all([get(this.#url('/api/state')), get(this.#url('/api/reviews'))]);
    this.live = s.ok && !s.body?.waiting ? s.body : null;
    this.reviews = v.body?.reviews ?? [];
  }

  /** Keep the graphs coming while a build is on (a replay asks once the events are in, then until both are built). */
  untilBuilt() {
    const t = setInterval(async () => {
      await this.refreshMap();
      const m = this.map;
      if (m && !m.before?.building && !m.after?.building && m.before?.graph && m.after?.graph) clearInterval(t);
    }, 2000);
    this.#timers.push(t);
  }

  stop() {
    this.#timers.forEach(clearInterval);
    this.#timers = [];
  }
}

/** `?p=<project>` of the page's own query, passed on to every call. */
export function projectQuery(search) {
  const p = new URLSearchParams(search).get('p');
  return p ? `?p=${encodeURIComponent(p)}` : '';
}

import { describe, it, expect } from 'vitest';
import { timeline, cursor, runTime, marks, GAP_PLAY } from './clock.js';
import { heat, lit, parse, HALF_LIFE } from './heat.js';
import { indexByFile, idsFor, belongs, linkGroups, phrase } from './nodes.js';
import { classOf, edgeType, EDGES } from './kinds.js';
import { empty, add, active, rate, duration } from './stats.js';

const ev = (ts_ms, extra = {}) => ({ ts_ms, kind: 'read', paths: [], ...extra });

describe('the replay clock', () => {
  it('plays a burst faster than it happened and a quiet stretch in a moment', () => {
    const tl = timeline([ev(0), ev(800), ev(1600), ev(7_200_000)]);
    expect(tl.at).toEqual([0, 100, 200, 200 + GAP_PLAY]);
    expect(tl.total).toBe(1400);
  });
  it('counts the events played at a time', () => {
    const tl = timeline([ev(0), ev(800), ev(1600)]);
    expect([-1, 0, 99, 100, 200, 999].map((t) => cursor(tl, t))).toEqual([0, 1, 1, 2, 3, 3]);
    expect(cursor(timeline([]), 5)).toBe(0);
  });
  it('maps replay time back to the run time, interpolating inside a stretch', () => {
    const events = [ev(1000), ev(1800), ev(3_601_800)];
    const tl = timeline(events);
    expect(runTime(events, tl, 0)).toBe(1000);
    expect(runTime(events, tl, 50)).toBe(1400);
    expect(runTime(events, tl, 100 + GAP_PLAY / 2)).toBe(1800 + 1_800_000);
    expect(runTime(events, tl, 1e9)).toBe(3_601_800);
    expect(runTime([], timeline([]), 5)).toBe(0);
  });
  it('marks where each step starts', () => {
    const events = [ev(0, { step: 'a' }), ev(80, { step: 'a' }), ev(160, { step: 'b' }), ev(240, {}), ev(320, { step: 'a' })];
    expect(marks(events, timeline(events))).toEqual([{ step: 'a', at: 0 }, { step: 'b', at: 20 }, { step: 'a', at: 40 }]);
  });
});

describe('heat', () => {
  it('halves every half-life and is zero without a touch or before it', () => {
    expect(heat(0, 0)).toBe(1);
    expect(heat(0, HALF_LIFE)).toBeCloseTo(0.5);
    expect(heat(0, 3 * HALF_LIFE)).toBeCloseTo(0.125);
    expect(heat(null, 5)).toBe(0);
    expect(heat(10, 5)).toBe(0);
  });
  it('colours a touch from the node colour toward the touch colour', () => {
    expect(lit('read', 0, '#000000')).toBe('rgb(0,0,0)');
    expect(lit('read', 1, '#000000')).toBe('rgb(255,232,160)');
    expect(lit('edit', 1, '#102030')).toBe('rgb(255,120,40)');
    expect(lit('edit', 5, '#000000')).toBe('rgb(255,120,40)');
    expect(parse('rgb(1, 2, 3)')).toEqual([1, 2, 3]);
  });
});

const graph = { nodes: [
  { id: 'c', file: 'legacy/Form.vb', line: 1 }, { id: 'm1', file: 'legacy/Form.vb', line: 20 }, { id: 'm2', file: 'legacy/Form.vb', line: 90 },
  { id: 'x', file: 'legacy/db/Db.vb', line: null }, { id: 'nofile', file: null }] };

describe('nodes of an event', () => {
  const index = indexByFile(graph);
  it('indexes the nodes that name a file', () => {
    expect([...index.keys()]).toEqual(['legacy/Form.vb', 'legacy/db/Db.vb']);
  });
  it('takes the nodes in the read lines, or the whole file where none is there or no lines are named', () => {
    expect(idsFor(index, { paths: ['legacy/Form.vb'], lines: [10, 30] })).toEqual(['m1']);
    expect(idsFor(index, { paths: ['legacy/Form.vb'], lines: [500, 600] })).toEqual(['c', 'm1', 'm2']);
    expect(idsFor(index, { paths: ['legacy/Form.vb'] })).toEqual(['c', 'm1', 'm2']);
  });
  it('takes the files under a folder and nothing for a path the graph lacks', () => {
    expect(idsFor(index, { paths: ['legacy/db'] })).toEqual(['x']);
    expect(idsFor(index, { paths: ['legacy/'] })).toEqual(['c', 'm1', 'm2', 'x']);
    expect(idsFor(index, { paths: ['elsewhere/a.ts'] })).toEqual([]);
    expect(idsFor(index, {})).toEqual([]);
  });
  it('knows which side an event belongs to', () => {
    expect(belongs(index, { paths: ['legacy/db'] })).toBe(true);
    expect(belongs(index, { paths: ['modernized/a.ts'] })).toBe(false);
    expect(belongs(index, {})).toBe(false);
  });
});

describe('stats', () => {
  it('counts files read and written once, runs, words and tokens', () => {
    const s = empty();
    [ev(0, { paths: ['a'], tokens: 5 }), ev(1, { paths: ['a'] }), ev(2, { kind: 'edit', paths: ['b'] }), ev(3, { kind: 'write', paths: ['b', 'c'] }),
     ev(4, { kind: 'run' }), ev(5, { kind: 'think', tokens: 7 })].forEach((e) => add(s, e));
    expect([s.read.size, s.written.size, s.runs, s.words, s.tokens, s.events]).toEqual([1, 2, 1, 1, 12, 6]);
  });
  it('counts sessions active in the window and not finished', () => {
    const s = empty();
    add(s, ev(1000, { session: 'a' }));
    add(s, ev(50_000, { session: 'b' }));
    add(s, ev(60_000, { session: 'c' }));
    add(s, ev(61_000, { session: 'c', kind: 'result' }));
    expect(active(s, 100_000)).toBe(1);
    expect(active(s, 200_000)).toBe(0);
    expect(active(s, 0)).toBe(0);
  });
  it('gives tokens per second over a window and a readable duration', () => {
    const events = [ev(1000, { tokens: 100 }), ev(20_000, { tokens: 200 }), ev(40_000, { tokens: 900 })];
    expect(rate(events, 30_000)).toBeCloseTo(10);
    expect([0, 35_000, 247_000, 3_900_000].map(duration)).toEqual(['0s', '35s', '4m 07s', '1h 05m']);
  });
});

import { seed, unit, communityColor, hsl } from './layout.js';

describe('layout', () => {
  const nodes = [{ id: 'a', community: 1 }, { id: 'b', community: 1 }, { id: 'c', community: 2 }];
  it('places the same graph the same way, every node somewhere', () => {
    const one = seed(nodes);
    expect([...one.keys()]).toEqual(['a', 'b', 'c']);
    expect(seed(nodes)).toEqual(one);
    expect([...one.values()].every((p) => Number.isFinite(p.x) && Number.isFinite(p.y))).toBe(true);
  });
  it('keeps settled nodes where they are and puts a new one beside its community', () => {
    const settled = new Map([['a', { x: 500, y: 500 }]]);
    const next = seed([...nodes, { id: 'd', community: 1 }], settled);
    expect(next.get('a')).toEqual({ x: 500, y: 500 });
    expect(next.get('d')).toEqual(seed(nodes.concat([{ id: 'd', community: 1 }])).get('d'));
  });
  it('has stable pseudo-random numbers and valid colours', () => {
    expect(unit('x', 1)).toBe(unit('x', 1));
    expect(unit('x', 1)).not.toBe(unit('x', 2));
    expect(communityColor(3)).toMatch(/^#[0-9a-f]{6}$/);
    expect(communityColor(null)).toMatch(/^#[0-9a-f]{6}$/);
    expect(hsl(0, 1, 0.5)).toBe('#ff0000');
  });
});

describe('a node\'s links', () => {
  it('are grouped by direction and relation, the commonest first, and named in words', () => {
    const g = linkGroups([
      { dir: 'out', relation: 'calls', id: 'a' }, { dir: 'in', relation: 'calls', id: 'b' },
      { dir: 'out', relation: 'calls', id: 'c' }, { dir: 'out', relation: 'weird', id: 'd' }
    ]);
    expect(g.map((x) => [x.dir, x.relation, x.ids])).toEqual([['out', 'calls', ['a', 'c']], ['in', 'calls', ['b']], ['out', 'weird', ['d']]]);
    expect(g.map(phrase)).toEqual(['calls', 'called by', 'weird']);
    expect(phrase({ dir: 'in', relation: 'weird' })).toBe('weird (from)');
  });
});

describe('the classes of node and the types of edge', () => {
  it('give a node its class from Graphify\'s kind, else from its label', () => {
    expect(['class', 'method', 'field', 'file', 'external_event'].map((k) => classOf(k, 'x'))).toEqual(['type', 'callable', 'data', 'file', 'external']);
    expect(classOf('symbol', 'run()')).toBe('callable');
    expect(classOf('symbol', 'app-stack.ts')).toBe('file');
    expect(classOf('symbol', 'constructs@10.8.1')).toBe('external');
    expect(classOf('symbol', 'AppStack')).toBe('type');
  });
  it('colour an edge by its strongest relation, and an unknown one as structure', () => {
    expect(edgeType(['contains', 'calls']).id).toBe('calls');
    expect(edgeType(['contains', 'inherits']).id).toBe('inherits');
    expect(edgeType(['unheard-of']).id).toBe(EDGES[EDGES.length - 1].id);
    expect(edgeType().id).toBe('contains');
  });
});

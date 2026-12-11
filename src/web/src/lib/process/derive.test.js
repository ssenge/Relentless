import { describe, it, expect } from 'vitest';
import { stopsOf, byCat, toolSecs, toolShare, typeOf, derive, kpis, checks, notes, savedOf, ticks, split, hotSpots, attemptsOf, phaseTotals } from './derive.js';
import { mdHtml } from './md.js';

const seg = (cat, start, end, extra = {}) => ({ cat, start, end, ...extra });
const step = (name, start, end, extra = {}) => ({ name, phase: name.split('.')[0], kind: 'done', met: true, start, end, repairs: 0, segments: [], tools: [], hooks: [], ...extra });
const profile = {
  start: 0, end: 600, tokens: 12000, cost: 1.5, task_force: 1,
  map: { phases: [{ n: 1, name: 'Setup' }, { n: 2, name: 'Build' }] },
  steps: [
    step('1.1 Env', 0, 60, { segments: [seg('check', 0, 60, { label: 'env', met: true })] }),
    step('2.1 Code', 60, 600, { agent: true, repairs: 1, segments: [seg('agent', 60, 400), seg('repair', 400, 500), seg('critic', 500, 600, { label: 'review', met: false })],
      tools: [{ tool: 'Bash', start: 100, end: 200 }, { tool: 'Read', start: 150, end: 250 }],
      hooks: [{ when: 'before', name: 'inputs', met: true }, { when: 'after', name: 'parses', met: false }, { when: 'after', name: 'parses', met: true }],
      used: [{ role: 'worker', agent: 'claude', model: 'claude-sonnet-5-5' }, { role: 'critic', agent: 'claude', model: 'claude-opus-5-5' }] })
  ]
};

describe('times', () => {
  it('sums seconds per kind of work', () => {
    const c = byCat([seg('agent', 0, 10), seg('agent', 20, 25), seg('check', 30, 31)]);
    expect([c.agent, c.check, c.human]).toEqual([15, 1, 0]);
  });
  it('counts overlapping tool calls once', () => {
    expect(toolSecs({ tools: [{ start: 0, end: 10 }, { start: 5, end: 12 }, { start: 20, end: 25 }] })).toBe(17);
    expect(toolSecs({})).toBe(0);
  });
  it('gives the tool share only for a session with tool calls', () => {
    const d = derive(profile);
    expect(toolShare(d.steps[0])).toBeNull();
    expect(toolShare(d.steps[1])).toBeCloseTo(150 / 440, 5);
  });
  it('tells agent, human and script steps apart', () => {
    expect(typeOf({ kind: 'checkpoint' })).toBe('human');
    expect(typeOf({ kind: 'done', agent: true })).toBe('ai');
    expect(typeOf({ kind: 'done', segments: [seg('repair', 0, 1)] })).toBe('ai');
    expect(typeOf({ kind: 'done', segments: [seg('check', 0, 1)] })).toBe('script');
  });
});

describe('the profile', () => {
  it('derives totals, phases and their names', () => {
    const d = derive(profile);
    expect(d.wall).toBe(600);
    expect(d.sessions).toBe(2);
    expect(Object.keys(d.phases)).toEqual(['1', '2']);
    expect(d.names['2']).toBe('Build');
    expect(phaseTotals(d).map((p) => [p.name, p.secs, p.repairs])).toEqual([['1 Setup', 60, 0], ['2 Build', 540, 1]]);
  });
  it('survives a profile with no steps', () => {
    const d = derive({});
    expect(d.steps).toEqual([]);
    expect(notes(d, ['own'])).toEqual(['own']);
  });
  it('lists the figures, the generic ones first and the process\'s own last', () => {
    const k = kpis(derive(profile), [{ value: 3, label: 'own' }]);
    expect(k[0]).toEqual({ value: '10.0', unit: 'min', label: 'wall time' });
    expect(k.at(-1).label).toBe('own');
    expect(k.find((x) => x.label === 'agent cost').value).toBe('$1.50');
  });
  it('sums a hook to one line with how often it ran and failed', () => {
    const c = checks(derive(profile).steps[1]);
    expect(c.entry.map((h) => h.name)).toEqual(['inputs']);
    const parses = c.exit.find((h) => h.name === 'parses');
    expect([parses.runs, parses.failed]).toEqual([2, 1]);
    expect(c.exit.find((h) => h.name === 'review').kind).toBe('critic');
  });
  it('writes notes with the models and the tool wait', () => {
    const text = notes(derive(profile)).join('\n');
    expect(text).toContain('2.1 Code');
    expect(text).toContain('claude · sonnet-5-5 2×');
    expect(text).toContain('critic: claude · opus-5-5');
    expect(text).toContain('wait on their tools');
  });
  it('lists the slowest steps first', () => {
    expect(hotSpots(derive(profile).steps, 1)[0].name).toBe('2.1 Code');
  });
  it('splits a step name', () => {
    expect(split('2.1 Code it')).toEqual(['2.1', 'Code it']);
    expect(split('end')).toEqual(['end', '']);
  });
  it('finds the attempts of a map step by its number', () => {
    const steps = [step('2.1 Code', 0, 1, { parts: [{ role: 'do' }] }), step('2.1 Code', 1, 2, { parts: [] }), step('2.2 X', 2, 3, { parts: [{ role: 'do' }] })];
    expect(attemptsOf({ n: '2.1' }, steps)).toHaveLength(1);
  });
});

describe('what-if', () => {
  it('saves at most the step\'s own time and counts only chosen options', () => {
    const s = { name: '2.1 Code', secs: 100 };
    const options = [{ id: 'a', saves: { '2.1 Code': 70 } }, { id: 'b', saves: { '2.1 Code': 70 } }, { id: 'c', saves: { '2.1 Code': 5 } }];
    expect(savedOf(s, options, new Set(['a']))).toBe(70);
    expect(savedOf(s, options, new Set(['a', 'b']))).toBe(100);
    expect(savedOf(s, options, new Set())).toBe(0);
  });
});

describe('the axis', () => {
  it('keeps the labels to about a dozen', () => {
    expect(ticks(600).map((t) => t.label)).toEqual(['0′', '5′', '10′']);
    expect(ticks(3 * 3600).length).toBeLessThanOrEqual(13);
    expect(ticks(10 * 3600).at(-1).label).toMatch(/h$/);
    const long = ticks(76000 * 60);
    expect(long.length).toBeLessThanOrEqual(13);
    expect(long.at(-1).label).toMatch(/d$/);
  });
});

describe('markdown', () => {
  it('escapes first, then makes headings, lists, tables and code', () => {
    const html = mdHtml('# T\n- a `x`\n  more\n\n| h | i |\n|---|---|\n| 1 | **2** |\n<script>');
    expect(html).toContain('<h2>T</h2>');
    expect(html).toContain('<li>a <code>x</code> more</li>');
    expect(html).toContain('<table><tr><td>h</td><td>i</td></tr><tr><td>1</td><td><b>2</b></td></tr></table>');
    expect(html).toContain('&lt;script&gt;');
    expect(html).not.toContain('<script>');
  });
  it('is empty for no text', () => {
    expect(mdHtml('')).toBe('');
    expect(mdHtml(undefined)).toBe('');
  });
});

describe('stops', () => {
  const work = (name, a, b) => step(name, a, b, { segments: [seg('agent', a, b)] });
  it('a gap of days between two stretches of work is a stop, not run time', () => {
    const profile = { start: 0, end: 5_000_000, steps: [work('1.1 A', 0, 600), work('1.2 B', 4_000_000, 4_000_900)] };
    const d = derive(profile);
    expect(d.stops).toEqual([{ at: 600, len: 3_999_400 }]);
    expect(d.wall).toBe(1_000_600);
    expect(d.steps[1].start).toBe(600);
    expect(d.stops[0].at).toBe(600);
    expect(d.stopped).toBe(3_999_400);
  });
  it('a driver wait that spans the gap is no work, and the totals lose it', () => {
    const driver = step('start', 0, 4_000_900, { segments: [seg('driver', 0, 4_000_900)] });
    const d = derive({ start: 0, end: 4_000_900, steps: [driver, work('1.1 A', 0, 600), work('1.2 B', 4_000_000, 4_000_900)] });
    expect(d.wall).toBe(1_500);
    expect(d.all.driver).toBe(1_500);   // the driver's wait now spans only the work, not the days
  });
  it('a short pause or a step with no segments inside the run is no stop; a step spanning the gap is no work', () => {
    const quiet = { name: '1.3 C', start: 900, end: 1000, segments: [] };
    expect(stopsOf([work('1.1 A', 0, 600), work('1.2 B', 700, 900), quiet])).toEqual([]);
    const spanning = { name: 'start', start: 0, end: 9_000_000, segments: [] };
    expect(stopsOf([spanning, work('1.1 A', 0, 600), work('1.2 B', 4_000_000, 4_000_900)]).length).toBe(1);
  });
});

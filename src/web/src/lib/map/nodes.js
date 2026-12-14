// Which graph nodes an event touches. A graph node is a symbol (a class, a method) of a file; an event names files,
// and a read may name the lines it covers. Pure.

/** The nodes of a graph by file: `Map<file, node[]>`. */
export function indexByFile(graph) {
  const by = new Map();
  for (const n of graph?.nodes ?? []) {
    if (!n.file) continue;
    if (!by.has(n.file)) by.set(n.file, []);
    by.get(n.file).push(n);
  }
  return by;
}

/** The ids an event touches in a graph indexed by `indexByFile`: a file's nodes (those in the read lines, when it names
 *  them and any are there), a folder's files' nodes. */
export function idsFor(index, event) {
  const ids = [];
  for (const path of event.paths ?? []) {
    const nodes = index.get(path);
    if (nodes) {
      const [a, b] = event.lines ?? [];
      const inside = a == null ? [] : nodes.filter((n) => n.line != null && n.line >= a && n.line <= b);
      for (const n of inside.length ? inside : nodes) ids.push(n.id);
      continue;
    }
    const prefix = path.endsWith('/') ? path : path + '/';
    for (const [file, list] of index) if (file.startsWith(prefix)) for (const n of list) ids.push(n.id);
  }
  return ids;
}

/** Whether the graph (indexed) holds any node of the event's paths: which side an event belongs to. */
export function belongs(index, event) {
  return (event.paths ?? []).some((p) => index.has(p) || [...index.keys()].some((f) => f.startsWith(p.endsWith('/') ? p : p + '/')));
}

/** A node's links grouped by direction and relation, the commonest first: `[{dir: 'out'|'in', relation, ids}]`;
 *  `links` is `[{dir, relation, id}]` with `id` the node at the other end. */
export function linkGroups(links) {
  const by = new Map();
  for (const l of links) {
    const key = `${l.dir} ${l.relation}`;
    if (!by.has(key)) by.set(key, { dir: l.dir, relation: l.relation, ids: [] });
    by.get(key).ids.push(l.id);
  }
  return [...by.values()].sort((a, b) => b.ids.length - a.ids.length);
}

const OUT = { calls: 'calls', contains: 'contains', imports: 'imports', imports_from: 'imports from', inherits: 'inherits from', extends: 'extends',
  implements: 'implements', handles: 'handles', references: 'references', declares: 'declares', re_exports: 're-exports', cites: 'cites',
  indirect_call: 'calls indirectly', method: 'has the method', case_of: 'is a case of' };
const IN = { calls: 'called by', contains: 'contained in', imports: 'imported by', imports_from: 'imported by', inherits: 'inherited by', extends: 'extended by',
  implements: 'implemented by', handles: 'handled by', references: 'referenced by', declares: 'declared by', re_exports: 're-exported by', cites: 'cited by',
  indirect_call: 'called indirectly by', method: 'a method of', case_of: 'has the case' };

/** A link group in words: "calls", "called by", … (an unknown relation keeps its own name). */
export function phrase(group) {
  return (group.dir === 'out' ? OUT : IN)[group.relation] ?? (group.dir === 'out' ? group.relation : `${group.relation} (from)`);
}

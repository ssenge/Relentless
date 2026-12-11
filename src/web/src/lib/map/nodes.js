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

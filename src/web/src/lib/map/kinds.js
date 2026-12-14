// What a graph node is (its class, which sets its shape) and what an edge is (its type, which sets its colour), for the
// map and its legend. Graphify names a node's kind (class, method, …); the TypeScript side calls most things `symbol`,
// so the label tells the rest. Pure.

/** The classes of node, in the legend's order: the shape each is drawn in and what it covers. */
export const CLASSES = [
  { id: 'type', shape: 'square', size: 2.8, label: 'class, type, module', hint: 'a class, enum, namespace, module or other named type' },
  { id: 'callable', shape: 'circle', size: 1.5, label: 'method, function', hint: 'a method, constructor, function or script entry point' },
  { id: 'data', shape: 'triangle', size: 1.5, label: 'field, property', hint: 'a field, property or enum member' },
  { id: 'file', shape: 'rectangle', size: 2.6, label: 'file', hint: 'a source or project file' },
  { id: 'external', shape: 'diamond', size: 2, label: 'external', hint: 'something outside the code: a package, namespace, library type or event' }
];

const BY_ID = Object.fromEntries(CLASSES.map((c) => [c.id, c]));
const CALLABLE = new Set(['method', 'constructor', 'ts_scoped_callable', 'bash_entrypoint']);
const DATA = new Set(['field', 'property', 'enum_member']);
const TYPE = new Set(['class', 'enum', 'namespace', 'module', 'interface']);

/** The class id of a node of kind `kind` and label `label`. */
export function classOf(kind = '', label = '') {
  if (kind.startsWith('external')) return 'external';
  if (CALLABLE.has(kind)) return 'callable';
  if (DATA.has(kind)) return 'data';
  if (kind === 'file') return 'file';
  if (TYPE.has(kind)) return 'type';
  if (/@\d/.test(label)) return 'external';
  if (/\)$/.test(label)) return 'callable';
  if (/\.[A-Za-z][A-Za-z0-9]*$/.test(label)) return 'file';
  return 'type';
}

/** The class (shape, size) of a node of kind `kind` and label `label`. */
export function describeClass(kind, label) {
  return BY_ID[classOf(kind, label)];
}

/** The types of edge, in the legend's order and in the order a pair of nodes with several relations takes its colour from. */
export const EDGES = [
  { id: 'inherits', color: '#e0629d', label: 'inherits, implements', relations: ['inherits', 'extends', 'implements'] },
  { id: 'calls', color: '#4a8de0', label: 'calls', relations: ['calls', 'indirect_call'] },
  { id: 'refers', color: '#2fb0a8', label: 'references, handles', relations: ['references', 'handles', 'cites', 'case_of'] },
  { id: 'imports', color: '#9a7be0', label: 'imports', relations: ['imports', 'imports_from', 're_exports'] },
  { id: 'contains', color: '#4a5668', label: 'contains, declares', relations: ['contains', 'method', 'declares'] }
];

/** The type of an edge with these relations (the first of `EDGES` any of them belongs to). */
export function edgeType(relations = []) {
  return EDGES.find((e) => e.relations.some((r) => relations.includes(r))) ?? EDGES[EDGES.length - 1];
}

// The documents' Markdown, enough of it for the checkpoint viewer: headings, lists, tables, bold, code. Everything is escaped
// first, so the result is safe to insert as HTML.

const esc = (t) => String(t ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
const inline = (t) => t.replace(/`([^`]+)`/g, '<code>$1</code>').replace(/\*\*([^*]+)\*\*/g, '<b>$1</b>').replace(/\[([^\]]+)\]\(([^)]+)\)/g, '$1');

export function mdHtml(text) {
  let out = '';
  let list = false;
  let table = false;
  for (const raw of esc(text).split('\n')) {
    const l = raw.trimEnd();
    if (/^\|.*\|$/.test(l)) {
      if (/^\|[\s\-:|]+\|$/.test(l)) continue;
      if (!table) { out += '<table>'; table = true; }
      out += `<tr>${l.slice(1, -1).split('|').map((c) => `<td>${inline(c.trim())}</td>`).join('')}</tr>`;
      continue;
    }
    if (table) { out += '</table>'; table = false; }
    const item = l.match(/^\s*[-*] (.*)/);
    if (item) {
      if (!list) { out += '<ul>'; list = true; }
      out += `<li>${inline(item[1])}</li>`;
      continue;
    }
    if (list && /^\s+\S/.test(l)) { out = out.replace(/<\/li>$/, ` ${inline(l.trim())}</li>`); continue; }
    if (list) { out += '</ul>'; list = false; }
    const h = l.match(/^(#{1,4}) (.*)/);
    out += h ? `<h${h[1].length + 1}>${inline(h[2])}</h${h[1].length + 1}>` : l ? `<p>${inline(l)}</p>` : '';
  }
  return out + (list ? '</ul>' : '') + (table ? '</table>' : '');
}

// The controls in src/ that switch the browser's outline off and name no ring or border of their own for the focus, each
// drawn as plain HTML from its own JSX: the control, up to three boxes around it, and everything in them, with the real
// classes. Enough to see whether the focus shows, without mounting some thirty components.
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { parseAst } from 'vite';

const src = fileURLToPath(new URL('../src/', import.meta.url));

function walk(n, see, up = []) {
  if (Array.isArray(n)) for (const c of n) walk(c, see, up);
  if (!n || typeof n !== 'object' || Array.isArray(n)) return;
  if (n.type) see(n, up);
  const next = n.type ? [...up, n] : up;
  for (const k in n) if (k !== 'parent') walk(n[k], see, next);
}
const esc = (s) => s.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;');
const nameOf = (el) => el.openingElement.name.name ?? 'X.Y';
const host = (name) => /^[a-z]/.test(name ?? 'X');
const attrs = (open) => Object.fromEntries(open.attributes.filter((a) => a.type === 'JSXAttribute').map((a) => [a.name.name, a.value]));

/** `quiet`: the controls that switch their outline off and name nothing else, [{ at: 'Panel.tsx <div>', line, html: [every
 *  condition true, every condition false] }]. `mistaken`: every field that can have a mistake, whatever it names for the
 *  focus, drawn while it has one: its error style often replaces the focus style. */
export function controlsInSource() {
  const files = readdirSync(src, { recursive: true }).map((f) => f.replaceAll('\\', '/')).filter((f) => /\.tsx?$/.test(f) && !f.endsWith('.d.ts'));
  const parsed = files.map((f) => { const code = readFileSync(src + f, 'utf8'); return { f, code, ast: parseAst(code, { lang: f.endsWith('x') ? 'tsx' : 'ts' }) }; });
  const everywhere = new Map(), quiet = [], mistaken = [];
  for (const p of parsed) {
    p.names = new Map();
    walk(p.ast, (n, up) => {
      if (n.type !== 'VariableDeclarator' || n.id.type !== 'Identifier' || !n.init) return;
      p.names.set(n.id.name, [...(p.names.get(n.id.name) ?? []), n.init]);
      if (up.some((u) => u.type === 'ExportNamedDeclaration')) everywhere.set(n.id.name, n.init);
    });
  }
  /** What a class expression comes to. `no`: every condition in it is false. */
  const text = (p, n, no, depth = 0) => {
    if (!n || depth > 12) return '';
    const t = (x) => text(p, x, no, depth + 1);
    const named = (id) => { const all = p.names.get(id.name) ?? []; return all.filter((i) => i.start < id.start).at(-1) ?? all[0] ?? everywhere.get(id.name); };
    switch (n.type) {
      case 'Literal': return typeof n.value === 'string' ? n.value : '';
      case 'TemplateLiteral': return n.quasis.map((q, i) => q.value.cooked + (n.expressions[i] ? t(n.expressions[i]) : '')).join('');
      case 'ConditionalExpression': return t(no ? n.alternate : n.consequent);
      case 'LogicalExpression': return n.operator === '&&' ? (no ? '' : t(n.right)) : t(n.left) || t(n.right);
      case 'BinaryExpression': return n.operator === '+' ? t(n.left) + t(n.right) : '';
      case 'JSXExpressionContainer': case 'ParenthesizedExpression': case 'TSAsExpression': return t(n.expression);
      case 'CallExpression': return n.callee.type === 'MemberExpression' ? t(n.callee.object) : `${t(n.callee)} ${n.arguments.map(t).join(' ')}`;
      case 'ArrayExpression': return n.elements.map(t).join(' ');
      case 'ArrowFunctionExpression': return t(n.body);
      case 'ObjectExpression': return t(n.properties.at(no ? -1 : 0)?.value);
      case 'MemberExpression': return t(n.object);
      case 'Identifier': return t(named(n));
      default: return '';
    }
  };
  /** The JSX as HTML; the control itself gets data-hit. */
  const draw = (p, n, no, hit, wrong = false) => {
    const d = (x) => draw(p, x, no, hit, wrong), holds = (x) => { let yes = false; walk(x, (m) => { yes ||= m === hit; }); return yes; };
    if (Array.isArray(n)) return n.map(d).join('');
    switch (n?.type) {
      case 'JSXText': return esc(n.value.replace(/\s+/g, ' '));
      case 'Literal': return typeof n.value === 'string' ? esc(n.value) : '';
      case 'TemplateLiteral': case 'Identifier': case 'MemberExpression': return 'Text';
      case 'JSXExpressionContainer': case 'ParenthesizedExpression': return d(n.expression);
      case 'LogicalExpression': return d(n.right);
      case 'ConditionalExpression': return d(holds(n.consequent) || (!no && !holds(n.alternate)) ? n.consequent : n.alternate);
      case 'CallExpression': return n.arguments.map((a) => (a.type === 'ArrowFunctionExpression' ? d(a.body) : '')).join('');
      case 'BlockStatement': return d(n.body.filter((b) => b.type === 'ReturnStatement').map((b) => b.argument));
      case 'JSXFragment': return d(n.children);
      case 'JSXElement': {
        const tag = nameOf(n), a = attrs(n.openingElement), cls = esc(text(p, a.className, no));
        if (!host(tag)) return n.children.length ? d(n.children) : `<i class="${cls}" style="display:inline-block;width:14px;height:14px"></i>`; // an icon
        const kept = Object.keys(a).filter((k) => /^(data-.+|type|placeholder)$/.test(k)).map((k) => [k, text(p, a[k], no)]).filter(([k, v]) => v || a[k]?.type !== 'JSXExpressionContainer').map(([k, v]) => ` ${k}="${esc(v)}"`).join('');
        const open = `<${tag} class="${cls}"${kept}${n.openingElement === hit ? ` data-hit tabindex="0"${wrong ? ' aria-invalid="true"' : ''}` : ''}>`;
        return /^(input|img|br|hr)$/.test(tag) ? open : `${open}${d(n.children)}</${tag}>`;
      }
      default: return '';
    }
  };
  for (const p of parsed) if (p.f.endsWith('x')) walk(p.ast, (n, up) => {
    if (n.type !== 'JSXOpeningElement' || !host(n.name.name)) return;
    const tag = n.name.name, a = attrs(n), tab = a.tabIndex ? p.code.slice(a.tabIndex.start, a.tabIndex.end) : '';
    const arrows = /^(menuitem|option|tab|radio|treeitem|gridcell)/.test(text(p, a.role)); // Tab skips it, the arrow keys don't
    if (!arrows && (tab === '{-1}' || !(['a', 'button', 'input', 'select', 'textarea', 'summary'].includes(tag) || /\b0\b/.test(tab)))) return;
    const around = up.filter((u) => u.type === 'JSXElement'), boxes = around.slice(0, -1).filter((u) => host(nameOf(u))), top = boxes.slice(-3)[0] ?? around.at(-1);
    const at = `${p.f.replace('components/', '')} <${tag}>`, line = p.code.slice(0, n.start).split('\n').length;
    if (a['aria-invalid']) mistaken.push({ at, line, html: draw(p, top, false, n, true) });
    const classes = [false, true].map((no) => text(p, a.className, no)).join(' ').split(/\s+/);
    if (!classes.some((c) => /^(focus:|focus-visible:)?outline-none$/.test(c)) || classes.some((c) => /^focus(-visible)?:(ring|shadow|border|outline(?!-none|-offset))/.test(c))) return;
    quiet.push({ at, line, html: [false, true].map((no) => draw(p, top, no, n)) });
  });
  return { quiet, mistaken };
}

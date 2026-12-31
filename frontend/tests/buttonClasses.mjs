// The classes every button in the app can have, read from the source's syntax tree: what stands in className, with shared
// constants (their own file's or an imported one), ${…} parts, a ? b : c, lists over several lines and small helper
// functions followed to their strings. A button with a choice in it gives one entry per outcome.
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import * as ts from 'typescript/ast';
import { API } from 'typescript/sync';

const MOST = 512; // outcomes of one className; `cut` says where there were more
const uniq = (list) => [...new Set(list)];
const bare = (n) => { while (n && (ts.isParenthesizedExpression(n) || ts.isAsExpression(n) || ts.isSatisfiesExpression(n) || ts.isNonNullExpression(n))) n = n.expression; return n; };

/** Every element that can be pressed or hands a className on: { classes, file, line }, and the ones with too many outcomes. */
export function buttonClasses(root = fileURLToPath(new URL('../src/', import.meta.url))) {
  const api = new API({ cwd: fileURLToPath(new URL('..', import.meta.url)) });
  const mods = {}, out = [], cut = [];
  try {
    for (const file of readdirSync(root, { recursive: true }).map((f) => f.replaceAll('\\', '/')).filter((f) => /\.tsx?$/.test(f) && !f.endsWith('.d.ts')).sort()) {
      const tree = api.createSourceFile(root + file, readFileSync(root + file, 'utf8')).sourceFile;
      const m = (mods[file] = { tree, names: new Map(), imports: new Map(), tags: [] });
      const walk = (n) => {
        if (ts.isVariableDeclaration(n) && ts.isIdentifier(n.name) && n.initializer) m.names.set(n.name.text, [...(m.names.get(n.name.text) ?? []), n.initializer]);
        else if (ts.isImportDeclaration(n)) for (const e of n.importClause?.namedBindings?.elements ?? []) m.imports.set(e.name.text, [n.moduleSpecifier.text, (e.propertyName ?? e.name).text]);
        else if (ts.isJsxOpeningElement(n) || ts.isJsxSelfClosingElement(n)) m.tags.push(n);
        n.forEachChild(walk);
      };
      walk(tree);
    }
  } finally { api.close(); }

  /** What a name stands for: its values and the file they are in. */
  const lookup = (name, file, seen = 0) => {
    const m = mods[file];
    if (m.names.has(name)) return m.names.get(name).map((node) => ({ node, file }));
    const [from, there] = m.imports.get(name) ?? [];
    if (!from?.startsWith('.') || seen > 4) return [];
    const path = new URL(from, `file:///${file}`).pathname.slice(1), target = [`${path}.tsx`, `${path}.ts`, `${path}/index.tsx`, `${path}/index.ts`].find((p) => mods[p]);
    return target ? lookup(there, target, seen + 1) : [];
  };
  let spilled = false;
  const few = (list) => { const u = uniq(list); if (u.length > MOST) spilled = true; return u.slice(0, MOST); };
  const join = (a, b) => few(a.flatMap((x) => b.map((y) => x + y)));
  /** Every string an expression can be; '' where it can't be told. */
  const read = (node, file, depth = 0) => {
    const n = bare(node), go = (x) => read(x, file, depth + 1);
    if (!n || depth > 12) return [''];
    if (ts.isStringLiteral(n) || ts.isNoSubstitutionTemplateLiteral(n)) return [n.text];
    if (ts.isTemplateExpression(n)) return n.templateSpans.reduce((all, s) => join(join(all, go(s.expression)), [s.literal.text]), [n.head.text]);
    if (ts.isConditionalExpression(n)) return few([...go(n.whenTrue), ...go(n.whenFalse)]);
    if (ts.isBinaryExpression(n)) {
      const op = n.operatorToken.kind;
      if (op === ts.SyntaxKind.PlusToken) return join(go(n.left), go(n.right));
      return few([...(op === ts.SyntaxKind.AmpersandAmpersandToken ? [''] : go(n.left)), ...go(n.right)]);
    }
    if (ts.isArrayLiteralExpression(n)) return n.elements.reduce((all, e) => join(join(all, [' ']), go(e)), ['']);
    if (ts.isIdentifier(n)) return few(lookup(n.text, file).flatMap((v) => read(v.node, v.file, depth + 1)).concat(lookup(n.text, file).length ? [] : ['']));
    if (ts.isPropertyAccessExpression(n) || ts.isElementAccessExpression(n)) { // TONES[tone], TONE.bad
      const found = !ts.isIdentifier(n.expression) ? [] : lookup(n.expression.text, file).flatMap((v) => {
        const o = bare(v.node);
        const parts = o && ts.isObjectLiteralExpression(o) ? o.properties.filter((p) => ts.isPropertyAssignment(p) && (ts.isElementAccessExpression(n) || p.name.text === n.name.text)) : [];
        return parts.flatMap((p) => read(p.initializer, v.file, depth + 1));
      });
      return found.length ? few(found) : ['']; // [ … ].join(' ') is a call, below
    }
    if (ts.isCallExpression(n)) {
      const called = bare(n.expression);
      if (ts.isPropertyAccessExpression(called)) return go(called.expression); // [a, b].join(' '), text.trim()
      const makes = ts.isIdentifier(called) ? lookup(called.text, file).filter((v) => ts.isArrowFunction(bare(v.node)) && !ts.isBlock(bare(v.node).body)) : [];
      if (makes.length) return few(makes.flatMap((v) => read(bare(v.node).body, v.file, depth + 1)));
      return n.arguments.reduce((all, a) => join(join(all, [' ']), go(a)), ['']); // cx(a, b)
    }
    return [''];
  };
  for (const [file, m] of Object.entries(mods)) for (const tag of m.tags) {
    const props = Object.fromEntries(tag.attributes.properties.filter((a) => ts.isJsxAttribute(a)).map((a) => [a.name.text, a.initializer ?? null]));
    const name = tag.tagName.getText(m.tree);
    if (!props.className || !(/^(button|a|summary|label)$|^[A-Z]/.test(name) || 'onClick' in props)) continue;
    const at = { file, line: m.tree.getLineAndCharacterOfPosition(tag.getStart(m.tree)).line + 1 };
    spilled = false;
    for (const classes of uniq(read(ts.isJsxExpression(props.className) ? props.className.expression : props.className, file).map((c) => c.trim().split(/\s+/).join(' ')))) out.push({ classes, ...at });
    if (spilled) cut.push(`${at.file}:${at.line}`);
  }
  return { buttons: out, cut };
}

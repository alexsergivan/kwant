// structure-check-more-languages: kwant's own measuring script for Rust, Go, C#, C/C++, PHP and Ruby.
// It is part of the kwant binary (src/server/dev/structure/reader.rs) and runs in the same sandbox as Archify.
//
//   node <sandbox flags> measure.mjs <package folder> <job folder> <out folder>
//
// <job folder>/job.json is `[{lang, before, after}]`: file i's two versions are `<i>.before` and `<i>.after` in the
// same folder (each only when its flag is true). The answer is <out folder>/measured.json, one entry per file:
//
//   {before: V | null, after: V | null},  V = {lines, bad: [[from, to]], fns: [[name, from, to, branches, nesting, unsure]]}
//
// `bad` are the line ranges the parser couldn't read: a function with an error in it, or an error outside of every
// function. Such a function isn't measured. `unsure` marks a function of `after` whose old version may be one of those,
// or may be in `before` under another name (`doubt` below). kwant shows neither.
//
// Counted like Archify (extract/ts/functions.mjs), so the same thresholds mean the same thing:
// - branches: 1, +1 for each if (else-if too), loop, catch, conditional expression, case that isn't the default, and each
//   && and || (?? too, and the assigning forms) used as an operator. Rust's `?` and `let … else` and Ruby's `&.` aren't
//   counted: they guard a value or leave early.
// - nesting: the deepest stack of if, loop, switch, try and lock blocks. An else-if stays at its if's depth.
// - a named function inside another is measured on its own; a closure belongs to the function that holds it, and one
//   outside of every function is measured by itself.
// What a macro call holds (Rust's `select! { … }`) is text to the parser, so nothing in it counts.
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';

const set = (s) => new Set(s.split(' '));
const C_LOOPS = 'for_statement while_statement do_statement';
const LANGS = {
  rust: {
    fn: set('function_item'),
    anon: set('closure_expression'),
    owner: set('impl_item trait_item mod_item'),
    branch: set('if_expression while_expression loop_expression for_expression match_arm'),
    nest: set('if_expression while_expression loop_expression for_expression match_expression'),
    ops: set('&& ||'),
  },
  go: {
    fn: set('function_declaration method_declaration'),
    anon: set('func_literal'),
    owner: set(''),
    branch: set('if_statement for_statement expression_case type_case communication_case'),
    nest: set('if_statement for_statement expression_switch_statement type_switch_statement select_statement'),
    ops: set('&& ||'),
  },
  'c-sharp': {
    fn: set('method_declaration constructor_declaration destructor_declaration operator_declaration conversion_operator_declaration local_function_statement accessor_declaration'),
    anon: set('lambda_expression anonymous_method_expression arrow_expression_clause'),
    owner: set('class_declaration struct_declaration record_declaration interface_declaration property_declaration indexer_declaration event_declaration'),
    branch: set(`if_statement foreach_statement ${C_LOOPS} switch_section switch_expression_arm catch_clause conditional_expression`),
    nest: set(`if_statement foreach_statement ${C_LOOPS} switch_statement switch_expression try_statement lock_statement using_statement`),
    ops: set('&& || ?? ??='),
  },
  cpp: {
    fn: set('function_definition'),
    anon: set('lambda_expression'),
    owner: set('class_specifier struct_specifier union_specifier'),
    branch: set(`if_statement for_range_loop ${C_LOOPS} case_statement catch_clause conditional_expression`),
    nest: set(`if_statement for_range_loop ${C_LOOPS} switch_statement try_statement`),
    ops: set('&& || and or'),
  },
  php: {
    fn: set('function_definition method_declaration'),
    anon: set('anonymous_function arrow_function'),
    owner: set('class_declaration trait_declaration interface_declaration enum_declaration'),
    branch: set(`if_statement else_if_clause foreach_statement ${C_LOOPS} case_statement match_conditional_expression catch_clause conditional_expression`),
    nest: set(`if_statement foreach_statement ${C_LOOPS} switch_statement match_expression try_statement`),
    ops: set('&& || and or ?? ??='),
  },
  ruby: {
    fn: set('method singleton_method'),
    anon: set('block do_block lambda'),
    owner: set('class module'),
    branch: set('if elsif unless if_modifier unless_modifier while until while_modifier until_modifier for when in_clause rescue rescue_modifier conditional'),
    nest: set('if unless while until for case case_match begin'),
    ops: set('&& || and or &&= ||='),
  },
};
/** What an operator token's parent must be: `&&` is also a reference or a pattern, and `||` a closure without arguments. */
const OPERATIONS = set('binary_expression binary let_chain assignment_expression augmented_assignment_expression operator_assignment');
/** A recovered parse can take `else if (x) {` for a function called `if`. */
const KEYWORDS = set('if else for while do switch case catch return sizeof');
/** Rust items that are only there for tests: `#[cfg(test)]`, `#[cfg(all(test, …))]`, `#[test]`, `#[tokio::test]`. */
const RUST_TEST = /^#!?\[\s*(cfg\s*\(\s*(all\s*\(\s*)?test\s*[,)]|([\w]+\s*::\s*)*test\s*[\](])/;

const plain = (s) => (/<[^<>]*>/.test(s) ? plain(s.replace(/<[^<>]*>/g, '')) : s);
const clean = (s) => plain(s).replace(/::|\\/g, '.').replace(/\s+/g, '').replace(/^\.+/, '').slice(0, 200);

/** What a C or C++ declarator declares, one step in: `*f(int)` to `f(int)` to `f`. */
function declared(d) {
  return d.childForFieldName('declarator') || (/^(reference|parenthesized|attributed)_declarator$/.test(d.type) ? d.namedChildren.find((c) => c && /declarator$|identifier$|_name$/.test(c.type)) : null) || null;
}

/** The name a function (or the type around it) goes by. */
function nameOf(lang, n) {
  if (lang === 'cpp' && n.type === 'function_definition') {
    let d = n.childForFieldName('declarator');
    for (let next = d; next; next = declared(d)) d = next;
    return d ? clean(d.text) : '';
  }
  if (n.type === 'impl_item') return clean(n.childForFieldName('type')?.text || '');
  if (n.type === 'indexer_declaration') return 'this';
  let name = clean(n.childForFieldName('name')?.text || (n.type === 'operator_declaration' ? `operator${n.childForFieldName('operator')?.text || ''}` : ''));
  if (n.type === 'destructor_declaration') name = `~${name}`;
  if (lang === 'go' && n.type === 'method_declaration') {
    const receiver = n.childForFieldName('receiver')?.text.match(/([\p{L}\p{N}_]+)\s*(?:\[[^\]]*\]\s*)?,?\s*\)$/u)?.[1];
    if (receiver) name = `${receiver}.${name}`;
  }
  return name;
}

/** The variable a closure outside of every function is kept in, if any. */
function boundName(n) {
  for (let p = n.parent, i = 0; p && i < 3; p = p.parent, i += 1) {
    if (/^(var_spec|const_item|static_item|variable_declarator|init_declarator)$/.test(p.type)) return clean((p.childForFieldName('name') || p.childForFieldName('declarator'))?.text || '');
    if (!/^(expression_list|variable_declaration)$/.test(p.type)) break;
  }
  return '';
}

function hasBody(lang, n) {
  if (lang === 'ruby') return true;
  if (lang === 'cpp') {
    // `SOME_MACRO_BEGIN namespace x { … }` reads as a function too, but nothing in it declares one
    let d = n.childForFieldName('declarator');
    while (d && d.type !== 'function_declarator' && d.type !== 'operator_cast') d = declared(d);
    if (!d) return false;
  }
  const body = n.childForFieldName('body');
  if (body) return true;
  // C++'s `= default` and `= delete`, and a declaration, have none; a constructor's try block is a child
  return lang === 'cpp' && n.namedChildren.some((c) => c?.type === 'constructor_try_statement');
}

/** Whether a case arm is the default one. */
function isDefault(n) {
  const first = n.type === 'match_arm' ? n.childForFieldName('pattern') : n.child(0);
  if (!first) return false;
  if (n.type === 'match_arm') return first.text === '_';
  return first.type === 'default' || (n.type === 'switch_expression_arm' && first.type === 'discard' && n.child(1)?.type !== 'when_clause');
}

function lineCount(text) {
  if (!text.length) return 0;
  return text.split(/\r\n|\n|\r/).length - (/[\n\r]$/.test(text) ? 1 : 0);
}

function measure(parser, lang, text) {
  const L = LANGS[lang];
  const tree = parser.parse(text);
  if (!tree) throw new Error('no tree');
  // `cut`: the names of the functions with an error in them, for `doubt`
  const out = { lines: lineCount(text), bad: [], cut: new Set(), fns: [] };
  const from = (n) => n.startPosition.row + 1;
  const to = (n) => n.endPosition.row + 1;
  const broken = tree.rootNode.hasError;
  // [node, its parent's type, the function it is in, depth there, the names around it]
  const todo = [[tree.rootNode, '', null, 0, '']];
  while (todo.length) {
    let [n, parent, fn, depth, prefix] = todo.pop();
    const type = n.type;
    if (!n.isNamed) {
      if (n.isMissing && !fn) out.bad.push([from(n), to(n)]);
      if (fn && L.ops.has(type) && OPERATIONS.has(parent)) fn.branches += 1;
      continue;
    }
    if (broken && !fn && (n.isError || n.isMissing)) out.bad.push([from(n), to(n)]);
    const named = L.fn.has(type);
    if ((named && hasBody(lang, n)) || (!fn && L.anon.has(type))) {
      const own = named ? nameOf(lang, n) || (type === 'accessor_declaration' ? n.children.find((c) => c && /^(get|set|init|add|remove)$/.test(c.type))?.type || '' : '') : type === 'arrow_expression_clause' ? '' : boundName(n) || '<anonymous>';
      const name = own ? prefix + own : prefix.replace(/\.$/, '') || '<anonymous>';
      fn = { name, bare: own.split('.').pop(), from: from(n), to: to(n), branches: 1, nesting: 0, bad: broken && (n.hasError || KEYWORDS.has(own)) };
      if (fn.bad) {
        out.bad.push([fn.from, fn.to]);
        out.cut.add(fn.bare);
      } else out.fns.push(fn);
      depth = 0;
      prefix = `${name}.<locals>.`;
    } else if (L.owner.has(type)) {
      const name = nameOf(lang, n);
      if (name) prefix += `${name}.`;
    } else if (fn) {
      if (L.branch.has(type) && !(type.includes('arm') || type.includes('case') || type === 'switch_section' ? isDefault(n) : false)) fn.branches += 1;
      if (L.nest.has(type)) {
        const elseIf = /^if_/.test(type) && (parent === 'else_clause' || parent === 'else if');
        if (!elseIf) depth += 1;
        fn.nesting = Math.max(fn.nesting, depth);
      }
    }
    // Go and C# keep an else-if in the outer if's `alternative`, with no clause in between
    const next = type === 'if_statement' ? n.childForFieldName('alternative')?.id : null;
    // `#if A && B` is the preprocessor's branch, not the function's
    const condition = lang === 'cpp' && /^preproc_(if|elif)$/.test(type) ? n.childForFieldName('condition')?.id : null;
    let test = false;
    const children = [];
    for (const c of n.children) {
      if (!c || (condition !== null && c.id === condition)) continue;
      if (lang === 'rust' && c.isNamed) {
        if (c.type === 'attribute_item') {
          test ||= RUST_TEST.test(c.text);
          continue;
        }
        if (c.type === 'inner_attribute_item' && type === 'source_file' && RUST_TEST.test(c.text)) {
          tree.delete();
          return { lines: out.lines, bad: [], cut: new Set(), fns: [] };
        }
        if (!/_comment$/.test(c.type)) {
          const skip = test || (c.type === 'mod_item' && /^tests?$/.test(c.childForFieldName('name')?.text || ''));
          test = false;
          if (skip) continue;
        }
      }
      children.push([c, next !== null && c.id === next && c.type === 'if_statement' ? 'else if' : type, fn, depth, prefix]);
    }
    for (let i = children.length - 1; i >= 0; i -= 1) todo.push(children[i]);
  }
  tree.delete();
  return out;
}

/** Tells for a function of `b` whether nobody knows how it was in `a`, the version before (its text is `before`). */
function doubt(a, b, before) {
  if (!a || !(a.bad.length || b.bad.length)) return () => false;
  const count = (v, name) => v.fns.reduce((n, y) => n + (y.name === name ? 1 : 0), 0);
  const lines = before.split(/\r\n|\n|\r/);
  const lost = a.bad.map(([from, to]) => lines.slice(from - 1, to).join('\n')).join('\n');
  const named = (x) => Boolean(x.bare) && x.bare !== '<anonymous>';
  // Only these signs may have a backslash with the `u` flag: `\=` or `\~` (`operator=`, `~Shop`, `save!`) throws
  // RED PROOF, never merge: a backslash before every sign
  const plain = (name) => name.replace(/[^\p{L}\p{N}_]/gu, '\\$&');
  const inside = (x, text) => new RegExp(`(?<![\\p{L}\\p{N}_])${plain(x.bare)}(?![\\p{L}\\p{N}_])`, 'u').test(text);
  return (x) => {
    const was = count(a, x.name);
    if (!was) {
      // Its old version had an error, or an error around it (an `#if` in the class line) changed the name it goes by
      return (a.bad.length > 0 && (!named(x) || inside(x, before))) || (b.bad.length > 0 && a.fns.some((y) => y.bare === x.bare));
    }
    // An overload: the name was read, but one of its functions wasn't, and this may be that one
    return a.bad.length > 0 && (!named(x) || inside(x, lost)) && (count(b, x.name) > was || a.cut.has(x.bare) || b.cut.has(x.bare));
  };
}

const [pkg, job, outDir] = process.argv.slice(2);
const wasm = path.join(pkg, 'package', 'wasm');
const TS = createRequire(import.meta.url)(path.join(wasm, 'tree-sitter.js'));
await TS.Parser.init({ wasmBinary: fs.readFileSync(path.join(wasm, 'tree-sitter.wasm')) });
const files = JSON.parse(fs.readFileSync(path.join(job, 'job.json'), 'utf8'));
const answer = files.map(() => ({ before: null, after: null }));
// One language at a time, so only the grammars this push needs are ever loaded
for (const lang of Object.keys(LANGS)) {
  const mine = files.map((f, i) => ({ ...f, i })).filter((f) => f.lang === lang);
  if (!mine.length) continue;
  const parser = new TS.Parser();
  parser.setLanguage(await TS.Language.load(fs.readFileSync(path.join(wasm, `tree-sitter-${lang}.wasm`))));
  for (const f of mine) {
    const text = (side) => (f[side] ? fs.readFileSync(path.join(job, `${f.i}.${side}`), 'utf8') : null);
    const [before, after] = [text('before'), text('after')];
    const [a, b] = [before, after].map((t) => (t === null ? null : measure(parser, lang, t)));
    // RED PROOF, never merge: only a name that wasn't read at all is in doubt
    const known = new Set(a?.fns.map((x) => x.name));
    const unsure = (x) => Boolean(a?.bad.length) && !known.has(x.name) && doubt(a, b, before)(x);
    const row = (x, unsure) => [x.name, x.from, x.to, x.branches, x.nesting, unsure];
    const pack = (v, asked) => v && { lines: v.lines, bad: v.bad, fns: v.fns.map((x) => row(x, asked(x))) };
    answer[f.i] = { before: pack(a, () => false), after: pack(b, unsure) };
  }
  parser.delete();
}
fs.writeFileSync(path.join(outDir, 'measured.json'), JSON.stringify(answer));

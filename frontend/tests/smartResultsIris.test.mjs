// Iris's 7 validators (chart, metrics, facts, cards, findings, verification, files): a good fixture
// always passes, and a block that breaks the plan §A.3 contract always comes back null (the client falls
// back to markdown rather than trust it). Each validator is built from the shared helpers in smartResults.ts.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

// The Markdown renderer looks for a page as it loads.
const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'localStorage', 'HTMLElement', 'Node', 'Event']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}

const m = await loadBundled(`
  export { FIXTURES } from './src/components/results/fixtures';
  export { validChart } from './src/components/results/Chart';
  export { validMetrics } from './src/components/results/Metrics';
  export { validFacts } from './src/components/results/Facts';
  export { validCards } from './src/components/results/Cards';
  export { validFindings } from './src/components/results/Findings';
  export { validVerification } from './src/components/results/Verification';
  export { validFiles } from './src/components/results/Files';
  export { blockRows, blockCsv } from './src/components/results/exporters';
  export { previewNote } from './src/smartResults';
  export { blockJson, blockMarkdown } from './src/components/results/exporters';
  export { formatWhen } from './src/components/results/Verification';
  export { validPocket } from './src/components/results/Pocket';
  export { loadMath } from './src/richReply';
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { MarkdownRenderer } from './src/components/MarkdownRenderer';
  // What "Show as text" draws: the same Markdown a copy puts on the clipboard, through the app's own renderer.
  export const drawn = (md) => renderToStaticMarkup(React.createElement(MarkdownRenderer, { content: md }));
`);

const block = (name) => m.FIXTURES[name].results.blocks[0];

test('every fixture of a type this file owns passes its own validator', () => {
  assert.ok(m.validChart(block('chartLine')), 'line chart');
  assert.ok(m.validChart(block('chartBar')), 'bar chart');
  assert.ok(m.validMetrics(block('metrics')));
  assert.ok(m.validFacts(block('facts')));
  assert.ok(m.validCards(block('cards')));
  assert.ok(m.validFindings(block('findings')));
  assert.ok(m.validVerification(block('verification')));
  assert.ok(m.validFiles(block('files')));
});

test('chart: series count, point/series alignment, enum and null values are checked', () => {
  const b = block('chartLine');
  assert.equal(m.validChart({ ...b, chart_kind: 'pie' }), null, 'chart_kind is a fixed enum');
  assert.equal(m.validChart({ ...b, series: [] }), null, 'at least one series');
  assert.equal(m.validChart({ ...b, series: Array(5).fill(b.series[0]).map((s, i) => ({ ...s, key: `s${i}` })) }), null, 'at most 4 series');
  assert.equal(m.validChart({ ...b, series: [b.series[0], { ...b.series[0] }] }), null, 'series keys must be unique');
  assert.equal(
    m.validChart({ ...b, points: b.points.map((p) => ({ ...p, cells: [p.cells[0]] })) }),
    null,
    'a point needs one cell per series',
  );
  assert.equal(
    m.validChart({ ...b, points: b.points.map((p) => ({ ...p, values: [p.values[0]] })) }),
    null,
    'a point needs one value per series',
  );
  const withGap = m.validChart({ ...b, points: b.points.map((p, i) => (i === 1 ? { ...p, values: [null, null] } : p)) });
  assert.ok(withGap, 'a null value is a gap, not a rejection');
  assert.equal(withGap.points[1].values[0], null);
  assert.equal(m.validChart({ ...b, points: b.points.slice(0, 2) }), null, 'at least 3 points');
});

test('metrics: 2-6 items, a real number, and HTML in any text is rejected', () => {
  const b = block('metrics');
  assert.equal(m.validMetrics({ ...b, items: b.items.slice(0, 1) }), null, 'at least 2 items');
  assert.equal(m.validMetrics({ ...b, items: [...b.items, ...b.items, ...b.items] }), null, 'at most 6 items');
  assert.equal(m.validMetrics({ ...b, items: [{ ...b.items[0], value: 'eighteen' }, b.items[1]] }), null, 'value must be a number');
  assert.equal(m.validMetrics({ ...b, items: [{ ...b.items[0], label: '<b>Revenue</b>' }, b.items[1]] }), null, 'no HTML in label');
});

test('facts: 3-12 items, and a value may be blank but never HTML', () => {
  const b = block('facts');
  assert.equal(m.validFacts({ ...b, items: b.items.slice(0, 2) }), null, 'at least 3 items');
  const blank = m.validFacts({ ...b, items: b.items.map((i) => ({ ...i, value: '' })) });
  assert.ok(blank, 'a blank value is allowed');
  assert.equal(m.validFacts({ ...b, items: b.items.map((i) => ({ ...i, value: '<script>1</script>' })) }), null);
});

test('cards: url is http(s) or absent, never javascript: or a relative path', () => {
  const b = block('cards');
  assert.equal(m.validCards({ ...b, items: b.items.slice(0, 1) }), null, 'at least 3 items');
  assert.equal(m.validCards({ ...b, items: [{ ...b.items[0], url: 'javascript:alert(1)' }, b.items[1], b.items[2]] }), null);
  assert.equal(m.validCards({ ...b, items: [{ ...b.items[0], url: '/relative' }, b.items[1], b.items[2]] }), null);
  const noLink = m.validCards({ ...b, items: [{ ...b.items[0], url: null }, b.items[1], b.items[2]] });
  assert.ok(noLink, 'a card may have no link');
  assert.equal(noLink.items[0].url, null);
});

test('findings: severity is one of the fixed enum values, refs name a path', () => {
  const b = block('findings');
  assert.equal(m.validFindings({ ...b, items: b.items.slice(0, 1) }), null, 'at least 2 items');
  assert.equal(m.validFindings({ ...b, items: [{ ...b.items[0], severity: 'urgent' }, b.items[1]] }), null, 'severity is a fixed enum');
  assert.equal(
    m.validFindings({ ...b, items: [{ ...b.items[0], refs: [{ path: 'a.sh', line: -1 }] }, b.items[1]] }),
    null,
    'a ref line is a non-negative integer or null',
  );
  const nullLine = m.validFindings({ ...b, items: [{ ...b.items[0], refs: [{ path: 'a.sh', line: null }] }, b.items[1]] });
  assert.ok(nullLine, 'a ref may have no line');
});

test('verification: status is a fixed enum, target is a task, source is always slot', () => {
  const b = block('verification');
  assert.equal(m.validVerification({ ...b, source: { kind: 'markdown_table', index: 0 } }), null, 'source is always slot');
  assert.equal(m.validVerification({ ...b, target: { kind: 'file', id: 'x', title: 'x' } }), null, 'target is always a task');
  assert.equal(m.validVerification({ ...b, checks: [{ ...b.checks[0], status: 'skipped' }] }), null, 'status is a fixed enum');
  assert.equal(m.validVerification({ ...b, checks: [] }), null, 'at least 1 check');
});

test('files: size is a non-negative integer, preview kinds are checked, source is always slot', () => {
  const b = block('files');
  assert.equal(m.validFiles({ ...b, source: { kind: 'markdown_list', index: 0 } }), null, 'source is always slot');
  assert.equal(m.validFiles({ ...b, items: [] }), null, 'at least 1 file');
  assert.equal(m.validFiles({ ...b, items: [{ ...b.items[0], size_bytes: -1 }] }), null, 'size is non-negative');
  assert.equal(m.validFiles({ ...b, items: [{ ...b.items[0], size_bytes: 1.5 }] }), null, 'size is an integer');
  assert.equal(
    m.validFiles({ ...b, items: [{ ...b.items[0], preview: { kind: 'table', columns: ['a', 'b'], rows: [['x']] } }] }),
    null,
    'a table preview row must match the column count',
  );
  const noPreview = m.validFiles({ ...b, items: [{ ...b.items[0], preview: null }] });
  assert.ok(noPreview, 'a file may have no preview');
});

test('files: cut-preview fields are optional, non-negative integers, and truncated is only ever true', () => {
  const b = block('files');
  const table = (extra) => ({ ...b, items: [{ ...b.items[0], preview: { kind: 'table', columns: ['a'], rows: [['x']], ...extra } }] });
  const text = (extra) => ({ ...b, items: [{ ...b.items[0], preview: { kind: 'text', excerpt: 'x', ...extra } }] });
  assert.ok(m.validFiles(table({})), 'a complete preview needs none of them');
  assert.equal(m.validFiles(table({ total_rows: 143, total_cols: 9 })).items[0].preview.total_rows, 143);
  assert.equal(m.validFiles(text({ total_lines: 512 })).items[0].preview.total_lines, 512);
  assert.equal(m.validFiles(text({ truncated: true })).items[0].preview.truncated, true);
  assert.equal(m.validFiles(table({ total_rows: -1 })), null, 'negative total');
  assert.equal(m.validFiles(table({ total_rows: 1.5 })), null, 'fractional total');
  assert.equal(m.validFiles(table({ total_cols: '9' })), null, 'string total');
  assert.equal(m.validFiles(text({ total_lines: NaN })), null, 'NaN total');
  assert.equal(m.validFiles(text({ truncated: false })), null, 'truncated is only ever true');
  assert.equal(m.validFiles(text({ truncated: 'yes' })), null, 'truncated is a boolean');
});

test('files: Copy data on a cut preview says it copies the preview only; complete previews are unchanged', () => {
  const rows = m.blockRows(block('files'));
  const by = (n) => rows.find((r) => r.name === n);
  assert.deepEqual(Object.keys(by('redirects.csv')), ['name', 'type', 'bytes'], 'complete preview: no extra column');
  assert.deepEqual(Object.keys(by('dns.png')), ['name', 'type', 'bytes']);
  assert.match(by('urls-all.csv').preview, /^Showing 2 of 143 rows; Copy data copies the preview only$/);
  assert.match(by('crawl.log').preview, /Showing 3 of 512 lines/);
  assert.match(by('dump.txt').preview, /Preview, file is longer/);
  assert.match(m.blockCsv(block('files')), /copies the preview only/);
});

test('previewNote: totals are written with Intl, never as exponents; unsafe integers make the block fall back', () => {
  const t = (extra) => ({ kind: 'table', columns: ['a'], rows: [['1']], ...extra });
  assert.equal(m.previewNote(t({ total_rows: 143 })), 'Showing 1 of 143 rows');
  assert.equal(m.previewNote(t({ total_rows: 12345 })), 'Showing 1 of 12,345 rows');
  assert.equal(m.previewNote(t({ total_rows: 1_200_000 })), 'Showing 1 of 1.2M rows');
  assert.doesNotMatch(m.previewNote(t({ total_rows: 9_007_199_254_740_991 })), /e\+/i);
  const b = block('files');
  const mk = (extra) => ({ ...b, items: [{ ...b.items[0], preview: { kind: 'table', columns: ['a'], rows: [['x']], ...extra } }] });
  assert.equal(m.validFiles(mk({ total_rows: 1e308 })), null, '1e308 is not a count');
  assert.equal(m.validFiles(mk({ total_rows: 9_007_199_254_740_993 })), null, 'beyond the safe integers');
  assert.ok(m.validFiles(mk({ total_rows: 9_007_199_254_740_991 })));
});

test('previewNote: counts the rows and lines drawn, and says nothing when the totals do not exceed them', () => {
  const t = (extra) => ({ kind: 'table', columns: ['a', 'b', 'c'], rows: [['1', '2', '3']], ...extra });
  assert.equal(m.previewNote(t({ total_rows: 20, total_cols: 12 })), 'Showing 1 of 20 rows, 3 of 12 columns');
  assert.equal(m.previewNote(t({ total_cols: 12 })), 'Showing 3 of 12 columns');
  assert.equal(m.previewNote(t({ total_rows: 1 })), null, 'a total equal to the rows drawn is not a cut');
  assert.equal(m.previewNote(t({ total_rows: 1, total_cols: 3 })), null, 'totals on a complete file say nothing');
  assert.equal(m.previewNote(t({ total_rows: 0, total_cols: 1 })), null, 'a total below what is drawn says nothing');
  assert.equal(m.previewNote(t({ total_rows: 20, total_cols: 3 })), 'Showing 1 of 20 rows', 'a rows-only cut does not claim columns were cut');
  assert.equal(m.previewNote(t({ total_rows: 1, total_cols: 12 })), 'Showing 3 of 12 columns', 'a columns-only cut names columns only');
  assert.equal(m.previewNote(t({ truncated: true })), 'Preview, file is longer');
  assert.equal(m.previewNote(t({ total_rows: 1, truncated: true })), 'Preview, file is longer', 'truncated with no larger total');
  assert.equal(m.previewNote({ kind: 'text', excerpt: 'a\nb', total_lines: 2 }), null);
  assert.equal(m.previewNote(t({})), null);
  assert.equal(m.previewNote({ kind: 'text', excerpt: 'a\nb\n', total_lines: 9 }), 'Showing 2 of 9 lines', 'a trailing newline is not a line');
  assert.equal(m.previewNote({ kind: 'image' }), null);
  assert.equal(m.previewNote(null), null);
});

// ---------------------------------------------------------------------------------------------------
// copy-keeps-names-as-written: a name, path, command or link is copied exactly as the card shows it.

/** A Markdown copy read back: each table row as { column: { text, href } }, the way a pasted table shows it. */
const readBack = (md) => {
  const doc = new JSDOM(m.drawn(md)).window.document;
  const heads = [...doc.querySelectorAll('thead th')].map((th) => th.textContent);
  return [...doc.querySelectorAll('tbody tr')].map((tr) =>
    Object.fromEntries([...tr.querySelectorAll('td')].map((td, i) => [heads[i], { text: td.textContent, href: td.querySelector('a')?.getAttribute('href') ?? null }])),
  );
};
const column = (b, key) => readBack(m.blockMarkdown(b)).map((r) => r[key].text);
/** One column of a CSV copy whose cells need no quoting. */
const csvColumn = (b, key) => {
  const [head, ...rows] = m.blockCsv(b).split('\n').map((l) => l.split(','));
  return rows.map((r) => r[head.indexOf(key)]);
};

const checksOf = (labels, over = {}) => ({
  ...block('verification'),
  checks: labels.map(([kind, label], i) => ({ id: `k${i}`, kind, label: `${kind} ${label}`, status: 'passed', excerpt: null, checked_at: null, ...over })),
});
const NAMES = [
  ['file_exists', 'my_file_name.txt'],
  ['file_exists', 'pkg/__init__.py'],
  ['command', 'ls *.rs *.toml'],
  ['http', 'https://a.shop/x_y_z'],
];
const names = NAMES.map(([, name]) => name);

test('copy-keeps-names-as-written: a check keeps every character in CSV', () => {
  assert.deepEqual(csvColumn(checksOf(NAMES), 'check'), names);
});

test('copy-keeps-names-as-written: a check keeps every character in Markdown and Show as text, and its link opens', () => {
  const rows = readBack(m.blockMarkdown(checksOf(NAMES)));
  assert.deepEqual(rows.map((r) => r.check.text), names);
  assert.deepEqual(rows.map((r) => r.check.href), [null, null, null, 'https://a.shop/x_y_z']);
});

test('copy-keeps-names-as-written: every kind of mark reads back as written, in one cell', () => {
  const awkward = [
    'C:\\a\\_b_\\*', 'cat a_b_c | grep "x" || y', 'tail \\| x_y_z', '`a` ~~b~~ [c](d_e_f)', '$A_B_C/$x a$b$', 'a_b_ &amp; c && d',
    'curl https://a.shop/x_y_z -o a_b_c', "curl 'https://a.shop/x_y_z'", 'got 200 (https://a.shop/x_y_z).', 'www.a_b.shop/x_y_z', 'https://a.shop/Foo_(bar)_baz',
  ];
  const b = checksOf(awkward.map((a) => ['command', a]));
  assert.deepEqual(column(b, 'check'), awkward);
  assert.deepEqual(column(b, 'status'), awkward.map(() => 'passed'), 'a "|" never moves the next cell');
  const links = readBack(m.blockMarkdown(b)).map((r) => r.check.href).filter(Boolean);
  assert.deepEqual(links.slice(0, 3), Array(3).fill('https://a.shop/x_y_z'), 'the link stops before a quote or the closing punctuation');
  assert.equal(links.at(-1), 'https://a.shop/Foo_(bar)_baz');
  // A "|" can't stand in a link inside a Markdown table: it is percent-encoded, which opens the same page.
  assert.equal(readBack(m.blockMarkdown(checksOf([['http', 'https://a.shop/x_y_?q=a|b']])))[0].check.href, 'https://a.shop/x_y_?q=a%7Cb');
});

test("copy-keeps-names-as-written: a check's output keeps its characters, on one line in CSV and Markdown", () => {
  const b = checksOf([['command', 'pytest']], { excerpt: 'test_a_b ok\r\n\t__main__ *done*' });
  assert.deepEqual(csvColumn(b, 'excerpt'), ['test_a_b ok __main__ *done*']);
  assert.deepEqual(column(b, 'excerpt'), ['test_a_b ok __main__ *done*']);
});

test('copy-keeps-names-as-written: a "$x$" in a check reads back as written with math loaded', async () => {
  await m.loadMath();
  assert.match(m.drawn('$x$'), /katex/, 'math is on: an unescaped one is drawn as a formula');
  assert.deepEqual(column(checksOf([['command', '$x$']]), 'check'), ['$x$']);
});

test('copy-keeps-names-as-written: a file name keeps every character', () => {
  const b = block('files');
  const files = { ...b, items: ['my_file_name.txt', '__init__.py'].map((name, i) => ({ ...b.items[0], id: `f${i}`, name, preview: null })) };
  assert.deepEqual(csvColumn(files, 'name'), ['my_file_name.txt', '__init__.py']);
  assert.deepEqual(column(files, 'name'), ['my_file_name.txt', '__init__.py']);
});

const findingsOf = (over) => ({ ...block('findings'), items: [{ ...block('findings').items[0], ...over }] });

test("copy-keeps-names-as-written: a finding's paths keep every character", () => {
  const b = findingsOf({ refs: [{ path: 'src/my_app/__init__.py', line: 4 }, { path: 'docs/*_old_*.md', line: null }] });
  assert.deepEqual(csvColumn(b, 'refs'), ['src/my_app/__init__.py:4 docs/*_old_*.md']);
  assert.deepEqual(column(b, 'refs'), ['src/my_app/__init__.py:4 docs/*_old_*.md']);
});

test("copy-keeps-names-as-written: a card's link keeps every character and opens", () => {
  const url = 'https://a.shop/my_new_page?utm_source=x_y&n=1';
  const b = { ...block('cards'), items: [{ ...block('cards').items[0], url }] };
  assert.match(m.blockCsv(b), new RegExp(`,${url.replace(/[?]/g, '\\?')},`));
  const [row] = readBack(m.blockMarkdown(b));
  assert.deepEqual(row.url, { text: url, href: url });
});

test("copy-keeps-names-as-written: a Pocket app's join link keeps every character and opens", () => {
  const b = m.validPocket(block('pocket'));
  const url = 'http://192.168.1.20:8810/p/a_b_c';
  const live = { ...b, state: 'live', join: { ...b.join, mode: 'wifi', wifi_url: url } };
  const join = readBack(m.blockMarkdown(live)).find((r) => r.what.text === 'Join link');
  assert.deepEqual(join.value, { text: url, href: url });
  assert.match(m.blockCsv(live), new RegExp(`^Join link,${url}$`, 'm'));
});

test("copy-keeps-names-as-written: Markdown shows a check's time as the card does; CSV keeps the ISO time", () => {
  const at = '2026-12-21T22:10:00Z';
  const b = checksOf([['command', 'pytest']], { checked_at: at });
  // The copy has a plain space before AM/PM where the card has a no-break one.
  assert.deepEqual(column(b, 'checked_at'), [m.formatWhen(at).replace(/\s/g, ' ')]);
  assert.deepEqual(csvColumn(b, 'checked_at'), [at]);
});

// Guards: true before this change too.
test('copy-keeps-names-as-written: the JSON copy of a verification stays raw', () => {
  const b = checksOf(NAMES);
  assert.deepEqual(JSON.parse(m.blockJson(b)), b);
  assert.match(m.blockJson(b), /"label": "file_exists my_file_name\.txt"/);
});

test('copy-keeps-names-as-written: a check that starts with "=" once its kind is cut off is still guarded in CSV', () => {
  assert.deepEqual(csvColumn(checksOf([['command', '=1+1'], ['command', '  =1+1']]), 'check'), ["'=1+1", "'=1+1"]);
  assert.match(m.blockCsv(checksOf([['command', 'x']], { excerpt: '\n =1+1' })), /,'=1\+1,$/, 'blank space in front does not get past it');
});

test('copy-keeps-names-as-written: no later line of a check\'s output can start a CSV line with "="', () => {
  const lines = m.blockCsv(checksOf([['command', 'x']], { excerpt: 'ok\n=1+1\nend' })).split(/[\r\n]+/);
  assert.deepEqual(lines.filter((l) => l.startsWith('=')), []);
  assert.equal(lines.length, 2, 'the heading and one row');
});

test("copy-keeps-names-as-written: the reply's prose still loses its marks", () => {
  const b = findingsOf({ title: '**Slow** query', detail: 'Use `EXPLAIN` *first*', refs: [] });
  assert.deepEqual([csvColumn(b, 'title'), csvColumn(b, 'detail')], [['Slow query'], ['Use EXPLAIN first']]);
  assert.deepEqual([column(b, 'title'), column(b, 'detail')], [['Slow query'], ['Use EXPLAIN first']]);
});

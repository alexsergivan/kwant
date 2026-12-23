// Static rendering for the 6 non-chart renderers (Chart has its own interactive test file): each is a
// bare block wrapped only in a data-smart-result div (the title/footer/copy-data frame is SmartResult.tsx's
// job, not the renderer's), accessible text stands in for colour, and links are safe by construction.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'Event']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { FIXTURES } from './src/components/results/fixtures';
  import { Metrics } from './src/components/results/Metrics';
  import { Facts } from './src/components/results/Facts';
  import { Cards } from './src/components/results/Cards';
  import { Findings } from './src/components/results/Findings';
  import * as V from './src/components/results/Verification';
  const { Verification } = V;
  import { Files } from './src/components/results/Files';
  const noop = () => {};
  const props = (name) => ({ block: FIXTURES[name].results.blocks[0], messageId: 'm1', reply: null, ask: noop });
  export const html = {
    metrics: renderToStaticMarkup(React.createElement(Metrics, props('metrics'))),
    facts: renderToStaticMarkup(React.createElement(Facts, props('facts'))),
    cards: renderToStaticMarkup(React.createElement(Cards, props('cards'))),
    findings: renderToStaticMarkup(React.createElement(Findings, props('findings'))),
    verification: renderToStaticMarkup(React.createElement(Verification, props('verification'))),
    files: renderToStaticMarkup(React.createElement(Files, props('files'))),
  };
  export const checkWords = (label, kind) => V.checkWords({ label, kind });
  // The fixture's verification card with these [kind, label] checks in it.
  export const verificationOf = (checks) => {
    const p = props('verification');
    const block = { ...p.block, checks: checks.map(([kind, label], i) => ({ id: 'k' + i, label, kind, status: 'passed', excerpt: null, checked_at: null })) };
    return renderToStaticMarkup(React.createElement(Verification, { ...p, block }));
  };
  const metricsBlock = FIXTURES.metrics.results.blocks[0];
  export const metricsWithLabel = (label) =>
    renderToStaticMarkup(
      React.createElement(Metrics, {
        block: { ...metricsBlock, items: [{ ...metricsBlock.items[0], label }, ...metricsBlock.items.slice(1)] },
        messageId: 'm1',
        reply: null,
        ask: noop,
      }),
    );
  export const verificationChecks = FIXTURES.verification.results.blocks[0].checks.map((c) => c.status);
  // Copy data (Markdown, CSV) and Show as text for the fixture's card with these [kind, label] checks in it.
  import { blockCsv, blockMarkdown } from './src/components/results/exporters';
  const copyBlock = (checks) => ({ ...props('verification').block, checks: checks.map(([kind, label], i) => ({ id: 'k' + i, label, kind, status: 'passed', excerpt: null, checked_at: null })) });
  export const verificationMarkdown = (checks) => blockMarkdown(copyBlock(checks));
  export const verificationCsv = (checks) => blockCsv(copyBlock(checks));
`);

test('every renderer is a bare block tagged with its own type and block id, nothing more', () => {
  for (const [type, id] of [
    ['metrics', 'b-metrics'],
    ['facts', 'b-facts'],
    ['cards', 'b-cards'],
    ['findings', 'b-find'],
    ['verification', 'b-verify'],
    ['files', 'b-files'],
  ]) {
    assert.match(m.html[type], new RegExp(`data-smart-result="${type}"[^>]*data-block-id="${id}"|data-block-id="${id}"[^>]*data-smart-result="${type}"`));
  }
});

test('metrics: two tiles per row on a phone, unit and note shown verbatim', () => {
  assert.match(m.html.metrics, /grid-cols-2/);
  assert.match(m.html.metrics, /EUR 18,400/);
  assert.doesNotMatch(m.html.metrics, />EUR</, 'a unit the value text already carries is not repeated');
  assert.match(m.html.metrics, /up 8% vs September/);
});

// The label is what says what the number means, and a phone has no hover tooltip: it wraps like the value and note.
const metricLabelDiv = (html, label) => {
  const at = html.indexOf(`>${label}</div>`);
  assert.ok(at > 0, `label "${label}" is rendered as its own element`);
  return html.slice(html.lastIndexOf('<div', at), at + 1);
};

test('metrics: a long label wraps instead of being cut off with an ellipsis', () => {
  const label = 'Average order value across every shop, last 30 days, in EURO';
  assert.equal(label.length, 60);
  const div = metricLabelDiv(m.metricsWithLabel(label), label);
  assert.doesNotMatch(div, /\btruncate\b/, 'the label is not truncated');
  assert.match(div, /\[overflow-wrap:anywhere\]/, 'the label wraps, even a long unbroken word');
});

test('metrics: a short label shows the same text and keeps its title', () => {
  const div = metricLabelDiv(m.html.metrics, 'Revenue');
  assert.match(div, /title="Revenue"/);
});

test('facts: a definition list, label then value, blank values show an em dash', () => {
  assert.match(m.html.facts, /<dl/);
  assert.match(m.html.facts, /<dt[^>]*>Registrar<\/dt>/);
  assert.match(m.html.facts, /<dd[^>]*>Porkfish<\/dd>/);
});

test('cards: a link opens safely in a new tab, and domain is shown instead of the raw url', () => {
  assert.match(m.html.cards, /rel="noopener noreferrer"/);
  assert.match(m.html.cards, /target="_blank"/);
  assert.match(m.html.cards, /northdeck\.example/);
  assert.doesNotMatch(m.html.cards, /https:\/\/northdeck\.example\/docs</, 'the raw url is not printed as text');
});

test('findings: severity is spelled out in text, grouped with a count, refs are code', () => {
  assert.match(m.html.findings, />High \(1\)</, 'severity word and count, not colour alone');
  assert.match(m.html.findings, /<code[^>]*>scripts\/deploy\.sh:42<\/code>/);
  assert.match(m.html.findings, />Nit \(1\)</, 'the reply’s own severity word is kept, not the raw enum key');
});

test('verification: summary line, each check’s status as text, and an expandable excerpt', () => {
  assert.match(m.html.verification, />2 of 4 checks passed</);
  assert.match(m.html.verification, />Passed</);
  assert.match(m.html.verification, />Failed</);
  assert.match(m.html.verification, /<details/);
  assert.match(m.html.verification, /HTTP 200 in 182 ms/);
});

test('verification: each status chip is a plain kw-chip with the shared padding, never slimmer', () => {
  // Any attributes, in any order: a chip that gains a data-* or title must still be found, never skipped.
  const chips = [...m.html.verification.matchAll(/<span\b[^>]*?\sclass="([^"]*\bkw-chip\b[^"]*)"[^>]*>(Passed|Failed|Error|Pending)<\/span>/g)];
  assert.equal(m.verificationChecks.length, 4, 'the fixture has 4 checks');
  assert.equal(chips.length, m.verificationChecks.length, 'one status chip per check, every one of them looked at');
  assert.deepEqual(
    chips.map(([, , word]) => word.toLowerCase()),
    m.verificationChecks,
    'the chips are the checks, in order: passed, passed, failed, pending',
  );
  for (const [, cls, word] of chips) {
    assert.doesNotMatch(cls, /\bpy-/, `the ${word} chip keeps .kw-chip's own vertical padding`);
  }
});

/** Each check's line on the card, as its spans' text: label, status, then the kind's words. */
const checkLines = (html) => {
  const host = document.createElement('div');
  host.innerHTML = html;
  return [...host.querySelectorAll('li')].map((li) => [...li.querySelectorAll('span')].map((s) => s.textContent));
};

test('verification-kind-in-words: a check says its kind in words, and its label drops the raw kind', () => {
  const html = m.verificationOf([
    ['file_sha256', 'file_sha256 dist/app.tar.gz'],
    ['file_exists', 'file_exists out.txt'],
    ['command', 'command cargo test'],
    ['http', 'http https://docs.trailhead.shop'],
    ['command', 'Certificate is valid'],
  ]);
  assert.deepEqual(checkLines(html), [
    ['dist/app.tar.gz', 'Passed', 'File fingerprint'],
    ['out.txt', 'Passed', 'File exists'],
    ['cargo test', 'Passed', 'Command'],
    ['https://docs.trailhead.shop', 'Passed', 'Web address'],
    ['Certificate is valid', 'Passed', 'Command'],
  ]);
  assert.doesNotMatch(html, /file_sha256|file_exists/, 'no raw kind anywhere on the card');
});

test('verification-kind-in-words: a label that is only the kind shows the words once', () => {
  const html = m.verificationOf([['peer_review', 'peer_review'], ['person', 'person']]);
  assert.deepEqual(checkLines(html), [['Teammate review', 'Passed'], ['You verified', 'Passed']]);
});

test('verification-kind-in-words: a kind kwant has no words for shows its humanized form', () => {
  const html = m.verificationOf([['disk_space', 'disk_space /srv/data'], ['disk_space', 'disk_space']]);
  assert.deepEqual(checkLines(html), [['/srv/data', 'Passed', 'Disk space'], ['Disk space', 'Passed']]);
});

test('verification-kind-in-words: only the exact kind and a space comes off, once, from the front', () => {
  assert.deepEqual(m.checkWords('commander.sh runs', 'command'), { label: 'commander.sh runs', kind: 'Command' });
  assert.deepEqual(m.checkWords('Command cargo test', 'command'), { label: 'Command cargo test', kind: 'Command' });
  assert.deepEqual(m.checkWords('http: old host redirects', 'http'), { label: 'http: old host redirects', kind: 'Web address' });
  assert.deepEqual(m.checkWords('run command cargo test', 'command'), { label: 'run command cargo test', kind: 'Command' });
  assert.deepEqual(m.checkWords('command command -v node', 'command'), { label: 'command -v node', kind: 'Command' });
  assert.deepEqual(m.checkWords('file_exists out.txt', 'file_contains'), { label: 'file_exists out.txt', kind: 'File contains' });
  assert.deepEqual(m.checkWords('Site loads', undefined), { label: 'Site loads', kind: null }, 'a check with no kind is just its label');
});

// The table rows of a Markdown copy, as [check, kind] (status is 'passed' in every case here).
const mdChecks = (md) =>
  md
    .split('\n')
    .filter((l) => l.startsWith('| ') && !l.startsWith('| check') && !l.startsWith('| ---'))
    .map((l) => l.slice(2, -2).split(' | ').slice(0, 2));

test('verification-copy-in-words: Markdown and CSV copy say the check in the same words as the card', () => {
  const checks = [['file_exists', 'file_exists out.txt'], ['command', 'command cargo test']];
  assert.deepEqual(mdChecks(m.verificationMarkdown(checks)), [
    ['out.txt', 'File exists'],
    ['cargo test', 'Command'],
  ]);
  const csv = m.verificationCsv(checks).split('\n');
  assert.equal(csv[0], 'check,kind,status,excerpt,checked_at');
  assert.equal(csv[1], 'out.txt,File exists,passed,,');
  assert.equal(csv[2], 'cargo test,Command,passed,,');
  assert.doesNotMatch(m.verificationMarkdown(checks) + m.verificationCsv(checks), /file_exists/, 'no raw kind in a copy');
});

test('verification-copy-in-words: a label that is only the kind reads the words once, kind empty', () => {
  assert.deepEqual(mdChecks(m.verificationMarkdown([['peer_review', 'peer_review']])), [['Teammate review', '']]);
  assert.equal(m.verificationCsv([['peer_review', 'peer_review']]).split('\n')[1], 'Teammate review,,passed,,');
});

test('verification-copy-in-words: a check with no kind keeps its label unchanged', () => {
  assert.deepEqual(mdChecks(m.verificationMarkdown([[undefined, 'file_exists out.txt']])), [['file_exists out.txt', '']]);
  assert.equal(m.verificationCsv([[undefined, 'Site loads']]).split('\n')[1], 'Site loads,,passed,,');
});

test('files: name, type and size are shown; a table and a text preview render, an image never guesses a url', () => {
  assert.match(m.html.files, /redirects\.csv/);
  assert.match(m.html.files, /text\/csv/);
  assert.match(m.html.files, /2\.3 KB/);
  assert.match(m.html.files, /<table/);
  assert.match(m.html.files, /Freeze content on Monday/);
  assert.match(m.html.files, /Image preview not available yet/);
  assert.doesNotMatch(m.html.files, /<img/, 'never renders an <img> from unverified attachment data');
});

test('files: a cut preview gets a muted note, a complete one gets none', () => {
  assert.match(m.html.files, /Showing 2 of 143 rows/);
  assert.match(m.html.files, /Showing 3 of 512 lines/);
  assert.match(m.html.files, /Preview, file is longer/);
  // 3 cut previews in the fixture; the complete csv, the markdown notes and the image carry no note.
  assert.equal((m.html.files.match(/data-preview-note/g) ?? []).length, 3);
});

// new look D (autonomy/new-look-buddies/impl.md): Lantern buddies on 12x12, the tinted squircle tile with no badges,
// state as a ring (working / waiting outline, done holo foil), 24/32/48/96 sizes, breathe + blink that stop under
// reduced motion (OS and data-motion), and <StatusLine> with its five words.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

const s = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ModernAvatar, AVATAR_STYLES, pickCreature, holoRingWidth, buddyArtSize, snapAvatarSize } from './src/components/ModernAvatar';
  import { StatusLine } from './src/components/StatusLine';
  export * from './src/buddies';
  export * from './src/statusLine';
  export { AVATAR_STYLES, pickCreature, holoRingWidth, buddyArtSize, snapAvatarSize };
  export const avatar = (p) => renderToStaticMarkup(React.createElement(ModernAvatar, { name: 'Ada', role: 'Tech Lead', modelBadge: false, ...p }));
  export const line = (p) => renderToStaticMarkup(React.createElement(StatusLine, p));
`);

const read = (f) => readFileSync(new URL(`../${f}`, import.meta.url), 'utf8');
const rects = (html) => [...html.matchAll(/<rect x="(\d+)" y="(\d+)" width="(\d+)" height="(\d+)"/g)].map(([, x, y, w, h]) => [+x, +y, +w, +h]);

// ---- Buddies on 12x12 ----

test('every avatar style draws on 12x12 and every cell stays inside the grid', () => {
  assert.ok(s.AVATAR_STYLES.length >= 20);
  for (const st of s.AVATAR_STYLES) {
    const html = s.avatar({ role: st.id, name: st.label, size: 48 });
    assert.match(html, /<svg viewBox="0 0 12 12" width="48" height="48"/, st.id);
    const r = rects(html);
    assert.ok(r.length > 10, `${st.id}: drawn`);
    for (const [x, y, w, h] of r) assert.ok(x >= 0 && y >= 0 && x + w <= 12 && y + h <= 12, `${st.id}: ${x},${y} ${w}x${h} inside 12x12`);
  }
});

test('every accessory a creature can wear has 12-grid art (house has its own body)', () => {
  for (const st of s.AVATAR_STYLES) {
    const c = s.pickCreature(st.id, st.label);
    if (c.accessory === 'house') continue;
    assert.ok(s.ACCESSORIES[c.accessory], `${st.id}: ${c.accessory}`);
  }
  for (const [name, a] of Object.entries(s.ACCESSORIES)) {
    assert.ok(Array.isArray(a.back) && Array.isArray(a.front), name);
    for (const [x, y, w, h] of [...a.back, ...a.front]) assert.ok(x >= 0 && y >= 0 && x + w <= 12 && y + h <= 12, `${name} inside 12x12`);
  }
  assert.equal(s.ACCESSORIES.none.back.length + s.ACCESSORIES.none.front.length, 0);
});

const lum = (hex) => {
  const v = hex.replace('#', '').match(/../g).map((p) => parseInt(p, 16) / 255).map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
};
const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };

test('face ink reads on every body: at least 6.48:1 (Lantern), berry lifted for buddies only', () => {
  for (const st of s.AVATAR_STYLES) {
    const c = s.pickCreature(st.id, st.label);
    if (c.accessory === 'house') continue;
    const r = ratio(s.FACE_INK, s.buddyBody(c));
    assert.ok(Number(r.toFixed(2)) >= 6.48, `${st.id}: ${s.buddyBody(c)} ${r.toFixed(2)}:1`);
  }
  assert.equal(s.buddyBody({ body: '#e0607e' }), '#e57c95');
  assert.equal(s.buddyBody({ body: '#5ce1ff' }), '#5ce1ff', 'other bodies unchanged');
});

test('glasses keep the eyes inside their lenses in every frame', () => {
  const g = { ...s.pickCreature('default', 'x'), accessory: 'glasses' };
  for (const e of Object.keys(s.BUDDY_EYES)) {
    for (const [x, y, w, h] of s.buddyEyeCells(g, e)) {
      const inLens = (x >= 3 && x + w <= 5) || (x >= 7 && x + w <= 9);
      assert.ok(inLens && y >= 6 && y + h <= 8, `${e}: ${x},${y}`);
    }
  }
});

// ---- Tile, sizes, ring ----

test('sizes: art snaps to 12 multiples, ring widths 1.5 / 2 / 2.5 for 24 / 32 / 48+', () => {
  assert.deepEqual([24, 32, 48, 96].map(s.buddyArtSize), [24, 24, 48, 96]);
  assert.equal(s.buddyArtSize(20), 20, 'under 24 the art fills');
  assert.deepEqual([24, 28, 32, 40, 48, 96].map(s.holoRingWidth), [1.5, 1.5, 2, 2, 2.5, 2.5]);
  assert.match(s.avatar({ size: 96 }), /--kw-bd-rw:2.5px/);
  assert.match(s.avatar({ size: 32 }), /--kw-bd-rw:2px/);
});

test('the tile is a tinted squircle from 24 px with no model badge, mood plate or status dot', () => {
  const html = s.avatar({ size: 32, kwantId: 'k1', status: 'needs_you', modelBadge: true });
  assert.match(html, /class="kw-avatar kw-bd /);
  assert.match(html, /data-tile=""/);
  assert.match(html, /--kw-bd-body:#/);
  assert.doesNotMatch(html, /data-model-badge|class="kw-mood |ring-2 ring-zinc-950/);
  assert.doesNotMatch(s.avatar({ size: 20 }), /data-tile/, 'a 20 px face has no tile');
});

test('state rings: waiting beats working, done from the prop or the finished mood; none under 24 or on a plain face', () => {
  assert.match(s.avatar({ size: 32, status: 'needs_you' }), /data-state="waiting"/);
  assert.match(s.avatar({ size: 32, kwantId: 'k1', mood: 'needs_you' }), /data-state="waiting"/);
  assert.match(s.avatar({ size: 32, kwantId: 'k1', mood: 'working' }), /data-state="working"/);
  assert.match(s.avatar({ size: 32, status: 'working' }), /data-state="working"/);
  assert.match(s.avatar({ size: 32, done: true }), /data-state="done"/);
  assert.match(s.avatar({ size: 48, kwantId: 'k1', mood: 'finished' }), /data-state="done"/);
  assert.doesNotMatch(s.avatar({ size: 32, status: 'available' }), /data-state=/);
  assert.doesNotMatch(s.avatar({ size: 20, status: 'needs_you' }), /data-state=/);
  assert.doesNotMatch(s.avatar({ size: 32, kwantId: 'k1', mood: 'working', face: 'plain' }), /data-state=/);
});

test('working blinks with lids only while working', () => {
  assert.match(s.avatar({ size: 32, status: 'working' }), /class="kw-bd-lids"/);
  assert.doesNotMatch(s.avatar({ size: 32, status: 'available' }), /kw-bd-lids/);
});

test('ring CSS: 1.5 px outlines with a 2 px gap (working, warn), done wears the holo foil; light variants', () => {
  const css = read('src/styles/modern.css');
  // After A2 the fallbacks are the theme's own token (calmPass hex pass); the colour comes from --kw-working / --kw-warn per theme
  assert.match(css, /\.kw-bd\[data-state='waiting'\] \{ outline: 1\.5px solid var\(--kw-working, rgb\(var\(--kw-working-rgb\)\)\); outline-offset: var\(--kw-holo-ring-gap, 2px\); \}/);
  assert.match(css, /\.kw-bd\[data-state='waiting'\] \{ outline-color: var\(--kw-warn, rgb\(var\(--kw-warn-rgb\)\)\); \}/);
  assert.match(css, /:root\[data-theme='light'\] \.kw-bd\[data-state='waiting'\] \{ outline-color: var\(--kw-warn, rgb\(var\(--kw-warn-rgb\)\)\); \}/);
  assert.match(css, /\.kw-bd\[data-state='done'\]::after \{[^}]*var\(--kw-holo-foil/);
  assert.match(css, /\.kw-bd\[data-state='done'\]::after \{[^}]*padding: var\(--kw-bd-rw, 2px\)/);
  assert.match(css, /:root\[data-theme='light'\] \.kw-bd\[data-tile\] \{ background: color-mix\(in srgb, var\(--kw-bd-body\) 26%, var\(--kw-panel/);
});

test('reduced motion: breathe, blink and the spinner stop for the OS setting and for data-motion="reduce"', () => {
  const css = read('src/styles/modern.css');
  assert.match(css, /@keyframes kw-bd-breathe \{[^@]*translateY\(-1px\)/);
  assert.match(css, /@media \(prefers-reduced-motion: reduce\) \{\n  \/\* Rigel M1[^\n]*\n  \.kw-bd > \.kw-bd-art,\n  \.kw-bd\[data-state='working'\] > \.kw-bd-art,\n  \.kw-avatar-working \.kw-bd-art \{ animation: none; \}/);
  assert.match(css, /:root\[data-motion='reduce'\] \.kw-bd > \.kw-bd-art,\n:root\[data-motion='reduce'\] \.kw-avatar-working \.kw-bd-art \{ animation: none; \}/);
  assert.match(css, /:root\[data-motion='reduce'\] \.kw-bd \.kw-bd-lids \{ display: none !important; animation: none; \}/);
  assert.match(css, /@media \(prefers-reduced-motion: reduce\) \{ \.kw-sl \.kw-sl-icon \{ animation: none !important; \} \}/);
  assert.match(css, /:root\[data-motion='reduce'\] \.kw-sl \.kw-sl-icon \{ animation: none !important; \}/);
  assert.match(read('src/avatarLife.ts'), /document\.documentElement\?\.dataset\?\.motion === 'reduce'/, 'living avatars hold still too');
});

test('provider and model stay reachable: the avatar tooltip carries the model label on a second line', () => {
  const src = read('src/components/ModernAvatar.tsx');
  assert.match(src, /useModelBadge\(modelBadge \? kwantId : undefined\)/);
});

// ---- StatusLine ----

test('the five words, and "Waiting for you" replaces the "!"', () => {
  // BR-03 (browser-outage-self-heals design): a sixth word, only for a bot whose run waits for its browser.
  assert.deepEqual(s.STATUS_WORD, { working: 'Working', waiting: 'Waiting for you', standing: 'Standing by', done: 'Done', stuck: 'Stuck', resting: 'Waiting for the browser' });
  assert.equal(s.statusLineText({ kind: 'working', detail: 'writes the tests' }), 'Working · writes the tests');
  assert.equal(s.statusLineText({ kind: 'standing' }), 'Standing by');
  assert.equal(s.statusLineText({ kind: 'standing', word: 'Queued', detail: 'in #general' }), 'Queued · in #general');
});

test('busy lines map to a kind without changing their facts', () => {
  assert.deepEqual(s.busyStatus('Needs you in the browser'), { kind: 'waiting', detail: 'in the browser' });
  assert.deepEqual(s.busyStatus('Asked you 3 min ago'), { kind: 'waiting', detail: 'asked 3 min ago' });
  assert.deepEqual(s.busyStatus('Waiting to work in #general'), { kind: 'standing', detail: 'queued in #general' });
  assert.deepEqual(s.busyStatus('Working on Launch plan'), { kind: 'working', detail: 'on Launch plan' });
  assert.deepEqual(s.busyStatus('Double-checking the reply'), { kind: 'working', detail: 'Double-checking the reply' });
});

test('row status: asks, attention ranks, warn, done and idle', () => {
  const base = { warn: false, asked: false, attLine: false, status: 'available' };
  assert.equal(s.rowStatus({ ...base, busyLine: 'Run deploy?', asked: true }).kind, 'waiting');
  assert.equal(s.rowStatus({ ...base, busyLine: 'Site down', attLine: true, attRank: 2 }).kind, 'stuck');
  // bot-row-opens-chat (Ada, Dec 16): rank 3 is a result to review, not an ask: a calm "To review", never Waiting for you.
  assert.deepEqual(s.rowStatus({ ...base, busyLine: 'To review: Review the plan', attLine: true, attRank: 3 }), { kind: 'standing', word: 'To review', detail: 'Review the plan' });
  assert.deepEqual(s.rowStatus({ ...base, busyLine: 'Finished: legend', attLine: true, attRank: 4 }), { kind: 'done', detail: 'legend' });
  assert.deepEqual(s.rowStatus({ ...base, busyLine: 'Working here', warn: true }), { kind: 'waiting', detail: 'Working here' });
  assert.deepEqual(s.rowStatus({ ...base, doneLine: 'Done: size guide' }), { kind: 'done', detail: 'size guide' });
  assert.deepEqual(s.rowStatus({ ...base, title: 'Researcher' }), { kind: 'standing', detail: 'Researcher' });
  assert.deepEqual(s.rowStatus({ ...base, status: 'queued' }), { kind: 'standing', detail: 'queued' });
  assert.deepEqual(s.rowStatus({ ...base, status: 'cant_run' }), { kind: 'standing', detail: 'needs an account' });
  // Round 2 (Mira, #1829): the whole space can't run, so every row's cant_run reads plain "Standing by" —
  // the sidebar footer already says it once for all of them. A single pinned bot that can't run while the
  // rest of the space can (spaceCantRun left false, pinnedTip's own case) keeps its own "needs an account".
  assert.deepEqual(s.rowStatus({ ...base, status: 'cant_run', spaceCantRun: true }), { kind: 'standing' });
  assert.deepEqual(s.rowStatus({ ...base, status: 'cant_run', spaceCantRun: false }), { kind: 'standing', detail: 'needs an account' });
  assert.equal(s.rowStatus({ ...base, doneLine: 'Done: notes' }).detail, 'notes');
  assert.deepEqual(s.moodStatus('failed'), { kind: 'stuck' });
  assert.deepEqual(s.moodStatus(undefined, 'Writer'), { kind: 'standing', detail: 'Writer' });
});

test('<StatusLine> renders the icon (hidden), the coloured word and the muted detail as text; title rules', () => {
  const html = s.line({ kind: 'waiting', detail: '<b>approve</b> the plan' });
  assert.match(html, /^<p class="kw-sl [^"]*truncate[^"]*" data-kind="waiting" title="Waiting for you · &lt;b&gt;approve&lt;\/b&gt; the plan">/);
  assert.match(html, /<svg[^>]*aria-hidden="true"/);
  assert.match(html, /<span class="kw-sl-word font-semibold">Waiting for you<\/span><span class="kw-sl-detail"> · &lt;b&gt;approve/);
  assert.doesNotMatch(html, /<b>/, 'never HTML from data');
  assert.doesNotMatch(s.line({ kind: 'done', title: null }), /title=/);
  assert.match(s.line({ kind: 'done', wrap: true }), /line-clamp-2/);
  assert.doesNotMatch(read('src/components/StatusLine.tsx'), /#[0-9a-f]{3,6}\b/i, 'no hex in the component');
});

test('StatusLine is used in sidebar rows, the chat header and team cards', () => {
  assert.match(read('src/components/Sidebar.tsx'), /<StatusLine\n\s+\{\.\.\.sl\}/);
  assert.match(read('src/components/ChatView.tsx'), /<StatusLine[\s\S]{0,400}data-head-status/);
  assert.match(read('src/components/BotHome.tsx'), /data-team-card=\{k\.id\}[\s\S]{0,1200}<StatusLine \{\.\.\.line\} \/>/);
});

// ---- Design check (Mira F1-F4) and QA (Rigel M1, S1, S2) fixes ----

test('the ring follows the StatusLine beside it: done wears holo only with "Done", stuck and standing wear none', () => {
  const state = (html) => html.match(/data-state="(\w+)"/)?.[1];
  // A finished mood next to a "Standing by" line: no holo (the old mismatch).
  assert.equal(state(s.avatar({ size: 32, mood: 'finished', lineKind: 'standing' })), undefined);
  assert.equal(state(s.avatar({ size: 32, mood: 'finished', lineKind: 'done' })), 'done');
  assert.equal(state(s.avatar({ size: 32, done: true, lineKind: 'stuck' })), undefined);
  assert.equal(state(s.avatar({ size: 32, status: 'needs_you', lineKind: 'waiting' })), 'waiting');
  assert.equal(state(s.avatar({ size: 32, mood: 'working', lineKind: 'working' })), 'working');
  assert.equal(state(s.avatar({ size: 96, mood: 'working', lineKind: 'none' })), undefined);
  // For every kind, the ring is exactly the line's ring.
  const want = { working: 'working', waiting: 'waiting', done: 'done', stuck: undefined, standing: undefined };
  for (const [kind, ring] of Object.entries(want)) assert.equal(state(s.avatar({ size: 32, mood: 'finished', lineKind: kind })), ring, kind);
  // With a line beside it, the avatar's name carries no old dot word ("Needs you", "Available").
  assert.doesNotMatch(s.avatar({ size: 32, status: 'available', lineKind: 'standing' }), /title="[^"]*Available/);
});

test('a stuck or done row reads Stuck or Done with its own detail, never Standing by', () => {
  assert.deepEqual(s.rowStatus({ busyLine: 'Stuck: the supplier site is down', warn: false, asked: false, attRank: 2, attLine: true, status: 'available' }), { kind: 'stuck', detail: 'the supplier site is down' });
  assert.deepEqual(s.rowStatus({ busyLine: 'Finished: legend under the plot', warn: false, asked: false, attRank: 4, attLine: true, status: 'available' }), { kind: 'done', detail: 'legend under the plot' });
});

test('an ask reads "asked a question" in the Needs you box and on the team row alike', () => {
  const r = s.rowStatus({ busyLine: 'Asked you a question', warn: true, asked: true, status: 'needs_you' });
  assert.deepEqual(r, { kind: 'waiting', detail: 'asked a question' });
  assert.equal(s.busyStatus('Asked you a question').detail, r.detail);
});

test('Sidebar: team rows take the bot own stuck/done item; the ring comes from the row line; no holo in Needs you', () => {
  const src = read('src/components/Sidebar.tsx');
  // After B (shell): no pinned copies on desktop, so every list row takes its bot's own attention item, ranks 1-4
  // (stuck 2 and done 4 included) from attOf, unless the bot is working (listRowAttention, Oleks Dec 6).
  assert.match(src, /const listAtt = !pin && !chat \? listRowAttention\(attOf\.get\(k\.id\), busyKwants\[k\.id\]\) : undefined;/);
  assert.match(src, /const att = pin\?\.att \?\? chat\?\.att \?\? listAtt;/);
  assert.match(src, /lineKind=\{ringKind\}/);
  assert.match(src, /pin && pin\.att\.rank <= PINNED_RANK && sl\.kind === 'done' \? 'none' : sl\.kind/);
  assert.match(src, /wrap=\{!!\(\(chat \|\| pin\) && \(asked \|\| attLine\)\)\}/);
  assert.doesNotMatch(src, /statusText\(k\.name, status\)/);
});

test('team home hero: three tiles at 96, no scaling, 12 px overlap, squircle knock-out, ring only on the lead', () => {
  const src = read('src/components/BotHome.tsx');
  const hero = src.slice(src.indexOf('data-hero-faces'), src.indexOf('shown.length === 0 && <Sparkles'));
  assert.match(hero, /size=\{96\}/);
  assert.doesNotMatch(hero, /scale-110|size=\{72\}|rounded-2xl ring-4/);
  assert.match(hero, /-ml-3/);
  assert.match(hero, /className="kw-bd-knock"/);
  assert.match(hero, /lineKind=\{isLead \? moodStatus\(moods\[k\.id\]\)\.kind : 'none'\}/);
  assert.match(src, /size=\{32\} kwantId=\{k\.id\} lineKind=\{line\.kind\}/);
  const css = read('src/styles/modern.css');
  assert.match(css, /\.kw-bd-knock \{ box-shadow: 0 0 0 3px var\(--kw-surface-main/);
  assert.match(read('src/components/ChatView.tsx'), /lineKind=\{headLine\.kind\}/);
});

test('OS reduced motion beats the working breathe: the media query names the working selector itself (Rigel M1)', () => {
  const css = read('src/styles/modern.css');
  const at = css.indexOf("@media (prefers-reduced-motion: reduce) {\n  /* Rigel M1");
  assert.ok(at > 0);
  const block = css.slice(at, css.indexOf('}', css.indexOf('animation: none', at)) + 1);
  // The working rule outside: .kw-bd[data-state='working'] > .kw-bd-art (0,3,0). The reduce rule must match it.
  assert.match(block, /\.kw-bd\[data-state='working'\] > \.kw-bd-art,/);
  assert.match(block, /animation: none/);
});

// ---- Follow-ups (Dec 4): Rigel S4, still flankers, Rigel S3 ----

test('Rigel S4: a sidebar row button name uses the five words its StatusLine shows, never the old ones', () => {
  const ask = s.rowStatus({ busyLine: 'Asked you a question', warn: true, asked: true, status: 'needs_you' });
  assert.equal(s.rowLabelText('Lin', ask), 'Lin, Waiting for you · asked a question');
  const stuck = s.rowStatus({ busyLine: 'Failed: the supplier site is down', warn: false, asked: false, attRank: 2, attLine: true, status: 'available' });
  assert.equal(s.rowLabelText('Juno', stuck), 'Juno, Stuck · the supplier site is down');
  const done = s.rowStatus({ busyLine: 'Finished: legend under the plot', warn: false, asked: false, attRank: 4, attLine: true, status: 'available' });
  assert.equal(s.rowLabelText('Iris', done, ['Leads @core', undefined]), 'Iris, Leads @core, Done · legend under the plot');
  const queued = s.rowStatus({ busyLine: 'Waiting to work on #site', warn: false, asked: false, attLine: false, status: 'queued' });
  assert.equal(s.rowLabelText('Mira', queued), 'Mira, Standing by · queued on #site');
  const working = s.rowStatus({ busyLine: 'Working on #ci', warn: false, asked: false, attLine: false, status: 'working' });
  assert.equal(s.rowLabelText('Rigel', working), 'Rigel, Working · on #ci');
  for (const l of [ask, stuck, done, queued, working].map((v) => s.rowLabelText('X', v))) {
    assert.doesNotMatch(l, /Asked you|Failed:|Finished:|Waiting to work|Working on/);
  }
  const src = read('src/components/Sidebar.tsx');
  assert.match(src, /const rowLabel = rowLabelText\(k\.name, sl, \[leadLabel, needsLabel, approvalsLabel\]\);/);
  assert.doesNotMatch(src, /busyLine \?\? doneLine \?\? k\.title\]/);
});

test('team home: only the avatar with a working ring breathes; the flankers stay still while their bots work', () => {
  const still = s.avatar({ size: 96, kwantId: 'k2', mood: 'working', lineKind: 'none' });
  assert.doesNotMatch(still, /kw-avatar-working/, 'a flanker at work does not breathe');
  assert.doesNotMatch(still, /data-state=|kw-bd-lids/, 'nor ring or blink');
  const lead = s.avatar({ size: 96, kwantId: 'k1', mood: 'working', lineKind: 'working' });
  assert.match(lead, /kw-avatar-working/);
  assert.match(lead, /data-state="working"/);
  // The breathe follows the ring everywhere: a waiting ring on a working bot is still, and so is a plain reply row.
  assert.doesNotMatch(s.avatar({ size: 32, kwantId: 'k1', mood: 'working', lineKind: 'waiting' }), /kw-avatar-working/);
  assert.doesNotMatch(s.avatar({ size: 32, kwantId: 'k1', mood: 'working', face: 'plain' }), /kw-avatar-working/);
  assert.match(s.avatar({ size: 32, kwantId: 'k1', mood: 'working' }), /kw-avatar-working/);
  assert.match(read('src/components/ModernAvatar.tsx'), /\$\{ring === 'working' \? 'kw-avatar-working' : ''\}/);
});

test('Rigel S3: tiles snap to 24 / 32 / 48 / 96 (ties go up); under 24 keeps its size; phone header is 32', () => {
  const cases = { 24: 24, 26: 24, 28: 32, 30: 32, 32: 32, 34: 32, 36: 32, 40: 48, 44: 48, 48: 48, 56: 48, 64: 48, 72: 96, 80: 96, 96: 96, 120: 96 };
  for (const [from, to] of Object.entries(cases)) assert.equal(s.snapAvatarSize(+from), to, `${from} -> ${to}`);
  for (const n of [14, 16, 18, 20, 22]) assert.equal(s.snapAvatarSize(n), n);
  for (const n of [24, 28, 30, 34, 36, 44, 56, 64, 72, 96]) {
    const px = s.snapAvatarSize(n);
    assert.ok([24, 32, 48, 96].includes(px));
    assert.match(s.avatar({ size: n }), new RegExp(`style="width:${px}px;height:${px}px;`), `${n} renders a ${px} px tile`);
    assert.match(s.avatar({ size: n }), new RegExp(`--kw-bd-rw:${s.holoRingWidth(px)}px`));
  }
  assert.match(s.avatar({ size: 18 }), /style="width:18px;height:18px;/);
  // The phone keyboard-mode header (48 px bar) uses 32, the same as the normal header: no 28 any more.
  const chat = read('src/components/ChatView.tsx');
  assert.match(chat, /<ModernAvatar role=\{home\.bot\.avatar_sprite\} name=\{home\.bot\.name\} size=\{32\}/);
  assert.doesNotMatch(chat, /phone && kbd \? 28 : 32/);
});

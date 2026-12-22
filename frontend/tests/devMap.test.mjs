// 0.10.9 project-map-tab (Iris): the Dev desk's Map tab. Mira's example maps (project-map/examples) draw the right
// parts, wires only join known parts, live-wire marks follow where the flag came from, arrow keys move between parts,
// a null map offers "Draw the map", and a map being drawn shows the drawing state.
process.env.TZ = 'UTC';

import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';
import { until } from './heldTimers.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/sp1/dev', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLButtonElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;

const fixture = (n) => JSON.parse(readFileSync(new URL(`./fixtures/map/${n}.map.json`, import.meta.url), 'utf8'));
const KWANT = fixture('kwant');
const TRADING = fixture('trading-bot');
// Lin's server fixture (#1590): engine-core linked, its parts book/pos/client in their own folder.
const AFTER_ADD = fixture('trading-bot.after-add');
/** A map from before B2a: no linked / can_add / why_not on links, no folder_id on parts. */
const oldMap = (j) => {
  const o = structuredClone(j);
  for (const l of o.deps.links) delete l.linked, delete l.can_add, delete l.why_not;
  for (const p of o.parts) delete p.folder_id;
  return o;
};
const NOW = Date.parse('2026-12-03T11:40:00Z');
const BOTS = [
  { id: 'b-ada', name: 'Ada', role: 'Tech Lead' },
  { id: 'b-pixel', name: 'Pixel', role: 'Frontend Engineer' },
  { id: 'b-lin', name: 'Lin', role: 'Backend Engineer' },
];

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export * as map from './src/dev/map';
  export { MapPanel, useMap } from './src/components/dev/MapTab';
  export { DevDeskView, deskStore } from './src/components/DevDesk';
  export { devStore, parseDevMode } from './src/devMode';
`, { liveStickers: ['0.10.9'] });
const { React, createRoot, map } = m;
const h = React.createElement;

// The server: GET answers `getBody` (or 404 without a code when `mapRoute` is false); POST draw is counted.
let getBody = { map: null };
let mapRoute = true;
// An older server answers the map route with the app's HTML fallback: 200, a web page, no JSON.
let mapHtml = false;
let drawStatus = 202;
const PLACEHOLDER = { version: 1, project: { name: 'kwant' }, drawn: null, stale: null, updates: [], summary: '', parts: [], edges: [], deps: { registries: [], links: [] }, work: [] };
const calls = [];
const bodies = [];
/** B2a: POST/DELETE /dev/map/linked answer `linkedReply(method, url, body)` -> [status, json]; a 200 becomes the map GET reads. */
let linkedReply = null;
g.fetch = g.window.fetch = async (url, init = {}) => {
  const u = String(url);
  const method = init.method ?? 'GET';
  const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
  if (u.includes('/dev/map')) {
    calls.push(`${method} ${u}`);
    if (!mapRoute) return json({}, 404);
    if (mapHtml) return new Response('<!doctype html><html><body><div id="root"></div></body></html>', { status: 200, headers: { 'Content-Type': 'text/html' } });
    if (u.includes('/dev/map/linked')) {
      const body = init.body ? JSON.parse(init.body) : null;
      bodies.push(body);
      const [status, b] = linkedReply ? linkedReply(method, u, body) : [404, {}];
      if (status === 200) getBody = b;
      return json(b, status);
    }
    if (u.includes('/dev/map/draw')) {
      // Contract decision (Dec 3): a first drawing is a placeholder map; drawn stays the last finished drawing.
      const body = { map: { ...(getBody.map ?? PLACEHOLDER), stale: { kind: 'drawing', by_bot_id: 'ada', since: '2026-12-03T11:39:00Z' } } };
      getBody = body;
      return json(body, drawStatus);
    }
    return json(getBody);
  }
  if (u.includes('/dev/landed')) return json({ cards: [] });
  if (u.includes('/dev/reviews')) return json({ cards: [] });
  if (u.includes('/dev_mode')) return json({ on: true, repo: 'alexsergivan/kwant', branch: 'main' });
  return json({}, 404);
};

const settle = async (n = 25) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const mounted = [];
afterEach(() => {
  linkedReply = null;
  calls.length = 0;
  bodies.length = 0;
  while (mounted.length) mounted.pop()();
  document.body.replaceChildren();
  m.map.mapStore._reset();
});
const render = async (el) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  root.render(el);
  await settle();
  mounted.push(() => root.unmount());
  return host;
};
/** The Map tab on its own, with the store already holding `json` as the server's answer. */
const panel = async (json, extra = {}) => {
  getBody = { map: json };
  const Host = () => {
    const data = m.useMap('sp1', null, true);
    return h(m.MapPanel, { space: 'sp1', repo: null, repoName: 'kwant', hasRepo: true, data, bots: BOTS, now: NOW, ...extra });
  };
  return render(h(Host));
};
const click = async (el) => {
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const key = async (el, k) => {
  el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }));
  await settle(3);
};
const text = (el) => el.textContent.replace(/\s+/g, ' ').trim();
const parts = (host) => [...host.querySelectorAll('[data-map-part]')];

test('parseMap reads both example maps: 12 + 4 parts for kwant, 8 + 3 for the trading bot', () => {
  const k = map.parseMap(KWANT);
  assert.equal(map.insideParts(k).length, 12);
  assert.equal(map.outsideParts(k).length, 4);
  assert.equal(k.edges.length, 14);
  const t = map.parseMap(TRADING);
  assert.equal(map.insideParts(t).length, 8);
  assert.equal(map.outsideParts(t).length, 3);
  assert.equal(t.deps.links.length, 2);
  assert.equal(map.parseMapAnswer({ map: null }), null);
  assert.equal(map.parseMap('nope'), null);
});

test('the kwant map renders 16 part buttons in a group named "Map of kwant", placed on the rank/order grid', async () => {
  const host = await panel(KWANT);
  const canvas = host.querySelector('[data-map-canvas]');
  assert.equal(canvas.getAttribute('role'), 'group');
  assert.equal(canvas.getAttribute('aria-label'), 'Map of kwant');
  const ps = parts(host);
  assert.equal(ps.length, 16);
  assert.ok(ps.every((p) => p.tagName === 'BUTTON'));
  // design §1: x = 20 + rank*198, y = 46 + order*80; Release sits at rank 3, order 3.
  const release = host.querySelector('[data-map-part="release"]');
  assert.equal(release.style.left, '614px');
  assert.equal(release.style.top, '286px');
  // Tab order: rank by rank, top to bottom, then the outside services.
  assert.deepEqual(
    ps.map((p) => p.dataset.mapPart),
    ['web', 'mac', 'chat', 'site', 'server', 'db', 'packs', 'router', 'tools', 'engines', 'sandbox', 'release', 'ai', 'tg', 'apps', 'gh'],
  );
  assert.match(text(host.querySelector('[data-map-drawn]')), /^Drawn by Ada from main at 43149e3 · 2 h ago$/);
  assert.equal(host.querySelectorAll('[data-map-dep]').length, 3, '2 registries + "No other folders or repos"');
  assert.match(text(host.querySelector('[data-map-deps-line]')), /^47 Rust crates, 17 npm packages\. No other folders or repos\.$/);
});

test('the trading-bot map renders 11 parts, and each linked folder is its own box with where it is and "declared in"', async () => {
  // An old map (before linked folders) renders as before: the later-version line, no Add, no Linked, no linked region.
  const host = await panel(oldMap(TRADING));
  assert.equal(parts(host).length, 11);
  assert.equal(host.querySelector('[data-map-canvas]').getAttribute('aria-label'), 'Map of trading-bot');
  const core = host.querySelector('[data-map-dep="link:engine-core"]');
  assert.ok(core, 'engine-core is a box');
  assert.match(text(core), /On this computer · ~\/dev\/engine-core/);
  assert.equal(text(core.querySelector('[data-map-declared]')), 'pyproject.toml:14');
  assert.equal(text(core.querySelector('[data-map-later]')), 'Adding it to this project comes in a later version.');
  assert.equal(host.querySelector('[data-map-add], [data-map-linked-chip], [data-map-linked], [data-map-linked-remove]'), null, 'no Add, Linked or Remove');
  assert.equal(core.style.height, '104px', 'the link row keeps its old height');
  const ind = host.querySelector('[data-map-dep="link:indicators"]');
  assert.match(text(ind), /no copy here/);
  assert.doesNotMatch(text(ind.querySelector('.kw-dm-where')), /@/, 'the box leaves the ref to the detail panel');
});

test('wires are drawn only between known parts, and to an outside service only from the last rank', async () => {
  const bad = structuredClone(KWANT);
  bad.edges.push({ from: 'server', to: 'ghost', kind: 'calls' }, { from: 'nobody', to: 'db', kind: 'calls' }, { from: 'db', to: 'db', kind: 'calls' });
  const parsed = map.parseMap(bad);
  assert.equal(parsed.edges.length, 14, 'edges to unknown ids are dropped');
  const host = await panel(bad);
  const ids = new Set(parts(host).map((p) => p.dataset.mapPart));
  const wires = [...host.querySelectorAll('[data-wire]')].map((w) => w.dataset.wire.split('>'));
  assert.ok(wires.length > 0);
  for (const [a, b] of wires) assert.ok(ids.has(a) && ids.has(b), `${a}>${b} joins known parts`);
  // Engines (rank 3) -> AI models is drawn; Chat apps (rank 0) -> Telegram, Slack is not: the box says "↔ Chat apps".
  assert.ok(wires.some(([a, b]) => a === 'engines' && b === 'ai'));
  assert.ok(!wires.some(([a, b]) => a === 'tg' || b === 'tg'));
  assert.match(text(host.querySelector('[data-map-part="tg"]')), /↔ Chat apps/);
  const lay = map.layoutMap(parsed);
  for (const w of lay.wires) assert.ok(/^M[\d.]+,[\d.]+ C/.test(w.d));
});

test('live-wire marks follow the flag source: a rule hatches solid, the bot’s read at half, every flagged part gets a zap', async () => {
  const host = await panel(KWANT);
  const live = (id) => host.querySelector(`[data-map-part="${id}"]`).dataset.live;
  assert.equal(live('server'), 'solid', 'risk_rule');
  assert.equal(live('site'), 'solid', 'prod_floor');
  assert.equal(live('chat'), 'faint', 'bot_read only');
  assert.equal(live('web'), undefined);
  assert.equal(host.querySelectorAll('[data-map-zap]').length, 7);
  assert.ok(host.querySelector('[data-map-part="chat"] [data-map-zap]'));
  // A part with a rule and the bot's read hatches solid.
  const mixed = map.parseMap({ parts: [{ id: 'a', name: 'A', flags: [{ kind: 'money', source: 'bot_read' }, { kind: 'secrets', source: 'risk_rule' }] }] });
  assert.equal(map.hatchOf(mixed.parts[0]), 'solid');
  // An unknown source counts as the bot's read.
  const odd = map.parseMap({ parts: [{ id: 'a', name: 'A', flags: [{ kind: 'money', source: 'guess' }] }] });
  assert.equal(map.hatchOf(odd.parts[0]), 'faint');
  // The detail says where each flag came from.
  await click(host.querySelector('[data-map-part="chat"]'));
  const why = host.querySelector('[data-map-why-live]');
  assert.equal(why.querySelector('[data-map-flag-source]').dataset.mapFlagSource, 'bot_read');
  assert.match(text(why), /The bot’s read: not checked by a rule/);
  await click(host.querySelector('[data-map-part="server"]'));
  assert.match(text(host.querySelector('[data-map-why-live]')), /From the risk rules/);
  await click(host.querySelector('[data-map-part="site"]'));
  assert.match(text(host.querySelector('[data-map-why-live]')), /From the production floor/);
  assert.equal(text(host.querySelector('[data-map-flag-chip]')), 'Production');
  // Live wires off: no hatch, no zap.
  await click(host.querySelector('[data-map-close]'));
  await click(host.querySelector('[data-map-toggle="live"]'));
  assert.equal(host.querySelector('[data-map-toggle="live"]').getAttribute('aria-checked'), 'false');
  assert.equal(host.querySelectorAll('[data-map-zap]').length, 0);
  assert.equal(live('server'), undefined);
});

test('a part reads like a sentence to a screen reader', () => {
  const t = map.parseMap(TRADING);
  const orders = t.parts.find((p) => p.id === 'orders');
  assert.equal(map.partLabel(orders, [{ name: 'Quant' }]), 'Order placer, sends live orders, live wire: money, secrets, Quant is working here');
  assert.equal(map.partLabel(orders, [], { live: false }), 'Order placer, sends live orders');
});

test('arrow keys move between parts along the wires, and every part can be reached', async () => {
  const host = await panel(KWANT);
  const web = host.querySelector('[data-map-part="web"]');
  web.focus();
  await key(web, 'ArrowRight');
  assert.equal(document.activeElement.dataset.mapPart, 'server', 'Web app -> Server');
  await key(document.activeElement, 'ArrowRight');
  assert.equal(document.activeElement.dataset.mapPart, 'router');
  await key(document.activeElement, 'ArrowDown');
  assert.equal(document.activeElement.dataset.mapPart, 'tools');
  await key(document.activeElement, 'End');
  assert.equal(document.activeElement.dataset.mapPart, 'gh');
  await key(document.activeElement, 'Home');
  assert.equal(document.activeElement.dataset.mapPart, 'web');
  // From any part, the four arrows reach every other part.
  for (const fx of [KWANT, TRADING]) {
    const p = map.parseMap(fx);
    const lay = map.layoutMap(p);
    const seen = new Set([p.parts[0].id]);
    const queue = [p.parts[0].id];
    while (queue.length) {
      const id = queue.shift();
      for (const k of ['ArrowRight', 'ArrowLeft', 'ArrowDown', 'ArrowUp']) {
        const to = map.nextPart(p, lay, id, k);
        if (to && !seen.has(to)) (seen.add(to), queue.push(to));
      }
    }
    assert.equal(seen.size, p.parts.length, `${p.project.name}: every part reachable`);
  }
});

test('clicking a part opens its detail; Esc closes it and gives focus back', async () => {
  const host = await panel(KWANT);
  const engines = host.querySelector('[data-map-part="engines"]');
  engines.focus();
  await click(engines);
  assert.equal(engines.getAttribute('aria-pressed'), 'true');
  const d = host.querySelector('[data-map-detail="engines"]');
  assert.ok(d);
  assert.match(text(d), /Folders ?src\/drivers\//);
  assert.match(text(d), /Talks to/);
  assert.match(text(d), /Working here now/);
  assert.doesNotMatch(text(d), /Last changes|Open tickets|Ask /);
  assert.equal(host.querySelector('[data-map-part="web"]').dataset.dim, '', 'non-neighbours dim');
  assert.equal(host.querySelector('[data-map-part="sandbox"]').dataset.dim, undefined, 'neighbours stay');
  document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await settle();
  assert.equal(host.querySelector('[data-map-detail]'), null);
  assert.equal(document.activeElement, engines);
});

test('a null map shows "No map yet" with Draw the map; Draw posts and the drawing state follows', async () => {
  calls.length = 0;
  const host = await panel(null);
  const empty = host.querySelector('[data-map-empty="none"]');
  assert.ok(empty);
  assert.match(text(empty), /^No map yet/);
  const draw = host.querySelector('[data-map-draw]');
  assert.equal(text(draw), 'Draw the map');
  await click(draw);
  assert.ok(calls.some((c) => c.startsWith('POST ') && c.includes('/api/spaces/sp1/dev/map/draw')));
  const drawing = host.querySelector('[data-map-drawing]');
  assert.ok(drawing, 'the drawing state shows');
  assert.equal(host.querySelector('[data-map-empty]'), null);
});

test('drawing state: the bot, what it reads, and that nothing is run', async () => {
  const host = await panel({ project: { name: 'kwant' }, drawn: { by_bot_id: 'ada' }, stale: { kind: 'drawing' }, parts: [], edges: [] });
  const d = host.querySelector('[data-map-drawing]');
  assert.equal(d.getAttribute('role'), 'status');
  assert.match(text(d), /Ada is drawing the map of kwant/);
  assert.match(text(d), /Ada reads folders, manifests and the README\. Nothing is run\./);
  // With a map already there, a redraw is a banner over it.
  m.map.mapStore._reset();
  document.body.replaceChildren();
  const again = await panel({ ...KWANT, stale: { kind: 'drawing' } });
  assert.ok(again.querySelector('[data-map-redrawing]'));
  assert.equal(parts(again).length, 16);
  assert.equal(map.mapView({ ...map.MAP_EMPTY, loaded: true, map: map.parseMap({ stale: { kind: 'drawing' } }) }, true).kind, 'drawing');
});

test('a first drawing is a placeholder map: the drawing state names stale.by_bot_id, and a 200 or a 202 from Draw both show it', async () => {
  const placeholder = { ...PLACEHOLDER, stale: { kind: 'drawing', by_bot_id: 'pixel', since: '2026-12-03T11:39:00Z' } };
  const parsed = map.parseMap(placeholder);
  assert.deepEqual(parsed.stale, { kind: 'drawing', by_bot_id: 'pixel', since: '2026-12-03T11:39:00Z' });
  assert.equal(parsed.drawn, null);
  assert.equal(map.drawingBotId(parsed), 'pixel');
  // stale.by_bot_id comes first; drawn.by_bot_id is only the fallback.
  assert.equal(map.drawingBotId(map.parseMap({ ...KWANT, stale: { kind: 'drawing', by_bot_id: 'lin' } })), 'lin');
  assert.equal(map.drawingBotId(map.parseMap({ ...KWANT, stale: { kind: 'drawing' } })), 'ada');
  let host = await panel(placeholder);
  assert.match(text(host.querySelector('[data-map-drawing]')), /^Pixel is drawing the map of kwant/);
  // No known bot: the line still says who, like the redraw banner's "A bot".
  m.map.mapStore._reset();
  document.body.replaceChildren();
  host = await panel({ ...PLACEHOLDER, stale: { kind: 'drawing', by_bot_id: null } });
  assert.match(text(host.querySelector('[data-map-drawing]')), /^A bot is drawing the map of kwant/);
  // A redraw over a stored map: the banner names the drawing bot, not the last drawing's.
  m.map.mapStore._reset();
  document.body.replaceChildren();
  host = await panel({ ...KWANT, stale: { kind: 'drawing', by_bot_id: 'lin' } });
  assert.match(text(host.querySelector('[data-map-redrawing]')), /^Lin is drawing a new map/);
  for (const status of [202, 200]) {
    m.map.mapStore._reset();
    document.body.replaceChildren();
    drawStatus = status;
    host = await panel(null);
    await click(host.querySelector('[data-map-draw]'));
    const d = host.querySelector('[data-map-drawing]');
    assert.ok(d, `${status}: the drawing state shows`);
    assert.match(text(d), /^Ada is drawing the map of kwant/, `${status}`);
  }
  drawStatus = 202;
});

test('couldn’t draw: a banner with the reason and Try again; no repo: "No map yet" with how to link one', async () => {
  const host = await panel({ project: { name: 'kwant' }, stale: { kind: 'draw_failed', why: 'Ada ran out of time reading src/server/' }, parts: [], edges: [] });
  const f = host.querySelector('[data-map-failed]');
  assert.equal(f.getAttribute('role'), 'alert');
  assert.match(text(f), /Couldn’t draw the map: Ada ran out of time reading src\/server\/\./, 'the reason gets its full stop');
  assert.ok(host.querySelector('[data-map-retry]'));
  assert.equal(host.querySelector('[data-map-draw]'), null, 'Try again is the one action, no second Draw under it');
  m.map.mapStore._reset();
  document.body.replaceChildren();
  const none = await panel(null, { hasRepo: false });
  assert.match(text(none.querySelector('[data-map-empty="no_repo"]')), /Maps show up once there’s a repo\. Link a repo from Dev mode in the sidebar\./);
});

test('phone: two columns, no wires, each part says what it calls; the detail is a bottom sheet', async () => {
  const host = await panel(TRADING, { phone: true });
  assert.equal(host.querySelector('[data-map-wires]'), null);
  assert.equal(text(host.querySelector('[data-map-part="feed"] [data-map-wireline]')), '→ Strategy');
  assert.equal(text(host.querySelector('[data-map-part="orders"] [data-map-wireline]')), '→ Exchange API, Trade log, Telegram alerts');
  await click(host.querySelector('[data-map-part="orders"]'));
  const sheet = host.querySelector('[data-map-sheet]');
  assert.equal(sheet.getAttribute('role'), 'dialog');
  assert.ok(sheet.querySelector('[data-map-detail="orders"]'));
  document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await settle();
  assert.equal(host.querySelector('[data-map-sheet]'), null);
});

test('the Dev desk shows Map between Building and Worktrees with a New tag; a server without the route shows no tab', async () => {
  const desk = async () => {
    m.deskStore._reset();
    localStorage.setItem('kwnt.dev.intro.sp1', '1');
    m.devStore.set('sp1', m.parseDevMode({ on: true, repo: 'alexsergivan/kwant', branch: 'main' }));
    return render(h(m.DevDeskView, { spaceId: 'sp1', spaceName: 'kwant', now: NOW, bots: BOTS }));
  };
  mapRoute = true;
  getBody = { map: KWANT };
  localStorage.clear();
  let host = await desk();
  const tab = host.querySelector('[data-dev-tab="map"]');
  assert.ok(tab);
  assert.ok(tab.querySelector('[data-new-tag="dev-map"]'), 'ink New tag');
  await click(tab);
  assert.equal(tab.getAttribute('aria-selected'), 'true');
  // React 19 holds a Suspense reveal up to 300 ms after its fallback shows; wait for the lazy Map panel.
  await until(() => parts(host).length > 0);
  assert.equal(parts(host).length, 16);
  assert.equal(tab.querySelector('[data-new-tag="dev-map"]')?.dataset.leaving ?? '', '', 'seen once opened');
  mounted.pop()();
  m.map.mapStore._reset();
  mapRoute = false;
  host = await desk();
  assert.equal(host.querySelector('[data-dev-tab="map"]'), null);
  mapRoute = true;
});

// ---------------------------------------------------------------------------------------------------------------
// B2a (project-map-linked-ui): add a folder to a project from the Map tab.

const TEAM = [
  { id: 'b-quant', name: 'Quant', role: 'Quant Engineer' },
  { id: 'b-bea', name: 'Bea', role: 'Backend Engineer' },
];
const linkOf = (j, id) => j.deps.links.find((l) => l.id === id);

test('a link box: Add when it can be added, why_not verbatim when it can’t, a Linked chip once linked; git repos keep the later line', async () => {
  const t = structuredClone(TRADING);
  const host = await panel(t, { team: TEAM });
  const core = host.querySelector('[data-map-dep="link:engine-core"]');
  const add = core.querySelector('button[data-map-add="engine-core"]');
  assert.ok(add, 'Add to this project');
  assert.equal(text(add), 'Add to this project');
  assert.match(add.className, /h-8/, '32 px on a desktop');
  assert.equal(core.querySelectorAll('button button').length, 0, 'no button inside a button');
  assert.equal(core.querySelector('[data-map-later], [data-map-cant]'), null);
  const ind = host.querySelector('[data-map-dep="link:indicators"]');
  assert.equal(ind.querySelector('[data-map-add]'), null, 'a git repo has no Add');
  assert.equal(text(ind.querySelector('[data-map-later]')), 'Adding it to this project comes in a later version.');
  assert.equal(core.style.height, '136px', 'the row grows for the button');
  mounted.pop()();
  document.body.replaceChildren();

  // can_add false: the server's why_not, word for word, and no button.
  const no = structuredClone(TRADING);
  Object.assign(linkOf(no, 'engine-core'), { can_add: false, why_not: 'This folder is inside your home folder’s Library, which kwant doesn’t share.' });
  const h2 = await panel(no);
  const c2 = h2.querySelector('[data-map-dep="link:engine-core"]');
  assert.equal(c2.querySelector('[data-map-add]'), null);
  assert.equal(text(c2.querySelector('[data-map-cant]')), 'This folder is inside your home folder’s Library, which kwant doesn’t share.');
  mounted.pop()();
  document.body.replaceChildren();

  // Linked: a Linked chip, no Add.
  const h3 = await panel(structuredClone(AFTER_ADD));
  const c3 = h3.querySelector('[data-map-dep="link:engine-core"]');
  assert.equal(text(c3.querySelector('[data-map-linked-chip]')), 'Linked');
  assert.equal(c3.querySelector('[data-map-add]'), null);
});

test('phone: Add and Remove are at least 44 px', async () => {
  const host = await panel(structuredClone(TRADING), { phone: true });
  assert.match(host.querySelector('[data-map-add="engine-core"]').className, /min-h-\[44px\]/);
  mounted.pop()();
  document.body.replaceChildren();
  const h2 = await panel(structuredClone(AFTER_ADD), { phone: true });
  assert.match(h2.querySelector('[data-map-linked-remove="engine-core"]').className, /min-h-\[44px\]/);
  const region = h2.querySelector('.kw-dm-ph-region[data-linked]');
  assert.ok(region, 'the linked region stacks under the main one');
  assert.deepEqual([...region.querySelectorAll('[data-map-part]')].map((p) => p.dataset.mapPart), ['book', 'pos', 'client']);
});

test('Add opens a dialog that says bots will read the folder; Add posts {link_id}, re-reads the map, and toasts with Undo', async () => {
  linkedReply = (method) => (method === 'POST' ? [200, { map: structuredClone(AFTER_ADD) }] : [404, {}]);
  const host = await panel(structuredClone(TRADING), { team: TEAM });
  await click(host.querySelector('[data-map-add="engine-core"]'));
  const dlg = document.querySelector('[data-map-add-dialog="engine-core"]');
  assert.ok(dlg, 'the dialog is open');
  const role = dlg.closest('[role="dialog"]');
  assert.ok(role, 'role=dialog');
  assert.equal(role.getAttribute('aria-labelledby'), 'kw-dm-add-title');
  assert.equal(text(document.getElementById('kw-dm-add-title')), 'Add engine-core to trading-bot?');
  assert.equal(text(dlg.querySelector('[data-map-add-lead]')), 'Bots on Claude Code and Codex will be able to read ~/dev/engine-core, in the same turns as trading-bot.');
  assert.equal(dlg.querySelector('[data-map-add-lead] b').textContent, 'read');
  assert.equal(text(dlg.querySelector('[data-map-add-team]')), 'On the trading-bot team: Quant and Bea');
  assert.equal(text(dlg.querySelector('h3')), 'Same rules as trading-bot');
  const rules = text(dlg.querySelector('[data-map-add-rules]'));
  assert.match(rules, /They read and search its files/);
  assert.match(rules, /They change files only in trading-bot’s own folder/);
  assert.match(rules, /Changing files in engine-core comes in a later version/);
  assert.match(text(dlg), /Remove it any time from the map\. Removing never deletes the folder\./);
  assert.doesNotMatch(text(dlg), /212|3\.2|dirty|\.env/, 'no peek or git facts');
  assert.equal(text(dlg.querySelector('[data-map-add-cancel]')), 'Not now');
  assert.equal(document.activeElement, dlg.querySelector('[data-map-add-confirm]'), 'focus starts on the primary');
  await click(dlg.querySelector('[data-map-add-confirm]'));
  await settle();
  assert.ok(calls.includes('POST /api/spaces/sp1/dev/map/linked'), calls.join('\n'));
  assert.deepEqual(bodies[0], { link_id: 'engine-core' });
  assert.ok(calls.lastIndexOf('GET /api/spaces/sp1/dev/map') > calls.indexOf('POST /api/spaces/sp1/dev/map/linked'), 're-reads the map');
  assert.equal(document.querySelector('[data-map-add-dialog]'), null, 'the dialog closes');
  const toast = document.querySelector('[data-map-toast]');
  assert.equal(text(toast.querySelector('b')), 'engine-core added to trading-bot');
  assert.equal(text(toast.querySelector('small')), 'Bots on Claude Code and Codex can read it now.');
  assert.equal(text(toast.querySelector('[data-map-toast-undo]')), 'Undo');
  assert.equal(text(document.querySelector('[data-map-live]')), 'engine-core added to trading-bot. Bots on Claude Code and Codex can read it now.');
  // Undo = DELETE the new folder.
  linkedReply = (method, u) => (method === 'DELETE' && u.includes('/dev/map/linked/engine-core') ? [200, { map: structuredClone(TRADING) }] : [404, {}]);
  await click(toast.querySelector('[data-map-toast-undo]'));
  await settle();
  assert.ok(calls.includes('DELETE /api/spaces/sp1/dev/map/linked/engine-core'), calls.join('\n'));
  assert.equal(document.querySelector('[data-map-linked]'), null, 'the region is gone again');
});

test('Not now closes the dialog without a call; with no known team there is no team line', async () => {
  const host = await panel(structuredClone(TRADING));
  const add = host.querySelector('[data-map-add="engine-core"]');
  await click(add);
  assert.match(text(document.querySelector('[data-map-add-lead]')), /^Bots on Claude Code and Codex will be able to read/);
  assert.equal(document.querySelector('[data-map-add-team]'), null);
  await click(document.querySelector('[data-map-add-cancel]'));
  assert.equal(document.querySelector('[data-map-add-dialog]'), null);
  assert.equal(calls.filter((c) => c.startsWith('POST')).length, 0);
  assert.equal(document.activeElement, add, 'focus goes back to Add');
});

test('a 422 cant_add shows its line in the dialog, with no toast', async () => {
  linkedReply = () => [422, { code: 'cant_add', error: 'That folder is the project’s own folder.' }];
  const host = await panel(structuredClone(TRADING), { team: TEAM });
  await click(host.querySelector('[data-map-add="engine-core"]'));
  await click(document.querySelector('[data-map-add-confirm]'));
  await settle();
  const err = document.querySelector('[data-map-add-error]');
  assert.ok(err, 'the line is in the dialog');
  assert.equal(err.getAttribute('role'), 'alert');
  assert.equal(text(err), 'That folder is the project’s own folder.');
  assert.ok(document.querySelector('[data-map-add-dialog]'), 'the dialog stays open');
  assert.equal(document.querySelector('[data-map-toast]'), null, 'no toast');
  assert.equal(document.querySelector('[data-map-add-confirm]').disabled, false, 'Add can be pressed again');
  assert.ok(calls.lastIndexOf('GET /api/spaces/sp1/dev/map') > calls.indexOf('POST /api/spaces/sp1/dev/map/linked'), 'a refusal re-reads the map (stale tab)');
});

test('the linked region renders from project.folders: teal dashed region, name, path, Linked, Remove; its parts sit inside it', async () => {
  const host = await panel(structuredClone(AFTER_ADD));
  const head = host.querySelector('[data-map-linked="engine-core"]');
  assert.ok(head);
  assert.deepEqual(
    [...head.querySelector('.kw-dm-lk-row').children].map((c) => text(c)).filter(Boolean),
    ['engine-core', '~/dev/engine-core', 'Linked', 'Remove'],
  );
  assert.equal(head.querySelector('[data-map-linked-remove]').getAttribute('aria-label'), 'Remove engine-core from this project');
  assert.equal(head.getAttribute('role'), 'group');
  const bg = host.querySelector('.kw-dm-region[data-linked]');
  assert.ok(bg && bg.getAttribute('aria-hidden') === 'true');
  const top = parseFloat(bg.style.top);
  const bottom = top + parseFloat(bg.style.height);
  for (const id of ['book', 'pos', 'client']) {
    const p = host.querySelector(`[data-map-part="${id}"]`);
    assert.ok(p.hasAttribute('data-linked'));
    assert.match(p.getAttribute('aria-label'), /, in engine-core$/);
    const y = parseFloat(p.style.top);
    assert.ok(y > top && y < bottom, `${id} is inside the region`);
  }
  // Tab order: main parts, then the linked folder's, then the outside services.
  assert.deepEqual(parts(host).map((p) => p.dataset.mapPart).slice(8, 11), ['book', 'pos', 'client']);
  // Cross-folder wires show only while one end is selected.
  const cross = () => [...host.querySelectorAll('[data-wire]')].map((w) => w.dataset.wire).filter((w) => ['engine>book', 'risk>pos', 'orders>client'].includes(w));
  assert.deepEqual(cross(), []);
  await click(host.querySelector('[data-map-part="engine"]'));
  assert.deepEqual(cross(), ['engine>book']);
});

test('a linked folder with no parts yet says so until the next drawing', async () => {
  const j = structuredClone(AFTER_ADD);
  j.parts = j.parts.filter((p) => p.folder_id !== 'engine-core');
  j.edges = j.edges.filter((e) => !['book', 'pos', 'client'].includes(e.from) && !['book', 'pos', 'client'].includes(e.to));
  const host = await panel(j);
  assert.equal(text(host.querySelector('[data-map-linked-empty]')), map.notDrawnLine('engine-core'));
  // Mira F2: the region's next step is a drawing; the empty region is tall enough for it.
  const redraw = host.querySelector('[data-map-linked-draw="engine-core"]');
  assert.ok(redraw, 'Redraw the map is offered');
  assert.equal(text(redraw), 'Redraw the map');
  assert.equal(parseFloat(host.querySelector('.kw-dm-region[data-linked]').style.height), map.L.LINK_EMPTY_H);
  calls.length = 0;
  await click(redraw);
  await settle();
  assert.ok(calls.some((c) => c.startsWith('POST ') && c.includes('/api/spaces/sp1/dev/map/draw')), calls.join('\n'));
  // A drawn region has no Redraw button.
  const drawn = await panel(structuredClone(AFTER_ADD));
  assert.ok(drawn.querySelector('[data-map-linked="engine-core"]'));
  assert.equal(drawn.querySelector('[data-map-linked-draw]'), null);
});

test('a part in a linked folder names the folder in its detail', async () => {
  const host = await panel(structuredClone(AFTER_ADD));
  await click(host.querySelector('[data-map-part="book"]'));
  assert.match(text(document.querySelector('[data-map-detail="book"]')), /Folders in engine-core/);
  await click(host.querySelector('[data-map-part="engine"]'));
  assert.doesNotMatch(text(document.querySelector('[data-map-detail="engine"]')), /Folders in/);
});

test('Remove is one press: DELETE, re-read, toast "The folder stays on your computer." and Undo posts {path}', async () => {
  linkedReply = (method) => (method === 'DELETE' ? [200, { map: structuredClone(TRADING) }] : [404, {}]);
  const host = await panel(structuredClone(AFTER_ADD));
  await click(host.querySelector('[data-map-linked-remove="engine-core"]'));
  await settle();
  assert.equal(document.querySelector('[role="dialog"]'), null, 'no dialog');
  assert.ok(calls.includes('DELETE /api/spaces/sp1/dev/map/linked/engine-core'), calls.join('\n'));
  assert.equal(host.querySelector('[data-map-linked]'), null);
  const toast = document.querySelector('[data-map-toast]');
  assert.equal(text(toast.querySelector('b')), 'engine-core removed from trading-bot');
  assert.equal(text(toast.querySelector('small')), 'The folder stays on your computer.');
  assert.equal(document.activeElement, host.querySelector('[data-map-dep="link:engine-core"] [data-map-dep-main]'), 'focus goes to its box');
  linkedReply = (method) => (method === 'POST' ? [200, { map: structuredClone(AFTER_ADD) }] : [404, {}]);
  await click(toast.querySelector('[data-map-toast-undo]'));
  await settle();
  assert.deepEqual(bodies.at(-1), { path: '~/dev/engine-core' });
  assert.ok(host.querySelector('[data-map-linked="engine-core"]'), 'added back');
});

test('a folder that’s gone: an amber "Folder missing" card with missing_why verbatim and Remove, no Find it, no parts', async () => {
  const j = structuredClone(AFTER_ADD);
  Object.assign(j.project.folders[1], { exists: false, missing_why: '~/dev/engine-core isn’t there any more. It may have moved or been renamed.' });
  for (const p of j.parts) if (p.folder_id === 'engine-core') p.folder_missing = true;
  for (const phone of [false, true]) {
    const host = await panel(structuredClone(j), { phone });
    const card = host.querySelector('[data-map-linked="engine-core"]');
    assert.ok(card.hasAttribute('data-missing'));
    assert.equal(text(card.querySelector('[data-map-missing-chip]')), 'Folder missing');
    assert.equal(text(card.querySelector('[data-map-missing-why]')), '~/dev/engine-core isn’t there any more. It may have moved or been renamed.');
    assert.ok(card.querySelector('[data-map-linked-remove="engine-core"]'));
    assert.doesNotMatch(text(card), /Find it/);
    assert.equal(host.querySelector('[data-map-part="book"]'), null, 'its parts aren’t drawn');
    mounted.pop()();
    document.body.replaceChildren();
  }
});

test('a server that answers the map route with a web page (200, not JSON) hides the tab, like a 404; a real JSON null is still "no map yet"', async () => {
  mapHtml = true;
  try {
    await m.map.mapStore.load('sp1');
    const d = m.map.mapStore.get('sp1');
    assert.equal(d.missing, true, 'an HTML 200 is a server without the map route');
    assert.equal(d.map, null);
    assert.equal(d.error, null);
    await assert.rejects(m.map.mapApi.draw('sp1', null), (e) => e instanceof m.map.MapError && e.code === 'no_route' && e.status === 200);
    m.deskStore._reset();
    localStorage.setItem('kwnt.dev.intro.sp1', '1');
    m.devStore.set('sp1', m.parseDevMode({ on: true, repo: 'alexsergivan/kwant', branch: 'main' }));
    m.map.mapStore._reset();
    const host = await render(h(m.DevDeskView, { spaceId: 'sp1', spaceName: 'kwant', now: NOW, bots: BOTS }));
    assert.equal(host.querySelector('[data-dev-tab="map"]'), null, 'no Map tab with a Draw button that can never work');
  } finally {
    mapHtml = false;
  }
  m.map.mapStore._reset();
  for (const body of [null, { map: null }]) {
    getBody = body;
    m.map.mapStore._reset();
    await m.map.mapStore.load('sp1');
    const d = m.map.mapStore.get('sp1');
    assert.equal(d.missing, false, `JSON ${JSON.stringify(body)} is a server with the route`);
    assert.equal(d.loaded, true);
    assert.equal(d.map, null);
    assert.equal(d.error, null);
    assert.equal(m.map.mapView(d, true).kind, 'none');
  }
  getBody = { map: null };
});

// map-tab-says-read-partly (Radar sweep 67 pick 3): the server stores `read_partly: [{folder_id, limits}]` for a linked
// folder it read only in part (src/server/dev/map/draw.rs); the Map tab says so under that folder.
const withReadPartly = (rp) => ({ ...structuredClone(AFTER_ADD), read_partly: rp });

test('parseMap reads read_partly per linked folder; a map without it, or with a malformed one, has none and does not throw', () => {
  const a = map.parseMap(withReadPartly([{ folder_id: 'a', limits: ['time'] }]));
  assert.deepEqual(map.readPartlyOf(a, 'a'), ['time']);
  assert.equal(map.readPartlyOf(a, 'b'), null);
  assert.deepEqual(map.readPartlyOf(map.parseMap(withReadPartly([{ folder_id: 'engine-core', limits: ['time', 'paths'] }])), 'engine-core'), ['time', 'paths']);
  // An older server sends no field: no notice.
  assert.equal(map.readPartlyOf(map.parseMap(structuredClone(AFTER_ADD)), 'engine-core'), null);
  // Malformed: not an array, an entry without folder_id, limits not a list or empty.
  for (const rp of ['engine-core', { 'engine-core': ['time'] }, [null, 7, { limits: ['time'] }], [{ folder_id: 'engine-core' }], [{ folder_id: 'engine-core', limits: [] }], [{ folder_id: 'engine-core', limits: 'time' }]]) {
    let parsed;
    assert.doesNotThrow(() => (parsed = map.parseMap(withReadPartly(rp))), JSON.stringify(rp));
    assert.ok(parsed, JSON.stringify(rp));
    assert.equal(map.readPartlyOf(parsed, 'engine-core'), null, JSON.stringify(rp));
  }
});

test('readPartlyLine says only part of the folder was read and what may be missing, with the reason from limits', () => {
  const tail = ', so some of its files and links may be missing.';
  assert.equal(map.readPartlyLine(['time']), `Only part of this folder was read (listing stopped after a time limit)${tail}`);
  assert.equal(map.readPartlyLine(['paths']), `Only part of this folder was read (it has more files than can be listed)${tail}`);
  assert.equal(map.readPartlyLine(['time', 'paths']), `Only part of this folder was read (listing stopped after a time limit, and it has more files than can be listed)${tail}`);
  // A limit this app doesn't know yet still gets the plain line.
  assert.equal(map.readPartlyLine(['soon']), `Only part of this folder was read${tail}`);
});

// map-tree-limit-says-why (Rigel F1 on #2562): "tree" means git couldn't list the linked repo's files at all, so none of it
// was read. It gets its own sentence, not "Only part…", and no "after the next drawing" line under it.
const TREE_LINE = 'kwant couldn’t list this folder’s files with git, so none of it was read.';
const emptyLinked = (rp) => {
  const j = withReadPartly(rp);
  j.parts = j.parts.filter((p) => p.folder_id !== 'engine-core');
  j.edges = j.edges.filter((e) => !['book', 'pos', 'client'].includes(e.from) && !['book', 'pos', 'client'].includes(e.to));
  return j;
};

test('readPartlyLine: the "tree" limit says none of the folder was read, whatever other limits come with it', () => {
  assert.equal(map.readPartlyLine(['tree']), TREE_LINE);
  assert.equal(map.readPartlyLine(['time', 'tree']), TREE_LINE);
  assert.equal(map.readPartlyLine(['tree', 'paths', 'tree']), TREE_LINE);
  assert.doesNotMatch(map.readPartlyLine(['tree']), /Only part|after the next drawing/);
});

test('a linked folder git could not list shows one line: the "tree" sentence, no "next drawing" line, same height as an empty folder', async () => {
  for (const phone of [false, true]) {
    document.body.replaceChildren();
    const host = await panel(emptyLinked([{ folder_id: 'engine-core', limits: ['tree'] }]), { phone });
    const head = host.querySelector('[data-map-linked="engine-core"]');
    const line = head.querySelector('[data-map-read-partly="engine-core"]');
    assert.ok(line, `phone=${phone}: the line sits in the folder head`);
    assert.equal(text(line), TREE_LINE, `phone=${phone}`);
    assert.equal(head.querySelector('[data-map-linked-empty]'), null, `phone=${phone}: no "after the next drawing" line`);
    assert.doesNotMatch(text(head), /Only part of this folder|after the next drawing/, `phone=${phone}`);
    assert.ok(head.querySelector('[data-map-linked-draw="engine-core"]'), `phone=${phone}: Redraw the map stays`);
    if (!phone) assert.equal(parseFloat(host.querySelector('.kw-dm-region[data-linked]').style.height), map.L.LINK_EMPTY_H, 'its line takes the next-drawing line\'s place');
  }
});

test('every other linked folder reads as before: an empty one keeps its next-drawing line, time and paths keep theirs', async () => {
  for (const phone of [false, true]) {
    for (const limits of [null, ['time'], ['paths'], ['time', 'paths']]) {
      document.body.replaceChildren();
      const host = await panel(emptyLinked(limits ? [{ folder_id: 'engine-core', limits }] : []), { phone });
      const head = host.querySelector('[data-map-linked="engine-core"]');
      const what = `phone=${phone} limits=${JSON.stringify(limits)}`;
      assert.equal(text(head.querySelector('[data-map-linked-empty]')), map.notDrawnLine('engine-core'), what);
      const line = head.querySelector('[data-map-read-partly]');
      if (limits) assert.equal(text(line), map.readPartlyLine(limits), what);
      else assert.equal(line, null, what);
      if (!phone) {
        const region = host.querySelector('.kw-dm-region[data-linked]');
        const w = parseFloat(region.style.width);
        assert.equal(parseFloat(region.style.height), map.L.LINK_EMPTY_H + (limits ? map.readPartlyH(map.readPartlyLine(limits), w) : 0), what);
      }
    }
  }
});

test('a linked folder read only in part shows one muted line under its head, and its parts move down to make room', async () => {
  const before = await panel(structuredClone(AFTER_ADD));
  assert.equal(before.querySelector('[data-map-read-partly]'), null, 'no field: no line');
  const plainTop = parseFloat(before.querySelector('[data-map-part="book"]').style.top);
  const plainH = parseFloat(before.querySelector('.kw-dm-region[data-linked]').style.height);
  document.body.replaceChildren();
  const host = await panel(withReadPartly([{ folder_id: 'engine-core', limits: ['time'] }, { folder_id: 'not-linked', limits: ['paths'] }]));
  const lines = [...host.querySelectorAll('[data-map-read-partly]')];
  assert.equal(lines.length, 1, 'only the linked folder gets a line');
  assert.equal(lines[0].dataset.mapReadPartly, 'engine-core');
  assert.ok(host.querySelector('[data-map-linked="engine-core"]').contains(lines[0]), 'the line sits in the folder head');
  assert.equal(text(lines[0]), map.readPartlyLine(['time']));
  const top = parseFloat(host.querySelector('[data-map-part="book"]').style.top);
  assert.ok(top > plainTop, 'its parts start under the line');
  assert.equal(parseFloat(host.querySelector('.kw-dm-region[data-linked]').style.height) - plainH, top - plainTop, 'the region grows by the same amount');
});

test('phone: the read-partly line shows under the linked folder head', async () => {
  const host = await panel(withReadPartly([{ folder_id: 'engine-core', limits: ['paths'] }]), { phone: true });
  const line = host.querySelector('.kw-dm-ph-region [data-map-read-partly="engine-core"]');
  assert.ok(line);
  assert.equal(text(line), map.readPartlyLine(['paths']));
});

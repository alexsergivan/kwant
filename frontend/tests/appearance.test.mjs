// new-look-foundation (PR A): the appearance rule lives twice, in index.html's inline script (before the first
// paint) and in src/appearance.ts (after React mounts, and when a setting changes). This runs the real script in a
// sandbox over a matrix and checks both write the same <html> attributes. It also checks look.css is up to date
// with look.json, and that the theme colours Tailwind uses are backed by the --kw-* vars.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { loadBundled } from './bundle.mjs';

const here = (p) => fileURLToPath(new URL(p, import.meta.url));
const html = readFileSync(here('../index.html'), 'utf8');
const script = /<script>\s*([\s\S]*?)<\/script>/.exec(html)[1];
const m = await loadBundled(`export * from './src/appearance.ts';`);

function runScript({ lightReady, saved, search = '', session = null, systemLight = false, rm = false, rt = false }) {
  const attrs = {};
  const store = { 'kwant:theme-override': session };
  let meta = null;
  const ctx = {
    document: {
      documentElement: { setAttribute: (k, v) => (attrs[k] = v) },
      querySelector: () => ({ setAttribute: (_k, v) => (meta = v) }),
    },
    localStorage: { getItem: () => (saved === undefined ? null : saved) },
    sessionStorage: {
      getItem: (k) => store[k] ?? null,
      setItem: (k, v) => (store[k] = v),
      removeItem: (k) => (store[k] = null),
    },
    location: { search },
    window: {
      matchMedia: (q) => ({
        matches: (q.includes('color-scheme: light') && systemLight) || (q.includes('reduced-motion') && rm) || (q.includes('reduced-transparency') && rt),
      }),
    },
  };
  vm.runInNewContext(script.replace(/LIGHT_READY = (?:true|false)/, `LIGHT_READY = ${lightReady}`), ctx);
  return { attrs, meta, override: store['kwant:theme-override'] };
}

test('index.html ships with Light on (D7): new-look-calm-pass passed the light coverage check on all 5 core screens', () => {
  assert.match(script, /LIGHT_READY = true/);
  assert.equal(runScript({ lightReady: true, saved: '{"theme":"light"}' }).attrs['data-theme'], 'light');
  assert.equal(runScript({ lightReady: true, saved: '{}', systemLight: true }).attrs['data-theme'], 'light', 'System follows the computer');
  // Held back (the switch off), Light only shows through ?theme=light:
  assert.equal(runScript({ lightReady: false, saved: '{"theme":"light"}' }).attrs['data-theme'], 'dark');
  assert.equal(runScript({ lightReady: false, saved: '{}', systemLight: true }).attrs['data-theme'], 'dark', 'System is dark for now');
  assert.equal(runScript({ lightReady: false, saved: '{}', search: '?theme=light' }).attrs['data-theme'], 'light', '?theme=light always works');
});

test('the inline script and resolveAppearance agree on every combination', () => {
  const saves = [
    undefined,
    'not json',
    '{}',
    '{"theme":"light","textSize":115,"reduceMotion":true,"blur":false,"shine":false,"moreDetail":true}',
    '{"theme":"dark","textSize":90}',
    '{"theme":"system","textSize":120,"blur":"yes"}',
  ];
  const urls = [
    ['', null],
    ['?theme=light', null],
    ['?a=1&theme=dark', null],
    ['?theme=system', 'light'],
    ['', 'light'],
    ['?theme=purple', null],
  ];
  let n = 0;
  for (const lightReady of [false, true])
    for (const saved of saves)
      for (const [search, session] of urls)
        for (const systemLight of [false, true])
          for (const rm of [false, true])
            for (const rt of [false, true]) {
              const got = runScript({ lightReady, saved, search, session, systemLight, rm, rt });
              let parsed = {};
              try {
                parsed = JSON.parse(saved ?? '{}') ?? {};
              } catch {}
              const o = got.override === 'light' || got.override === 'dark' ? got.override : null;
              const r = m.resolveAppearance(m.normalizeAppearance(parsed), { lightReady, systemLight, systemReducedMotion: rm, systemReducedTransparency: rt, override: o });
              const want = {
                'data-light-ready': lightReady ? '1' : '0',
                'data-theme': r.theme,
                'data-motion': r.motion,
                'data-blur': r.blur,
                'data-shine': r.shine,
                'data-text-size': r.textSize,
                'data-detail': r.detail,
              };
              const label = JSON.stringify({ lightReady, saved, search, session, systemLight, rm, rt });
              assert.deepEqual(got.attrs, want, label);
              assert.equal(got.meta, m.THEME_COLOR[r.theme], label);
              n++;
            }
  assert.equal(n, 2 * 6 * 6 * 8);
});

test('?theme= holds for the tab and ?theme=system clears it', () => {
  assert.equal(runScript({ lightReady: false, saved: '{}', search: '?theme=light' }).override, 'light');
  assert.equal(runScript({ lightReady: false, saved: '{}', search: '?theme=system', session: 'light' }).override, null);
  assert.equal(runScript({ lightReady: false, saved: '{}', session: 'light' }).attrs['data-theme'], 'light');
});

test('normalizeAppearance keeps good values and defaults the rest', () => {
  assert.deepEqual(m.normalizeAppearance(null), m.DEFAULT_APPEARANCE);
  assert.deepEqual(m.normalizeAppearance({ theme: 'sepia', textSize: 200, blur: 0 }), m.DEFAULT_APPEARANCE);
  assert.equal(m.normalizeAppearance({ textSize: 115 }).textSize, 115);
});

test('look.css is generated from look.json and up to date', () => {
  execFileSync(process.execPath, [here('../scripts/build-look.mjs'), '--check'], { stdio: 'pipe' });
  const css = readFileSync(here('../src/styles/generated/look.css'), 'utf8');
  for (const sel of [':root,[data-theme="dark"]{', '[data-theme="light"]{', '[data-motion="reduce"]{', '[data-blur="off"]{', '[data-shine="off"]{'])
    assert.ok(css.includes(sel), sel);
});

test('Tailwind colours that flip with the theme are backed by --kw-* vars', async () => {
  const cfg = (await import(here('../tailwind.config.js'))).default;
  const c = cfg.theme.extend?.colors ?? cfg.theme.colors;
  for (const fam of ['zinc', 'sky', 'rose', 'amber', 'teal'])
    for (const s of ['50', '500', '950']) assert.equal(c[fam][s], `rgb(var(--kw-${fam}-${s}) / <alpha-value>)`, `${fam}-${s}`);
  assert.match(c.black, /var\(--kw-black\)/);
  for (const k of ['canvas', 'panel', 'raised', 'sunken', 'overlay', 'ink', 'ink2', 'muted', 'focus']) assert.match(String(c[k]), /var\(--kw-/, k);
  assert.match(String(c.accent.DEFAULT), /var\(--kw-accent-rgb\)/);
  assert.match(String(c.accent.tint), /var\(--kw-accent-soft-rgb\)/);
});

// new-look-calm-pass (A2): Mira's S1-S4 from new-look-foundation/design-check.md.
test('S1: the Right now line under Theme says what is on and why', () => {
  const env = { lightReady: true, systemLight: false, systemReducedMotion: false, systemReducedTransparency: false, override: null };
  const a = m.normalizeAppearance({});
  assert.equal(m.themeNowLine(a, env), 'Now Dark, because your computer is set to dark.');
  assert.equal(m.themeNowLine(a, { ...env, systemLight: true }), 'Now Light, because your computer is set to light.');
  assert.equal(m.themeNowLine({ ...a, theme: 'light' }, env), 'Now Light, because you picked it.');
  assert.equal(m.themeNowLine(a, { ...env, override: 'light' }), "Now Light, because this tab's address asks for it.");
  assert.equal(m.themeNowLine(a, { ...env, lightReady: false }), null, 'the Light-is-on-its-way line says it');
});

test('S2-S4: words for text size, one card with dividers, switches show what the system already does', async () => {
  const ui = await loadBundled(`
    import { renderToStaticMarkup } from 'react-dom/server.browser';
    import { createElement } from 'react';
    import { AppearanceSettings } from './src/components/AppearanceSettings.tsx';
    export const render = () => renderToStaticMarkup(createElement(AppearanceSettings, { legendClass: 'x' }));
  `);
  const prev = globalThis.matchMedia;
  try {
    globalThis.matchMedia = (q) => ({ matches: /reduced-(motion|transparency)/.test(q), addEventListener() {}, removeEventListener() {} });
    const html = ui.render();
    assert.match(html, />Small<.*>Default<.*>Large</s);
    assert.match(html, /Small 90%, Default 100%, Large 115%\./);
    assert.match(html, /data-appearance-card[^>]*|class="rounded-xl border border-hairline bg-raised divide-y divide-hairline"/);
    assert.equal((html.match(/data-setting-row/g) || []).length, 6);
    assert.doesNotMatch(html.split('data-appearance-card')[1], /data-setting-row[^>]*class="[^"]*border/, 'rows have no border of their own');
    const motion = /<div[^>]*data-setting-row[^>]*data-by-system[^>]*>.*?Reduce motion.*?<\/button>/s.exec(html)?.[0] ?? '';
    assert.match(motion, /Your system already does this\./);
    assert.match(motion, /aria-checked="true"/);
    const blur = html.slice(html.indexOf('kw-blur-label') - 400, html.indexOf('kw-blur-label') + 900);
    assert.match(blur, /Your system already does this\./);
    assert.match(blur, /aria-checked="false"/);
  } finally {
    globalThis.matchMedia = prev;
  }
});

test('S-1: picking a theme ends the tab\'s ?theme override; other changes keep it', () => {
  const mem = (init = {}) => {
    const s = { ...init };
    return { getItem: (k) => (k in s ? s[k] : null), setItem: (k, v) => { s[k] = String(v); }, removeItem: (k) => { delete s[k]; }, s };
  };
  const ls = mem({ 'kwant:appearance': '{"theme":"system"}' });
  const ss = mem({ 'kwant:theme-override': 'light' });
  const saved = { localStorage: globalThis.localStorage, sessionStorage: globalThis.sessionStorage };
  Object.defineProperty(globalThis, 'localStorage', { value: ls, configurable: true });
  Object.defineProperty(globalThis, 'sessionStorage', { value: ss, configurable: true });
  try {
    m.saveAppearance({ ...m.readAppearance(), textSize: 115 });
    assert.equal(ss.s['kwant:theme-override'], 'light', 'a text-size change keeps the override');
    m.saveAppearance({ ...m.readAppearance(), theme: 'dark' });
    assert.equal(ss.s['kwant:theme-override'], undefined, 'picking Dark ends it');
    assert.equal(JSON.parse(ls.s['kwant:appearance']).theme, 'dark');
  } finally {
    Object.defineProperty(globalThis, 'localStorage', { value: saved.localStorage, configurable: true });
    Object.defineProperty(globalThis, 'sessionStorage', { value: saved.sessionStorage, configurable: true });
  }
});

// theme-repick-ends-override (Rigel's "Edge on S-1" on new-look-calm-pass): saved System or Dark, opened through a
// ?theme=light link. Clicking your own theme, the one already highlighted, must end the override too.
test('re-picking the saved theme ends the tab\'s ?theme override; a text-size save still keeps it', () => {
  const mem = (init = {}) => {
    const s = { ...init };
    return { getItem: (k) => (k in s ? s[k] : null), setItem: (k, v) => { s[k] = String(v); }, removeItem: (k) => { delete s[k]; }, s };
  };
  const ls = mem({ 'kwant:appearance': '{"theme":"system"}' });
  const ss = mem({ 'kwant:theme-override': 'light' });
  const saved = { localStorage: globalThis.localStorage, sessionStorage: globalThis.sessionStorage };
  Object.defineProperty(globalThis, 'localStorage', { value: ls, configurable: true });
  Object.defineProperty(globalThis, 'sessionStorage', { value: ss, configurable: true });
  try {
    m.saveAppearance({ ...m.readAppearance(), textSize: 90 });
    assert.equal(ss.s['kwant:theme-override'], 'light', 'a text-size save keeps the override');
    m.saveAppearance({ ...m.readAppearance(), theme: 'system' }, { themePicked: true });
    assert.equal(ss.s['kwant:theme-override'], undefined, 'picking System again (already saved) ends it');
    assert.equal(JSON.parse(ls.s['kwant:appearance']).theme, 'system', 'the saved theme stays System');
    assert.equal(JSON.parse(ls.s['kwant:appearance']).textSize, 90);
  } finally {
    Object.defineProperty(globalThis, 'localStorage', { value: saved.localStorage, configurable: true });
    Object.defineProperty(globalThis, 'sessionStorage', { value: saved.sessionStorage, configurable: true });
  }
});

test('clicking the Theme option that is already checked picks it (ends the override); a normal pick saves once', async () => {
  const { JSDOM } = await import('jsdom');
  const dom = new JSDOM('<!doctype html><html data-light-ready="1"><body></body></html>', { url: 'http://localhost/?theme=light' });
  const keys = ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'localStorage', 'sessionStorage', 'getComputedStyle'];
  const before = Object.fromEntries(keys.map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]));
  for (const k of keys) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
  const prevAct = globalThis.IS_REACT_ACT_ENVIRONMENT;
  const prevMedia = globalThis.matchMedia;
  globalThis.IS_REACT_ACT_ENVIRONMENT = false;
  // Every browser has matchMedia; the page only follows saves (and the "Right now" line) when it does.
  globalThis.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
  let root;
  try {
    localStorage.setItem('kwant:appearance', '{"theme":"dark"}');
    sessionStorage.setItem('kwant:theme-override', 'light');
    const ui = await loadBundled(`
      export { createElement } from 'react';
      export { createRoot } from 'react-dom/client';
      export { flushSync } from 'react-dom';
      export { AppearanceSettings } from './src/components/AppearanceSettings.tsx';
      export * from './src/appearance.ts';
    `);
    ui.applyAppearance();
    assert.equal(document.documentElement.dataset.theme, 'light', 'the link shows Light');
    const saves = [];
    const off = ui.onAppearance((a) => saves.push(a.theme));
    const host = document.body.appendChild(document.createElement('div'));
    root = ui.createRoot(host);
    ui.flushSync(() => root.render(ui.createElement(ui.AppearanceSettings, { legendClass: 'x' })));
    const radio = (label) => [...host.querySelectorAll('input[name="kw-theme"]')].find((i) => i.parentElement.textContent === label);
    assert.equal(radio('Dark').checked, true, 'Dark (saved) is the checked option');
    assert.match(host.textContent, /Now Light, because this tab's address asks for it\./);

    ui.flushSync(() => radio('Dark').click());
    assert.deepEqual(saves, ['dark'], 'clicking the checked Dark saves it once');
    assert.equal(sessionStorage.getItem('kwant:theme-override'), null, 'and ends the override');
    assert.equal(document.documentElement.dataset.theme, 'dark', 'the tab goes back to Dark');
    assert.match(host.textContent, /Now Dark, because you picked it\./);

    ui.flushSync(() => radio('System').click());
    assert.deepEqual(saves, ['dark', 'system'], 'a normal pick saves once, not twice');
    assert.equal(radio('System').checked, true);
    off();
  } finally {
    root?.unmount();
    globalThis.IS_REACT_ACT_ENVIRONMENT = prevAct;
    globalThis.matchMedia = prevMedia;
    for (const k of keys) {
      if (before[k]) Object.defineProperty(globalThis, k, before[k]);
      else delete globalThis[k];
    }
    dom.window.close();
  }
});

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
  vm.runInNewContext(script.replace('LIGHT_READY = false', `LIGHT_READY = ${lightReady}`), ctx);
  return { attrs, meta, override: store['kwant:theme-override'] };
}

test('index.html ships with Light held back (D7) until the light coverage check passes', () => {
  assert.match(script, /LIGHT_READY = false/);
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

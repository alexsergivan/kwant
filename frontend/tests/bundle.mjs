// Bundles a TypeScript module (with its imports) for the node test runner.
import { build } from 'esbuild';
import { readFileSync, readdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));

/** The "What's new" content as vite.config.ts builds it: the real files unless a test passes its own. */
export function whatsNewModule(content) {
  if (content) return `export const entries = ${JSON.stringify(content.entries)};\nexport const changelog = ${JSON.stringify(content.changelog ?? {})};\n`;
  const dir = new URL('../src/whatsnew/', import.meta.url);
  const entries = readdirSync(dir)
    .filter((n) => /^\d+\.\d+\.\d+\.json$/.test(n))
    .map((n) => JSON.parse(readFileSync(new URL(n, dir), 'utf8')));
  const log = readFileSync(new URL('../../CHANGELOG.md', import.meta.url), 'utf8');
  const section = (v) => {
    const lines = log.split('\n');
    const head = lines.findIndex((l) => l.trimEnd().startsWith(`## [Mac ${v}]`));
    if (head < 0) return null;
    let end = lines.findIndex((l, i) => i > head && l.startsWith('## '));
    if (end < 0) end = lines.length;
    return lines.slice(head + 1, end).join('\n').trim() || null;
  };
  return whatsNewModule({ entries, changelog: Object.fromEntries(entries.map((e) => [e.version, section(e.version)])) });
}

const pad = (n) => String(n).padStart(2, '0');
/** Today's local date as YYYY-MM-DD, so a release dated today keeps its "New" stickers for the whole run. */
export const todayIso = (d = new Date()) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;

/** The real "What's new" content, with each of `versions` dated today (added when there is no file), so the
 * stickers those releases brought still show. For tests of how a sticker looks and moves, not when it retires. */
export function liveStickerContent(versions) {
  const mod = whatsNewModule();
  const real = JSON.parse(mod.match(/^export const entries = (.*);$/m)[1]);
  const changelog = JSON.parse(mod.match(/^export const changelog = (.*);$/m)[1]);
  const entries = real.filter((e) => !versions.includes(e.version));
  for (const v of versions) {
    const old = real.find((e) => e.version === v);
    entries.push({ ...(old ?? { version: v, highlights: [{ id: 'test', title: 'Test', text: 'Test.', image: null, open: null }], fixes: [] }), date: todayIso() });
  }
  return { entries, changelog };
}

const virtual = (whatsNew) => ({
  name: 'kwnt-virtual',
  setup(b) {
    b.onResolve({ filter: /^virtual:kwant-whatsnew$/ }, (a) => ({ path: a.path, namespace: 'kwnt-virtual' }));
    b.onLoad({ filter: /.*/, namespace: 'kwnt-virtual' }, () => ({ contents: whatsNewModule(whatsNew), loader: 'js' }));
  },
});

// cb4: KaTeX's stylesheet is an empty module here, and mermaid stays outside the bundle (tests that draw diagrams
// replace richLoaders.mermaid; nothing else ever loads it).
const richStubs = {
  name: 'kwnt-rich-stubs',
  setup(b) {
    b.onResolve({ filter: /\.css$/ }, (a) => ({ path: a.path, namespace: 'kwnt-empty' }));
    b.onLoad({ filter: /.*/, namespace: 'kwnt-empty' }, () => ({ contents: '', loader: 'js' }));
    b.onResolve({ filter: /^mermaid$/ }, (a) => ({ path: a.path, external: true }));
  },
};

// React 19's react-dom/server.browser also loads the streaming renderer, which opens a MessageChannel at load time
// and keeps the test process alive after its last test. Tests only use renderToStaticMarkup, so point the import at
// React's own legacy browser renderer (the module renderToStaticMarkup comes from), which opens nothing.
export const serverBrowserLegacy = {
  name: 'kwnt-server-browser-legacy',
  setup(b) {
    b.onResolve({ filter: /^react-dom\/server\.browser$/ }, () => ({
      path: `${root}node_modules/react-dom/cjs/react-dom-server-legacy.browser.production.js`,
    }));
  },
};

/** `opts.whatsNew`: { entries, changelog } to bundle instead of src/whatsnew and CHANGELOG.md.
 * `opts.liveStickers`: release versions whose "New" stickers should still show (see liveStickerContent).
 * `opts.plugins`: esbuild plugins that run before the ones here, such as one that edits a source file for a test.
 * `opts.dev`: bundle React's development build, which logs warnings (duplicate keys and the like) to console.error. */
export async function loadBundled(contents, opts = {}) {
  if (opts.liveStickers) opts = { ...opts, whatsNew: liveStickerContent(opts.liveStickers) };
  const out = await build({
    stdin: { contents, resolveDir: root, loader: 'tsx' },
    bundle: true,
    write: false,
    format: 'esm',
    platform: 'node',
    jsx: 'automatic',
    logLevel: 'silent',
    define: { 'process.env.NODE_ENV': opts.dev ? '"development"' : '"production"' },
    plugins: [...(opts.plugins ?? []), virtual(opts.whatsNew), richStubs, serverBrowserLegacy],
  });
  return import(`data:text/javascript;base64,${Buffer.from(out.outputFiles[0].text).toString('base64')}`);
}

import { defineConfig, Plugin } from 'vite';
import react from '@vitejs/plugin-react';
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync } from 'node:fs';
import { join, relative } from 'node:path';
import { changelogSection } from './src/whatsNewSheet';

const files = (dir: string): string[] =>
  readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? files(join(dir, e.name)) : [join(dir, e.name)]));

/** Emits sw.js with this build's app shell (every built file plus public/) and a version that
 * changes whenever any of them does, so phones pick up a new build on the next load. */
function pwaServiceWorker(): Plugin {
  let publicDir = '';
  return {
    name: 'kwnt-pwa-service-worker',
    apply: 'build',
    // After Vite's own HTML plugin, so index.html is in the bundle too
    enforce: 'post',
    configResolved(config) {
      publicDir = config.publicDir;
    },
    generateBundle(_options, bundle) {
      const hash = createHash('sha256');
      const shell = new Set<string>();
      for (const [name, chunk] of Object.entries(bundle)) {
        if (name.endsWith('.map')) continue;
        // cb4: diagrams and math are fetched the first time a reply has them, never pre-stored on every device
        if (name.startsWith(RICH_DIR)) continue;
        shell.add(`/${name}`);
        hash.update(name).update(chunk.type === 'chunk' ? chunk.code : chunk.source);
      }
      for (const file of files(publicDir)) {
        shell.add(`/${relative(publicDir, file).split('\\').join('/')}`);
        hash.update(file).update(readFileSync(file));
      }
      const template = readFileSync(new URL('./sw.js', import.meta.url), 'utf8');
      hash.update(template);
      this.emitFile({
        type: 'asset',
        fileName: 'sw.js',
        source: template
          .replace('__KWNT_SW_VERSION__', hash.digest('hex').slice(0, 12))
          .replace('__KWNT_SW_SHELL__', JSON.stringify([...shell].sort())),
      });
    },
  };
}

/** cb4 diagrams-and-math-in-chat: mermaid, KaTeX and their fonts, built into assets/rich/ (see richChunks). */
export const RICH_DIR = 'assets/rich/';
// The lazy roots: every dynamic import in src/richReply.ts (src/richMath.ts and mermaid).
const RICH_FROM = '/src/richReply.ts';
const richOnly = new Set<string>();

/**
 * Finds the modules only diagrams and math use: everything the app reaches from its entry without going through
 * src/richReply.ts's dynamic imports is the app's; the rest is rich. Their chunks go to assets/rich/, so the service
 * worker leaves them out and ui_budget.mjs counts them on their own line (appRichGz) instead of in appAllGz.
 */
function richChunks(): Plugin {
  return {
    name: 'kwnt-rich-chunks',
    apply: 'build',
    buildEnd() {
      richOnly.clear();
      const ids = [...this.getModuleIds()];
      const seen = new Set<string>();
      const stack = ids.filter((id) => this.getModuleInfo(id)?.isEntry);
      while (stack.length) {
        const id = stack.pop() as string;
        if (seen.has(id)) continue;
        seen.add(id);
        const info = this.getModuleInfo(id);
        if (!info) continue;
        stack.push(...info.importedIds);
        if (!id.endsWith(RICH_FROM)) stack.push(...info.dynamicallyImportedIds);
      }
      for (const id of ids) if (!seen.has(id)) richOnly.add(id);
    },
  };
}
const isRichChunk = (moduleIds: readonly string[]) => moduleIds.length > 0 && moduleIds.every((id) => richOnly.has(id));
// KaTeX's fonts, and the CSS of src/richMath.ts's chunk (KaTeX's stylesheet).
const isRichAsset = (a: { names?: readonly string[]; originalFileNames?: readonly string[] }) =>
  !!a.originalFileNames?.some((f) => f.includes('node_modules/katex/')) || !!a.names?.some((n) => n.startsWith('richMath'));

const WHATS_NEW = 'virtual:kwant-whatsnew';

/** "What's new" content: every src/whatsnew/<version>.json and only those versions' CHANGELOG sections,
 * so the bundle carries what the sheet shows and nothing more. See src/whatsNewSheet.ts. */
function whatsNewContent(): Plugin {
  const dir = new URL('./src/whatsnew/', import.meta.url);
  const changelog = new URL('../CHANGELOG.md', import.meta.url);
  let command = 'serve';
  return {
    name: 'kwnt-whats-new',
    configResolved(config) {
      command = config.command;
    },
    resolveId: (id) => (id === WHATS_NEW ? `\0${WHATS_NEW}` : null),
    load(id) {
      if (id !== `\0${WHATS_NEW}`) return null;
      const names = readdirSync(dir).filter((n) => /^\d+\.\d+\.\d+\.json$/.test(n));
      const entries = names.map((n) => {
        const file = new URL(n, dir);
        this.addWatchFile(file.pathname);
        return JSON.parse(readFileSync(file, 'utf8'));
      });
      this.addWatchFile(changelog.pathname);
      const log = readFileSync(changelog, 'utf8');
      const sections = JSON.stringify(Object.fromEntries(names.map((n) => n.slice(0, -5)).map((v) => [v, changelogSection(log, v)])));
      // The build ships the CHANGELOG sections (about 100 KB gz) as their own file, fetched when a sheet opens,
      // so the app's code doesn't carry them. The dev server keeps them inline.
      const notes =
        command === 'build'
          ? `import.meta.ROLLUP_FILE_URL_${this.emitFile({ type: 'asset', name: 'whatsnew-notes.json', source: sections })}`
          : sections;
      return `export const entries = ${JSON.stringify(entries)};\nexport const changelog = ${notes};\n`;
    },
  };
}

export default defineConfig({
  plugins: [react(), whatsNewContent(), richChunks(), pwaServiceWorker()],
  server: {
    port: 5199,
    proxy: {
      '/api': {
        target: 'http://127.0.0.1:8799',
        changeOrigin: false,
        ws: true,
      },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    rollupOptions: {
      output: {
        chunkFileNames: (c) => (isRichChunk(c.moduleIds) ? `${RICH_DIR}[name]-[hash].js` : 'assets/[name]-[hash].js'),
        assetFileNames: (a) => (isRichAsset(a) ? `${RICH_DIR}[name]-[hash][extname]` : 'assets/[name]-[hash][extname]'),
      },
    },
  },
});

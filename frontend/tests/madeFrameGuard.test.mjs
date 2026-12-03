// pa12 P3 guard: a pocket's player pages (/p/<code>, its join links) never load in a frame on the main origin. A made
// app is code a bot or someone else wrote; on kwant's own origin, in a frame, it would share the page's cookies and
// storage. "Try as a player" opens it in a new tab with noopener instead (results/PocketMade.tsx openAsPlayer).
// This scans every file under src/ for an iframe (JSX `<iframe` or createElement('iframe')) whose nearby source
// points at a pocket page, and a self-test proves the scanner catches one.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';

const SRC = new URL('../src/', import.meta.url).pathname;
const POCKET = /\/p\/|\bjoin(Url|_url|Link)?\b|wifi_url|anywhere_url|urlFor\(|pocket/i;

/** Each iframe in `text` whose own tag or creating code names a pocket page: `[line, snippet]`. */
export function pocketFrames(text) {
  const hits = [];
  const re = /<iframe\b|createElement\(\s*['"`]iframe['"`]\s*\)/gi;
  for (let m; (m = re.exec(text)); ) {
    const jsx = m[0].startsWith('<');
    // A JSX tag ends at its first `>` that isn't inside `{…}`; createElement's frame is set up in the lines after it.
    let end = m.index + m[0].length;
    if (jsx) {
      for (let depth = 0; end < text.length; end++) {
        const c = text[end];
        if (c === '{') depth++;
        else if (c === '}') depth--;
        else if (c === '>' && depth === 0) break;
      }
    } else end = Math.min(text.length, end + 600);
    const near = text.slice(m.index, end + 1);
    if (POCKET.test(near)) hits.push([text.slice(0, m.index).split('\n').length, near.slice(0, 120)]);
  }
  return hits;
}

function* files(dir) {
  for (const n of readdirSync(dir)) {
    const p = join(dir, n);
    if (statSync(p).isDirectory()) yield* files(p);
    else if (/\.(tsx?|jsx?|mjs|html)$/.test(n)) yield p;
  }
}

test('no pocket page in a frame on the main origin', () => {
  const found = [];
  for (const f of files(SRC)) for (const [line, s] of pocketFrames(readFileSync(f, 'utf8'))) found.push(`${relative(SRC, f)}:${line} ${s}`);
  assert.deepEqual(found, [], 'open a pocket page in a new tab (openAsPlayer), never an iframe');
});

test('the scanner catches one (self-test)', () => {
  assert.equal(pocketFrames(`<iframe src={joinUrl} title="Try it" />`).length, 1);
  assert.equal(pocketFrames(`<iframe\n  title="x"\n  src={\`/p/\${code}\`}\n/>`).length, 1);
  assert.equal(pocketFrames(`const f = document.createElement('iframe');\nf.src = block.join.wifi_url;`).length, 1);
  assert.equal(pocketFrames(`<IFRAME src="/p/abc123">`).length, 1);
  assert.equal(pocketFrames(`<iframe src="https://www.youtube.com/embed/x" title="clip" />`).length, 0, 'other frames are not this guard’s business');
  assert.equal(pocketFrames(`// iframe pay.example.net`).length, 0, 'a word in a comment is not a frame');
});

// kd3a shots: every deploy fixture as the real DeployCard with the app's own CSS. No server, no fetch.
// ?k=<fixture key>&theme=dark|light&motion=reduce ; without k, every fixture in one column.
import React from 'react';
import ReactDOM from 'react-dom/client';
import { DeployCard } from '../../src/components/dev/DeployCard';
import { DEPLOY_FIXTURE_KEYS, deployFixture } from '../../src/dev/deployFixtures';
import '../../src/styles/fonts.css';
import '../../src/styles/generated/look.css';
import '../../src/styles/modern.css';
import '../../src/styles/devStatus.css';

const q = new URLSearchParams(location.search);
const html = document.documentElement;
html.dataset.theme = q.get('theme') === 'light' ? 'light' : 'dark';
if (q.get('motion') === 'reduce') html.dataset.motion = 'reduce';

// A stand-in page screenshot drawn from the theme's own tokens (the real one comes from kd2's screenshot id).
function fakeShot(): string {
  const cs = getComputedStyle(html);
  const v = (n: string, fb: string) => cs.getPropertyValue(n).trim() || fb;
  const bg = v('--kw-surface-raised', 'canvas');
  const ink = v('--kw-hairline-strong', 'graytext');
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="320" height="200"><rect width="320" height="200" fill="${bg}"/><rect x="20" y="20" width="120" height="14" rx="3" fill="${ink}"/><rect x="20" y="52" width="280" height="70" rx="6" fill="${ink}" opacity=".5"/><rect x="20" y="136" width="180" height="10" rx="3" fill="${ink}"/><rect x="20" y="154" width="140" height="10" rx="3" fill="${ink}"/></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

const keys = q.get('k') ? [q.get('k') as (typeof DEPLOY_FIXTURE_KEYS)[number]] : DEPLOY_FIXTURE_KEYS;
const clock = { locale: 'en-US', timeZone: 'UTC' };
const shot = fakeShot();

ReactDOM.createRoot(document.getElementById('root')!).render(
  <main className="min-h-screen bg-zinc-950 px-3 py-4 text-zinc-100 sm:px-8 sm:py-8">
    <div className="mx-auto max-w-3xl">
      {keys.map((k) => (
        <section key={k} data-shot={k} className="py-1">
          {keys.length > 1 && <p className="font-mono text-meta text-zinc-500">{k}</p>}
          <DeployCard deployment={deployFixture(k)} clock={clock} screenshotSrc={() => shot} disabled={q.get('disabled') === '1'} />
        </section>
      ))}
    </div>
  </main>,
);

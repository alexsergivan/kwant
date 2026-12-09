// kd3a: the Kwant Deploy card (design.md kd1, RFC §5). Pure view model + DeployCard, every state from deployFixtures.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'CustomEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export * from './src/dev/deploy';
  export * from './src/dev/deployFixtures';
  export { DeployCard, deployCardText } from './src/components/dev/DeployCard';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
`);
const h = m.createElement;
const clock = { locale: 'en-US', timeZone: 'UTC' };
const fx = (k) => m.deployFixture(k);
const view = (k) => m.deployCardView(fx(k), { clock });
const text = (k) => m.deployCardText(fx(k), { clock });
const html = (k, props = {}) => m.renderToStaticMarkup(h(m.DeployCard, { deployment: fx(k), clock, ...props }));

const mounted = new Set();
afterEach(() => {
  for (const u of mounted) u();
  mounted.clear();
  document.body.replaceChildren();
});
const settle = async () => {
  for (let i = 0; i < 10; i++) await new Promise((r) => setTimeout(r, 0));
};
const mount = async (props) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(h(m.DeployCard, { clock, ...props }));
  mounted.add(() => root.unmount());
  await settle();
  return host;
};

// ---------- parsing ----------

test('every fixture parses, and every RFC §5 state the card draws has one', () => {
  for (const k of m.DEPLOY_FIXTURE_KEYS) assert.ok(m.parseDeployment(m.RAW_DEPLOY_FIXTURES[k]), k);
  const drawn = new Set(m.DEPLOY_FIXTURE_KEYS.map((k) => fx(k).state));
  for (const s of ['planned', 'awaiting_approval', 'superseded', 'declined', 'cancelled', 'building', 'uploading', 'verifying', 'succeeded', 'drift_detected', 'failed_before_activation', 'failed_after_activation', 'rolling_back', 'rolled_back', 'rollback_failed'])
    assert.ok(drawn.has(s), `fixture for ${s}`);
});

test('junk and unknown shapes parse to null, never throw', () => {
  const ok = m.RAW_DEPLOY_FIXTURES.approval;
  for (const junk of [null, undefined, 0, 'x', [], {}, { id: 'd1' }, { ...ok, state: 'exploded' }, { ...ok, id: 7 }, { ...ok, target: null }, { ...ok, commit_sha: null }, { ...ok, based_on: undefined }])
    assert.equal(m.parseDeployment(junk), null, JSON.stringify(junk)?.slice(0, 60));
  assert.ok(m.parseDeployment({ deployment: ok }), 'the {deployment} wrapper is read');
});

test('every state in DEPLOY_STATES gets a card kind and a view without throwing', () => {
  const base = m.RAW_DEPLOY_FIXTURES.approval;
  for (const s of m.DEPLOY_STATES) {
    const d = m.parseDeployment({ ...base, state: s });
    assert.ok(d, s);
    assert.ok(m.cardKind(s), s);
    const v = m.deployCardView(d, { clock });
    assert.ok(v.label, s);
  }
});

// ---------- words ----------

test('tier words: the letter never shows, D says how long', () => {
  const t = (kind, tier, platform = null) => ({ name: 'x', environment: 'production', kind, tier, platform, site_kind: 'static', transport: '', url: null });
  assert.deepEqual(m.tierWords(t('command', null, 'cloudflare_pages')), { bold: 'At once.', text: 'Cloudflare Pages swaps the whole site in one step. That is their promise, and kwant checks the result.' });
  assert.equal(m.tierWords(t('command', null)).bold, 'As the command does it.');
  assert.equal(m.tierWords(t('ssh', 'A')).bold, 'At once.');
  assert.equal(m.tierWords(t('sftp', 'B')).bold, 'In under a second.');
  assert.equal(m.tierWords(t('sftp', 'C')).bold, 'In one step.');
  const d = m.tierWords(t('ftp', 'D'), { non_atomic_seconds: 40 });
  assert.equal(d.bold, 'Not atomic.');
  assert.match(d.text, /about 40 seconds for this site/);
  for (const tier of ['A', 'B', 'C', 'D']) assert.doesNotMatch(JSON.stringify(m.tierWords(t('sftp', tier))), /Tier/);
});

test('error_kind picks the one rollback_failed action', () => {
  assert.deepEqual(m.rollbackFailedAction('credential'), { key: 'fix_credential', label: 'Update the credential' });
  assert.deepEqual(m.rollbackFailedAction('host_key_changed'), { key: 'review_host_key', label: 'Review the host key' });
  for (const k of ['network', 'disk_full', 'build', null]) assert.equal(m.rollbackFailedAction(k).key, 'retry_rollback');
  assert.equal(view('rollback_failed').message.action.label, 'Update the credential');
  assert.equal(view('rollback_failed_host_key').message.action.label, 'Review the host key');
  assert.equal(view('rollback_failed_network').message.action.label, 'Try the rollback again');
});

test('sizes and durations read as words', () => {
  assert.equal(m.bytesText(1_400_000), '1.4 MB');
  assert.equal(m.bytesText(null), null);
  assert.equal(m.durationText(null), null);
});

// ---------- views, state by state (design.md "Copy") ----------

test('planning: floor, running LED, skeleton, no buttons', () => {
  const v = view('planning');
  assert.equal(v.frame, 'floor');
  assert.equal(v.led, 'run');
  assert.equal(v.skeleton, true);
  assert.equal(v.primary, null);
  assert.match(text('planning'), /Ada wants to ship to kwant\.si/);
});

test('approval: Allow this deploy + Deny, plan words, no always-allow', () => {
  const v = view('approval');
  assert.equal(v.frame, 'floor');
  assert.equal(v.led, 'warn');
  assert.deepEqual([v.primary.key, v.primary.label, v.primary.tone], ['allow', 'Allow this deploy', 'amber']);
  assert.deepEqual([v.secondary.key, v.secondary.label], ['deny', 'Deny']);
  assert.equal(v.note, 'No “always allow” on the production floor.');
  assert.match(text('approval'), /From d41c0a7, live since Dec 6, to 7f3b2d1\. You approve this exact plan\. If it changes, a new card replaces this one\./);
  assert.deepEqual([v.changes.added, v.changes.changed, v.changes.removed], [4, 17, 1]);
  const labels = v.blast.map((r) => r.label);
  assert.ok(labels.includes('Where') && labels.includes('How it switches') && labels.includes('Live check'), labels.join());
});

test('approval with drift at plan: the primary says what it overwrites (it is still the one Allow)', () => {
  const v = view('approval_drift');
  assert.deepEqual([v.primary.key, v.primary.label], ['allow', 'Overwrite 3 files and ship']);
  assert.ok(v.blast.find((r) => r.label === 'Server changes')?.warn);
});

test('approval on FTP and WordPress: warn rows for plain FTP and the database', () => {
  const ftp = view('approval_ftp');
  assert.ok(ftp.blast.find((r) => r.label === 'Unencrypted FTP')?.warn);
  assert.ok(ftp.backup, 'FTP keeps the old files');
  const wp = view('approval_wordpress');
  assert.ok(wp.blast.find((r) => r.label === 'Database')?.warn);
  const wpftp = view('approval_wordpress_ftp');
  assert.ok(wpftp.blast.find((r) => r.label === 'Unencrypted FTP'));
  assert.ok(wpftp.blast.find((r) => r.label === 'Database'));
});

test('superseded, declined, cancelled: plain, dim, a status, no buttons', () => {
  for (const k of ['superseded', 'declined', 'cancelled']) {
    const v = view(k);
    assert.equal(v.frame, 'plain', k);
    assert.equal(v.led, 'off', k);
    assert.equal(v.primary, null, k);
    assert.equal(v.message.role, 'status', k);
  }
  assert.match(text('superseded'), /Replaced by a newer plan/);
});

const bodyText = (v) => v.message.body.map((x) => (typeof x === 'string' ? x : x.sha)).join('');

test('cancelled says what happened: nothing uploaded at build time, partial upload removed after it started', () => {
  assert.equal(bodyText(view('cancelled_build')), 'Nothing was uploaded, so the live site is still on d41c0a7.');
  assert.equal(bodyText(view('cancelled')), 'The partial upload was removed, so the live site is still on d41c0a7.');
  // uploaded_at alone also counts as started
  const raw = { ...m.RAW_DEPLOY_FIXTURES.cancelled_build, progress: { uploaded_at: '2026-12-09T12:45:50Z' } };
  assert.match(bodyText(m.deployCardView(m.parseDeployment(raw), { clock })), /^The partial upload was removed/);
  assert.equal(fx('cancelled_build').state, 'cancelled');
});

test('superseded: the link is its own line under the body, never inside the sentence', () => {
  const v = view('superseded');
  assert.match(bodyText(v), /no longer allows anything\.$/);
  const out = html('superseded');
  const p = out.match(/<p class="text-meta leading-snug[^"]*">(.*?)<\/p>/)[1];
  assert.doesNotMatch(p, /Go to the new plan/);
  assert.match(out, /<\/p><button type="button" class="[^"]*mt-0\.5[^"]*">Go to the new plan<\/button>/);
  assert.doesNotMatch(out, /min-h-0 align-baseline/);
});

test('rollback_failed: after-line is quiet, copy per cause', () => {
  const out = html('rollback_failed');
  assert.match(out, /<p class="text-meta text-zinc-400">After you update it, this card offers the rollback again\.<\/p>/);
  const disk = view('rollback_failed_disk_full');
  assert.equal(bodyText(disk), 'The server ran out of disk space, so nothing was switched. 5e0a9c1 is still kept and ready.');
  assert.equal(disk.after, 'Free some space on the server, then try the rollback again.');
  assert.equal(disk.message.action.label, 'Try the rollback again');
  const unk = view('rollback_failed_unknown');
  assert.equal(bodyText(unk), 'The rollback stopped before the switch. 5e0a9c1 is still kept and ready.');
  assert.equal(unk.after, null);
  const build = m.deployCardView(m.parseDeployment({ ...m.RAW_DEPLOY_FIXTURES.rollback_failed_unknown, error_kind: 'build' }), { clock });
  assert.equal(bodyText(build), 'The rollback stopped before the switch. 5e0a9c1 is still kept and ready.');
  assert.equal(view('rollback_failed_network').after, null);
});

test('disclosure summaries are 44 px tall on phone only', () => {
  const out = html('approval');
  const sum = out.match(/<summary class="([^"]*)"/)[1];
  assert.match(sum, /max-sm:min-h-\[44px\]/);
  assert.match(sum, /max-sm:py-3/);
  assert.doesNotMatch(sum, /(^| )min-h-/);
});

test('shipping: steps, cancel only before the switch, a progress value while uploading', () => {
  for (const k of ['building', 'uploading']) {
    const v = view(k);
    assert.equal(v.secondary?.key, 'cancel', k);
    assert.ok(v.steps.length >= 4, k);
    assert.equal(v.noReturn.passed, false, k);
  }
  const up = view('uploading').steps.find((s) => s.progress);
  assert.ok(up && up.progress.value > 0 && up.progress.value < 1);
  const ver = view('verifying');
  assert.equal(ver.secondary, null, 'no cancel after the point of no return');
  assert.equal(ver.noReturn.passed, true);
  assert.equal(m.canCancel('uploading'), true);
  assert.equal(m.canCancel('activating'), false);
});

test('succeeded: the one holo sticker, only when the check passed', () => {
  assert.equal(view('succeeded').sticker, 'verified_live');
  for (const k of m.DEPLOY_FIXTURE_KEYS.filter((k) => k !== 'succeeded')) assert.equal(view(k).sticker, null, k);
  const raw = structuredClone(m.RAW_DEPLOY_FIXTURES.succeeded);
  const unchecked = m.parseDeployment({ ...raw, verification: null, verification_json: null });
  assert.equal(m.deployCardView(unchecked, { clock }).sticker, null, 'no check, no sticker');
});

test('drift at the switch: Overwrite them and ship + Cancel the deploy', () => {
  const v = view('drift_detected');
  assert.equal(v.frame, 'floor');
  assert.deepEqual([v.primary.label, v.secondary.label], ['Overwrite them and ship', 'Cancel the deploy']);
});

test('failed_after_activation: Roll back now? as an alert, the person chooses', () => {
  const v = view('failed_after_activation');
  assert.equal(v.frame, 'floor');
  assert.equal(v.led, 'bad');
  assert.equal(v.message.role, 'alert');
  assert.equal(v.message.action.label, 'Roll back to d41c0a7');
  assert.equal(v.secondary.label, 'Keep 7f3b2d1 live');
  assert.match(text('failed_after_activation'), /Nothing goes back until you choose\./);
});

test('rolling_back and rolled_back', () => {
  assert.ok(view('rolling_back').steps.some((s) => s.progress));
  assert.equal(view('rolled_back').led, 'ok');
  assert.equal(view('rolled_back').sticker, null, 'a rollback is not a win sticker');
});

test('failed_before_activation: build stopped is a status, untouched site', () => {
  const v = view('failed_before_activation');
  assert.equal(v.message.role, 'status');
  assert.match(text('failed_before_activation'), /kwant\.si is untouched/);
});

// ---------- rendering ----------

test('every fixture renders: at most one amber action, labelled group, ≤672 px', () => {
  for (const k of m.DEPLOY_FIXTURE_KEYS) {
    const out = html(k);
    assert.ok(out.includes(`data-deploy-state="${fx(k).state}"`), k);
    assert.ok(out.includes('max-w-2xl'), `${k} max width 672`);
    assert.ok(out.includes('role="group"') && out.includes('aria-labelledby='), k);
    assert.ok((out.match(/data-tone="amber"/g) ?? []).length <= 1, `${k}: one primary`);
    assert.equal((out.match(/kw-sticker-holo/g) ?? []).length, k === 'succeeded' ? 1 : 0, `${k}: sticker`);
    assert.doesNotMatch(out, /#[0-9a-fA-F]{6}\b/, `${k}: no hard-coded hex`);
  }
});

test('floor states keep the floor look; the blast grid is 132 px', () => {
  for (const k of ['planning', 'approval', 'drift_detected', 'failed_after_activation', 'rollback_failed']) assert.ok(html(k).includes('dv-floor'), k);
  for (const k of ['building', 'succeeded', 'declined']) assert.ok(!html(k).includes('dv-floor'), k);
  assert.ok(html('approval').includes('sm:grid-cols-[132px_1fr]'));
});

test('roles: red rollback messages are alerts, stopped and superseded are statuses', () => {
  for (const k of ['failed_after_activation', 'rollback_failed', 'rollback_failed_host_key', 'rollback_failed_network', 'rollback_failed_disk_full', 'rollback_failed_unknown']) assert.ok(html(k).includes('role="alert"'), k);
  for (const k of ['failed_before_activation', 'superseded']) {
    assert.ok(html(k).includes('role="status"'), k);
    assert.ok(!html(k).includes('role="alert"'), k);
  }
});

test('progress bar: role, value, drawn by scaleX', () => {
  const out = html('uploading');
  const n = view('uploading').steps.find((s) => s.progress).progress.value;
  assert.ok(out.includes('role="progressbar"'));
  assert.ok(out.includes(`aria-valuenow="${Math.round(n * 100)}"`));
  assert.match(out, /transform:scaleX\(0\.\d+\)/);
});

test('buttons call back with the deployment id; Allow is off while disabled', async () => {
  const calls = [];
  const rec = (name) => (...a) => calls.push([name, ...a]);
  const props = { onAllow: rec('allow'), onDeny: rec('deny'), onCancel: rec('cancel'), onRollback: rec('rollback'), onKeep: rec('keep'), onOverwrite: rec('overwrite'), onFix: rec('fix'), onOpenHistory: rec('history') };
  const click = (host, key) => host.querySelector(`[data-deploy-action="${key}"]`).dispatchEvent(new window.MouseEvent('click', { bubbles: true }));

  let host = await mount({ deployment: fx('approval'), ...props });
  click(host, 'allow');
  click(host, 'deny');
  host = await mount({ deployment: fx('approval'), ...props, disabled: true });
  assert.equal(host.querySelector('[data-deploy-action="allow"]').getAttribute('aria-disabled'), 'true');
  click(host, 'allow');
  host = await mount({ deployment: fx('failed_after_activation'), ...props });
  click(host, 'rollback');
  click(host, 'keep');
  host = await mount({ deployment: fx('uploading'), ...props });
  click(host, 'cancel');
  host = await mount({ deployment: fx('rollback_failed'), ...props });
  click(host, 'fix_credential');
  host = await mount({ deployment: fx('drift_detected'), ...props });
  click(host, 'overwrite');

  const id = (k) => fx(k).id;
  assert.deepEqual(calls, [
    ['allow', id('approval')],
    ['deny', id('approval')],
    ['rollback', id('failed_after_activation')],
    ['keep', id('failed_after_activation')],
    ['cancel', id('uploading')],
    ['fix', id('rollback_failed'), 'fix_credential'],
    ['overwrite', id('drift_detected')],
  ]);
});

test('a screenshot shows only when the host gives its address', () => {
  assert.ok(!html('succeeded').includes('data-deploy-thumb'));
  assert.ok(html('succeeded', { screenshotSrc: () => 'data:image/png;base64,AA==' }).includes('data-deploy-thumb'));
});

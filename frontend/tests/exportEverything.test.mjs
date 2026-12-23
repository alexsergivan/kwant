// "Export everything" (Settings › For every space › General): the person's whole kwant as one download from
// POST /api/export/everything. Everything here goes through the Settings screen, as a person would.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default/settings/app', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLDetailsElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'SubmitEvent', 'HTMLFormElement', 'CustomEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'matchMedia']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
g.window.Element.prototype.scrollIntoView = function () {};
class FakeEvents {
  addEventListener() {}
  removeEventListener() {}
  close() {}
}
g.EventSource = g.window.EventSource = FakeEvents;

// The page keeps a saved file for a minute more; the test run needn't wait for that.
const timer = g.setTimeout;
g.setTimeout = (f, ms, ...rest) => {
  const t = timer(f, ms, ...rest);
  if (ms >= 60_000) t.unref();
  return t;
};

// What the browser would write to disk: the blob behind the link, and the name on it.
const saved = [];
const blobs = new Map();
URL.createObjectURL = (blob) => {
  const href = `blob:http://localhost/${blobs.size}`;
  blobs.set(href, blob);
  return href;
};
URL.revokeObjectURL = () => {};
g.window.HTMLAnchorElement.prototype.click = function () {
  saved.push({ name: this.download, blob: blobs.get(this.href) });
};
const copies = [];
Object.defineProperty(g.window.navigator, 'clipboard', { value: { writeText: async (t) => void copies.push(t) }, configurable: true });

const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
/** Each export request, with what the test answers it with. A request ends when its signal does, like a real one. */
const asked = [];
let answer = () => new Promise(() => {});
g.fetch = g.window.fetch = (url, init) => {
  if (!String(url).includes('/api/export')) return Promise.resolve(json(String(url).startsWith('/api/settings') ? {} : []));
  asked.push({ url: String(url), method: init.method, body: init.body, signal: init.signal });
  return new Promise((resolve, reject) => {
    init.signal.addEventListener('abort', () => reject(init.signal.reason));
    Promise.resolve(answer(init)).then(resolve, reject);
  });
};
const END = (bytes) => `\nkwant-export-complete:${bytes}\n`;
/** A download the test feeds piece by piece. `end` ends it like a whole file, `stop` without the mark that says so. */
const download = (name, signal) => {
  let feed;
  let sent = 0;
  const body = new ReadableStream({ start: (c) => void (feed = c) });
  signal?.addEventListener('abort', () => feed.error(signal.reason));
  const res = new Response(body, { headers: { 'Content-Disposition': `attachment; filename="${name}"`, 'Content-Type': 'application/octet-stream' } });
  const say = (text) => feed.enqueue(new TextEncoder().encode(text));
  return {
    res,
    say,
    send: (n) => {
      sent += n;
      feed.enqueue(new Uint8Array(n));
    },
    end: () => {
      say(END(sent));
      feed.close();
    },
    stop: () => feed.close(),
    breakOff: () => feed.error(new TypeError('network error')),
  };
};
const LOCKED = 'kwant-2026-12-22.tar.age';
const OPEN = 'kwant-2026-12-22.tar';
const whole = (name) => () => {
  const d = download(name);
  d.send(2_000_000);
  d.end();
  return d.res;
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { hostedStore } from './src/hosted';
  export { withSpace } from './src/spaces';
  export { SettingsModal } from './src/components/SettingsModal';
  export { AuthGate } from './src/components/AuthGate';
`);
const h = m.React.createElement;
const noop = () => {};
const settle = async () => {
  for (let i = 0; i < 30; i++) await new Promise((r) => setTimeout(r, 0));
};
const OWN = { hosted: false, accountUrl: null };
const CLOUD = { hosted: true, accountUrl: 'https://kwant.si/account' };
let root = null;
const close = () => {
  root?.unmount();
  root = null;
};
afterEach(async () => {
  close();
  document.body.innerHTML = '';
  for (const list of [saved, asked, copies]) list.length = 0;
  answer = () => new Promise(() => {});
  m.hostedStore.reset();
  await settle();
});

const openSettings = async (info = OWN, around = (settings) => settings) => {
  m.hostedStore.prime(info);
  const host = document.body.appendChild(document.createElement('div'));
  root = m.createRoot(host);
  m.flushSync(() => root.render(around(h(m.SettingsModal, { embedded: true, isOpen: true, onClose: noop, page: 'general', onOpenApiKeys: noop, onOpenExport: noop }))));
  await settle();
  return host;
};
const row = () => [...document.querySelectorAll('[data-setting-row]')].find((r) => r.textContent.includes('Export everything'));
const rowButton = () => row()?.querySelector('button');
const dialog = () => document.querySelector('[role="dialog"]');
const says = () => dialog().textContent.replace(/\s+/g, ' ');
const button = (name) => [...dialog().querySelectorAll('button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent) === name);
const press = async (b) => {
  assert.ok(b, 'the button is there');
  b.focus();
  b.click();
  await settle();
};
const inputs = () => [...dialog().querySelectorAll('input')];
const type = async (el, value) => {
  Object.getOwnPropertyDescriptor(g.window.HTMLInputElement.prototype, 'value').set.call(el, value);
  el.dispatchEvent(new g.window.Event('input', { bubbles: true }));
  await settle();
};
const openDialog = async () => {
  await openSettings();
  assert.ok(rowButton(), 'General has the Export everything row');
  await press(rowButton());
  assert.ok(dialog(), 'its button opens the dialog');
};
const exportWith = async (first, again = first) => {
  await type(inputs()[0], first);
  await type(inputs()[1], again);
  await press(button('Export'));
};
const GOOD = 'correct horse battery';

test('the row opens a dialog that says what is in the file, and closing it goes back to the button with nothing kept', async () => {
  await openDialog();
  assert.match(says(), /every space, chat, file and saved password/);
  assert.match(says(), /Without it nobody can open the file, and kwant doesn’t keep it\./);
  assert.doesNotMatch(says(), /vault|\btar\b|scrypt/i);
  assert.ok(dialog().contains(document.activeElement), 'focus is in the dialog');
  await type(inputs()[0], GOOD);
  await press(button('Close'));
  assert.equal(dialog(), null);
  assert.ok(document.activeElement === rowButton(), 'focus is back on the button');
  await press(rowButton());
  assert.deepEqual(inputs().map((i) => i.value), ['', '']);
  assert.equal(asked.length, 0);
});

test('a passphrase that is missing, too short, too long or has a tab is refused here, in the server’s words', async () => {
  await openDialog();
  for (const [passphrase, sentence] of [
    ['', 'Choose a passphrase, or say that you want the file without one.'],
    ['seven77', 'Use a passphrase of at least 8 characters.'],
    ['x'.repeat(1025), 'Use a passphrase of at most 1024 characters.'],
    ['with a\ttab', 'Use a passphrase on one line, without tabs.'],
  ]) {
    await exportWith(passphrase);
    assert.ok(says().includes(sentence), sentence);
    assert.ok(document.activeElement === inputs()[0], 'focus is on the field to fix');
    assert.equal(inputs()[0].getAttribute('aria-invalid'), 'true');
  }
  assert.equal(asked.length, 0, 'nothing was sent');
});

test('length counts characters after NFC, and an accent typed another way is the same passphrase', async () => {
  await openDialog();
  await exportWith('e\u0301'.repeat(7));
  assert.match(says(), /Use a passphrase of at least 8 characters\./, 'seven letters with accents are seven, not fourteen');
  await exportWith('\u{1F511}'.repeat(4));
  assert.equal(asked.length, 0, 'four emoji are four characters, not eight');
  await exportWith('\u00e9'.repeat(8), 'e\u0301'.repeat(8));
  assert.equal(asked.length, 1, 'eight are enough, whichever way each field was typed');
});

test('not the same twice: nothing is sent', async () => {
  await openDialog();
  await exportWith(GOOD, `${GOOD} `);
  assert.match(says(), /The two passphrases are not the same\./);
  assert.ok(document.activeElement === inputs()[1]);
  assert.equal(asked.length, 0);
});

test('lines pasted into a field are refused, not joined, and hold up only that field until it changes', async () => {
  await openDialog();
  const paste = async (text, n = 0) => {
    const e = new g.window.Event('paste', { bubbles: true, cancelable: true });
    e.clipboardData = { getData: () => text };
    inputs()[n].dispatchEvent(e);
    await settle();
    return e.defaultPrevented;
  };
  assert.equal(await paste('one line only\n'), false, 'a line end after it does no harm');
  const wrong = () => inputs().map((i) => (i.getAttribute('aria-invalid') === 'true' ? document.getElementById(i.getAttribute('aria-describedby')).textContent : null));
  const ONE_LINE = 'Use a passphrase on one line, without tabs.';
  assert.equal(await paste('first line\nsecond line'), true);
  assert.deepEqual(wrong(), [ONE_LINE, null]);
  await type(inputs()[0], GOOD);
  assert.deepEqual(wrong(), [null, null]);
  assert.equal(await paste('first line\nsecond line', 1), true);
  assert.deepEqual(wrong(), [null, ONE_LINE], 'said under the field it was pasted into');
  await press(button('Export'));
  assert.equal(asked.length, 0);
  assert.ok(document.activeElement === inputs()[1], 'focus is on the field to fix');
  await type(inputs()[1], GOOD);
  assert.deepEqual(wrong(), [null, null]);
  await press(button('Export'));
  assert.equal(asked.length, 1, 'typing it again is enough');
});

test('the passphrase is sent as it was typed, spaces too, and goes nowhere else', async () => {
  const lines = [];
  const kept = {};
  for (const k of ['log', 'info', 'warn', 'error', 'debug']) {
    kept[k] = console[k];
    console[k] = (...a) => lines.push(a.map(String).join(' '));
  }
  try {
    await openDialog();
    answer = () => json({ error: 'The export didn\'t work, and nothing was changed. kwant\'s log says why.', code: 'export_failed' }, 500);
    await exportWith('  marker 4711471147  ');
    assert.equal(asked[0].method, 'POST');
    assert.deepEqual(JSON.parse(asked[0].body), { passphrase: '  marker 4711471147  ', end_mark: true });
    const elsewhere = [asked[0].url, g.window.location.href, JSON.stringify({ ...g.window.localStorage }), JSON.stringify({ ...g.window.sessionStorage }), document.body.textContent, ...lines].join('\n');
    assert.ok(!elsewhere.includes('4711471147'));
  } finally {
    Object.assign(console, kept);
  }
});

test('the request is for the whole kwant, not for the open space', () => {
  assert.equal(m.withSpace('/api/export/everything', 'http://localhost', 'spc_2'), '/api/export/everything');
  assert.equal(m.withSpace('/api/export', 'http://localhost', 'spc_2'), '/api/export?space=spc_2', 'one space’s export stays one space’s');
});

test('without a passphrase only after the confirmation', async () => {
  await openDialog();
  answer = whole(OPEN);
  await press(button('Export without a passphrase'));
  assert.equal(asked.length, 0, 'the first press only asks');
  assert.match(says(), /Anyone who has the file has every password saved in kwant\./);
  await press(button('Use a passphrase'));
  assert.equal(inputs().length, 2, 'the way back');
  await press(button('Export without a passphrase'));
  await press(button('Export without a passphrase'));
  assert.deepEqual(JSON.parse(asked[0].body), { no_passphrase: true, end_mark: true });
  assert.deepEqual(saved.map((s) => s.name), [OPEN]);
  assert.doesNotMatch(says(), /asks for the passphrase/);
});

test('preparing, then the amount received, then saved only when all of it is here', async () => {
  await openDialog();
  let send;
  answer = () => new Promise((r) => (send = r));
  await exportWith(GOOD);
  const status = () => dialog().querySelector('[role="status"]').textContent;
  assert.equal(status(), 'Preparing your file…', 'before the server has answered');
  assert.equal(inputs().length, 0);
  const d = download(LOCKED);
  send(d.res);
  await settle();
  assert.equal(status(), 'Downloading…');
  d.send(12_000_000);
  await settle();
  assert.match(says(), /12 MB so far/);
  assert.equal(status(), 'Downloading…', 'the amount is not read out again and again');
  assert.doesNotMatch(says(), /%|saved\b/);
  d.send(1_000_000);
  await settle();
  assert.match(says(), /13 MB so far/);
  assert.equal(saved.length, 0, 'a 200 alone saves nothing');
  d.end();
  await settle();
  assert.match(says(), /Your file is saved/);
  assert.deepEqual(saved.map((s) => [s.name, s.blob.size]), [[LOCKED, 13_000_000]], 'without the end mark');
  assert.match(status(), new RegExp(LOCKED.replaceAll('.', '\\.')));
  assert.match(says(), /Then start it with the same folder, or it opens empty:\s*KWNT_DATA_DIR=<empty folder> kwnt serve/, 'a plain start would open an empty kwant');
  await press(button('Copy the command'));
  assert.deepEqual(copies, [`KWNT_DATA_DIR=<empty folder> kwnt restore ${LOCKED}`]);
  assert.ok(button('Copied'));
  await press(button('Done'));
  assert.ok(document.activeElement === rowButton());
});

test('every refusal is shown word for word, whole and as plain text, and a second try works', async () => {
  await openDialog();
  const long = `workspace/${'a-very-long-folder-name/'.repeat(40)}<img src=x onerror=alert(1)>.md`;
  for (const [status, code, error] of [
    [409, 'export_running', 'An export is already running. Wait until it is done, or stop that download.'],
    [500, 'file_unreadable', `kwant can't read "${long}", so nothing was exported. Let kwant read it or move it out of kwant's data folder, then try again.`],
    [500, 'export_failed', "The export didn't work, and nothing was changed. kwant's log says why."],
    [507, 'disk_low', 'Not enough free disk space to export: kwant needs room for a copy of its database.'],
    [400, 'passphrase_bad', 'Use a passphrase of at least 8 characters.'],
  ]) {
    answer = () => json({ error, code }, status);
    await exportWith(GOOD);
    const alert = dialog().querySelector('[data-export-error]');
    assert.equal(alert.textContent, error, code);
    assert.equal(alert.getAttribute('role'), 'alert');
    assert.ok(!dialog().querySelector('img'));
  }
  assert.equal(saved.length, 0);
  answer = whole(LOCKED);
  await press(button('Export'));
  assert.equal(saved.length, 1, 'the passphrase was still there for another try');
});

test('kwant out of reach, and an answer that is not the export, save nothing', async () => {
  await openDialog();
  answer = () => Promise.reject(new TypeError('Failed to fetch'));
  await exportWith(GOOD);
  assert.match(says(), /Couldn’t reach kwant, so nothing was exported\./);
  // A proxy's sign-in page is a 200 as well, and an open file is not what was asked for
  for (const res of [() => new Response('<html>Sign in</html>', { headers: { 'Content-Type': 'text/html' } }), whole(OPEN), () => new Response('Bad gateway', { status: 502 })]) {
    answer = res;
    await press(button('Export'));
    assert.match(says(), /The export didn’t work, and nothing was saved\./);
  }
  assert.equal(saved.length, 0);
});

test('a download that breaks off never says saved', async () => {
  await openDialog();
  const d = download(LOCKED);
  answer = () => d.res;
  await exportWith(GOOD);
  d.send(5_000_000);
  await settle();
  d.breakOff();
  await settle();
  assert.match(says(), /The export stopped before it was done, and nothing was saved\. Try again\./);
  assert.doesNotMatch(says(), /Your file is saved|Look in your downloads/);
  assert.equal(saved.length, 0);
});

test('a download that ends early like a whole one saves nothing: only the end mark, with the right count, says whole', async () => {
  await openDialog();
  let d;
  answer = () => (d = download(LOCKED)).res;
  await exportWith(GOOD);
  for (const [why, last] of [
    ['no mark, as when WebKit takes a lost connection for the end', () => {}],
    ['a piece is missing', () => d.say(END(3_000_001))],
    ['the mark is cut off', () => d.say(END(3_000_000).slice(0, -1))],
    ['the mark is not the end', () => d.say(`${END(3_000_000)}more`)],
  ]) {
    d.send(3_000_000);
    last();
    d.stop();
    await settle();
    assert.match(says(), /The export stopped before it was done, and nothing was saved\. Try again\./, why);
    assert.equal(saved.length, 0, why);
    await press(button('Export'));
  }
  d.send(3_000_000);
  d.end();
  await settle();
  assert.equal(saved.length, 1, 'and a whole one is saved');
});

test('Stop ends the request while preparing and while downloading, and nothing is saved', async () => {
  await openDialog();
  await exportWith(GOOD);
  await press(button('Stop'));
  assert.equal(asked[0].signal.aborted, true);
  assert.match(says(), /Stopped\. Nothing was saved\./);
  let d;
  answer = (init) => (d = download(LOCKED, init.signal)).res;
  await press(button('Export'));
  d.send(3_000_000);
  await settle();
  await press(button('Stop'));
  assert.equal(asked[1].signal.aborted, true);
  assert.match(says(), /Stopped\. Nothing was saved\./);
  assert.ok(!dialog().querySelector('[data-export-error]'), 'a stop is no error');
  assert.equal(saved.length, 0);
});

test('while it works Escape leaves it alone, and leaving Settings ends it', async () => {
  await openDialog();
  await exportWith(GOOD);
  document.activeElement.dispatchEvent(new g.window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await settle();
  assert.ok(button('Stop'), 'Escape did not throw the export away');
  close();
  await settle();
  assert.equal(asked[0].signal.aborted, true);
  assert.equal(saved.length, 0);
});

test('not signed in: it goes on after "Confirm it’s you", and says so when that was closed or stopped', async () => {
  const locked = () => json({ error: 'this needs the API token: open the sign-in link kwant printed when it started, or run `kwnt token`', code: 'person_only', person_only: true }, 401);
  await openDialog();
  answer = locked;
  await exportWith(GOOD);
  g.window.dispatchEvent(new g.window.Event('kwnt:person-prompt-closed'));
  await settle();
  assert.match(says(), /Nothing was exported\. Only you can do this: confirm it’s you, then try again\./);

  await press(button('Export'));
  await press(button('Stop'));
  assert.match(says(), /Stopped\. Nothing was saved\./, 'Stop works while it waits for the sign-in');
  g.window.dispatchEvent(new g.window.Event('kwnt:person-prompt-closed'));

  await press(button('Export'));
  answer = whole(LOCKED);
  g.window.dispatchEvent(new g.window.Event('kwnt:person-signed-in'));
  await settle();
  assert.equal(saved.length, 1);
});

test('"Confirm it’s you" takes the keyboard from the dialog under it, and Escape closes only the prompt', async () => {
  const real = g.fetch;
  g.fetch = g.window.fetch = (url, init) =>
    String(url).includes('/api/auth/status') ? Promise.resolve(json({ auth_required: false, authenticated: true })) : real(url, init);
  try {
    await openSettings(OWN, (settings) => h(m.AuthGate, null, settings));
    assert.ok(rowButton(), 'General has the Export everything row');
    await press(rowButton());
    await exportWith(GOOD);
    g.window.dispatchEvent(new g.window.Event('kwnt:person-token'));
    await settle();
    const prompt = document.querySelector('[aria-labelledby="kwnt-person-token-title"]');
    assert.ok(prompt.contains(document.activeElement), 'focus is in the prompt');
    document.activeElement.dispatchEvent(new g.window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await settle();
    assert.equal(prompt.isConnected, false);
    const under = document.querySelector('[data-export-everything]');
    assert.ok(under, 'the export dialog is still there');
    assert.ok(under.contains(document.activeElement), 'and has the keyboard again');

    // A dialog that isn't a layer and comes later in the page, like the quiz editor on a phone
    const later = document.body.appendChild(document.createElement('div'));
    later.setAttribute('role', 'dialog');
    g.window.dispatchEvent(new g.window.Event('kwnt:person-token'));
    await settle();
    assert.ok(document.querySelector('[aria-labelledby="kwnt-person-token-title"]'));
    document.activeElement.dispatchEvent(new g.window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await settle();
    assert.ok(!document.querySelector('[aria-labelledby="kwnt-person-token-title"]'), 'Escape closes the prompt over it too');
  } finally {
    g.fetch = g.window.fetch = real;
  }
});

test('on kwant Cloud the row is not there; on your own kwant it is', async () => {
  await openSettings(CLOUD);
  assert.equal(row(), undefined);
  close();
  document.body.innerHTML = '';
  await openSettings(OWN);
  assert.ok(rowButton());
});

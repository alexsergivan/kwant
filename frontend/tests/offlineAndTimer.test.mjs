// #1815 offline-and-timer: about 3 s of event-stream errors shows one quiet "Offline · reconnecting…" bar; Send waits
// and keeps the text; the reconnect clears it with "Back online"; the run clock counts from the turn's `since`
// (/api/turns) after a refresh, keeping the #1278 drift guard (a start under 30 s earlier never moves it).
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync, readdirSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { ChatView } from './src/components/ChatView';
  import { ConnectionBar } from './src/components/ConnectionBar';
  import { Clock } from './src/components/WorkingClock';
  export { watchConnection, openTurnSince, keepStreamOpen, streamSignInCheck, OFFLINE_GRACE_MS, BACK_ONLINE_MS, RECONNECT_DELAYS_MS } from './src/connection';
  export { liveTurnStart } from './src/workingStrip';
  export { applyTurnEvent } from './src/threads';
  export const bar = (state) => renderToStaticMarkup(React.createElement(ConnectionBar, { state }));
  export const clock = (props) => renderToStaticMarkup(React.createElement(Clock, props));
  export const chat = (props) => renderToStaticMarkup(React.createElement(ChatView, props));
`);

/** Timers the test moves by hand. */
function fakeTimers() {
  let now = 0;
  let next = 1;
  const queue = new Map();
  return {
    set: (fn, ms) => {
      const id = next++;
      queue.set(id, { fn, at: now + ms });
      return id;
    },
    clear: (id) => queue.delete(id),
    tick(ms) {
      const until = now + ms;
      for (;;) {
        const due = [...queue.entries()].filter(([, t]) => t.at <= until).sort((a, b) => a[1].at - b[1].at)[0];
        if (!due) break;
        queue.delete(due[0]);
        now = due[1].at;
        due[1].fn();
      }
      now = until;
    },
    pending: () => queue.size,
  };
}

test('errors for about 3 s show the offline bar once; the reconnect says "Back online", then nothing', () => {
  assert.equal(ui.OFFLINE_GRACE_MS, 3000);
  const timers = fakeTimers();
  const seen = [];
  const w = ui.watchConnection((s) => seen.push(s), { timers });
  w.error();
  timers.tick(1000);
  w.error(); // the browser retries and fails again: the clock does not restart
  timers.tick(1500);
  assert.deepEqual(seen, [], 'nothing before 3 s');
  timers.tick(600);
  assert.deepEqual(seen, ['offline']);
  for (let i = 0; i < 5; i++) {
    w.error();
    timers.tick(3000);
  }
  assert.deepEqual(seen, ['offline'], 'more errors while offline: still one bar');
  w.open();
  assert.deepEqual(seen, ['offline', 'back']);
  timers.tick(ui.BACK_ONLINE_MS);
  assert.deepEqual(seen, ['offline', 'back', 'online']);
  assert.equal(timers.pending(), 0);
});

test('a blip shorter than 3 s never shows anything, and a first open says nothing', () => {
  const timers = fakeTimers();
  const seen = [];
  const w = ui.watchConnection((s) => seen.push(s), { timers });
  w.open();
  w.error();
  timers.tick(2900);
  w.open();
  timers.tick(10_000);
  assert.deepEqual(seen, []);
});

test('dropping again during "Back online" hides it; dispose stops the clock', () => {
  const timers = fakeTimers();
  const seen = [];
  const w = ui.watchConnection((s) => seen.push(s), { timers });
  w.error();
  timers.tick(3000);
  w.open();
  w.error();
  assert.deepEqual(seen, ['offline', 'back', 'online']);
  w.dispose();
  timers.tick(10_000);
  assert.deepEqual(seen, ['offline', 'back', 'online'], 'nothing after dispose');
});

test('the bar: quiet words, not red, nothing to press, always a polite live region', () => {
  const off = ui.bar('offline');
  assert.match(off, /Offline · reconnecting…/);
  assert.match(off, /role="status"/);
  assert.match(off, /aria-live="polite"/);
  assert.doesNotMatch(off, /<button|<a /, 'nothing for the person to do');
  assert.doesNotMatch(off, /\b(text|bg|border)-(bad|rose|red|warn|amber)/, 'not red or amber');
  assert.doesNotMatch(off, /#[0-9a-f]{3,6}\b/i, 'no hard-coded hex');
  assert.match(off, /pointer-events-none/, 'never blocks the page under it');
  assert.match(ui.bar('back'), /Back online/);
  const on = ui.bar('online');
  assert.match(on, /role="status"/, 'the live region stays in the page');
  assert.doesNotMatch(on, /Offline|Back online/);
});

test('the bar sits below the safe area: under the phone header, on the desktop header row', () => {
  const wrapper = ui.bar('offline').match(/<div[^>]*class="([^"]*)"/)[1];
  assert.match(wrapper, /(^| )top-\[calc\(env\(safe-area-inset-top\)\+4\.25rem\)\]/, 'phone: under the header, like IdeaDropToast');
  assert.match(wrapper, /(^| )sm:top-\[calc\(env\(safe-area-inset-top\)\+0\.875rem\)\]/, 'desktop: centred on the header row');
  assert.doesNotMatch(wrapper, /(^| )top-2( |$)/, 'never a bare top offset under the notch');
});

const props = (extra = {}) => ({
  title: 'Support', messages: [], streamingText: '', streamingThinking: '', isStreaming: false,
  pendingApprovals: [], onSendMessage: async () => true, onResolveApproval: () => {},
  kwants: [{ id: 'k-support', name: 'Support', status: 'idle' }], teams: [], onContinueFrom: () => {},
  ...extra,
});

test('offline, Send waits for the connection and says so', () => {
  const off = ui.chat(props({ offline: true }));
  assert.match(off, /aria-label="Send \(waiting for the connection\)"/);
  assert.match(off, /title="Waiting for the connection to come back"/);
  assert.match(off, /data-send-ready="false"/);
  assert.doesNotMatch(ui.chat(props()), /waiting for the connection/);
});

test('offline, a send keeps the text: the submit returns before the box is cleared', () => {
  const src = readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  const submit = src.slice(src.indexOf('const handleSubmit = '));
  const guard = submit.indexOf('if (offline) return;');
  assert.ok(guard > 0, 'handleSubmit stops while offline');
  assert.ok(guard < submit.indexOf("setInputVal('')"), 'before any send clears the box');
  assert.ok(guard < submit.indexOf('onSendMessage('), 'and before anything is sent');
  assert.match(src, /const canSend = !removed && !dict\.busy && !offline/);
});

test('after a refresh the clock counts from the turn\'s since; the 30 s drift guard holds', () => {
  const now = Date.now();
  const iso = (ms) => new Date(ms).toISOString();
  assert.match(ui.clock({ live: null, since: iso(now - 125_000) }), /Working · 2:0[45]/, 'a refresh 2 min into the turn');
  assert.match(ui.clock({ live: null, since: iso(now - 10_000) }), /Working · 0:00/, 'a few seconds of drift: no jump');
  assert.match(ui.clock({ live: null, since: iso(now + 5_000) }), /Working · 0:00/, 'a server clock ahead never goes negative');
  assert.match(ui.clock({ live: null }), /Working · 0:00/, 'no since: from when it showed, as before');
  const shown = Date.parse('2026-12-17T03:00:00Z');
  assert.equal(ui.liveTurnStart(null, shown, '2026-12-17T02:58:00Z'), Date.parse('2026-12-17T02:58:00Z'));
  assert.equal(ui.liveTurnStart(null, shown, '2026-12-17T02:59:45Z'), shown);
  assert.equal(ui.liveTurnStart(null, shown, 'not a date'), shown);
  const step = { turnId: 't', thinking: {}, steps: [{ id: 's', kind: 'tool', title: 'x', status: 'running', started_at: '2026-12-17T02:55:00Z' }] };
  assert.equal(ui.liveTurnStart(step, shown, '2026-12-17T02:58:00Z'), Date.parse('2026-12-17T02:55:00Z'), 'the earlier of the two');
});

test('the open chat\'s since: the live steps\' turn, else its earliest running turn', () => {
  const turns = {
    a: { turn_id: 'a', context_id: 'c', state: 'running', since: '2026-12-17T02:50:00Z' },
    b: { turn_id: 'b', context_id: 'c', state: 'running', since: '2026-12-17T02:40:00Z' },
    q: { turn_id: 'q', context_id: 'c', state: 'queued', since: '2026-12-17T02:30:00Z' },
    x: { turn_id: 'x', context_id: 'other', state: 'running', since: '2026-12-17T02:00:00Z' },
  };
  assert.equal(ui.openTurnSince(turns, 'c', 'a'), '2026-12-17T02:50:00Z');
  assert.equal(ui.openTurnSince(turns, 'c', null), '2026-12-17T02:40:00Z');
  assert.equal(ui.openTurnSince(turns, 'c', 'x'), '2026-12-17T02:40:00Z', 'a turn of another chat is not this one');
  assert.equal(ui.openTurnSince(turns, null, 'a'), null);
});

test('a queued turn that starts counts from its start, as the server\'s since does after a refresh', () => {
  const queued = ui.applyTurnEvent({}, { type: 'TurnQueued', data: { turn_id: 't', kwant_id: 'k', context_id: 'c' } });
  const old = { ...queued, t: { ...queued.t, since: '2026-12-17T01:00:00Z' } };
  const started = ui.applyTurnEvent(old, { type: 'TurnStarted', data: { turn_id: 't', kwant_id: 'k', context_id: 'c' } });
  assert.ok(Date.parse(started.t.since) > Date.now() - 5_000, 'the wait in line is not run time');
  const again = ui.applyTurnEvent(started, { type: 'TurnStarted', data: { turn_id: 't', kwant_id: 'k', context_id: 'c' } });
  assert.equal(again.t.since, started.t.since, 'a repeated start keeps the first');
});

/** Streams the test opens: each one can open, fail, or close like an EventSource. */
function fakeStreams() {
  const made = [];
  return {
    made,
    open: () => {
      const s = { onopen: null, onerror: null, closed: false, close() { this.closed = true; } };
      made.push(s);
      return s;
    },
    last: () => made[made.length - 1],
  };
}
const flush = () => new Promise((r) => setImmediate(r));

test('QA F1: a stream closed by a 502 is reopened; the reconnect clears the bar and Send works again', async () => {
  const timers = fakeTimers();
  const seen = [];
  const w = ui.watchConnection((s) => seen.push(s), { timers });
  const streams = fakeStreams();
  const kept = ui.keepStreamOpen({ open: streams.open, onOpen: () => w.open(), onError: () => w.error(), timers, signedIn: async () => 'unknown' });
  streams.last().onopen();
  assert.deepEqual(seen, []);
  // kwant stops behind the proxy: every try is a 502, which closes an EventSource for good.
  for (let i = 0; i < 4; i++) {
    const s = streams.last();
    s.onerror();
    assert.equal(s.closed, true, 'the dead stream is closed, not left to the browser');
    timers.tick(ui.RECONNECT_DELAYS_MS[Math.min(i, ui.RECONNECT_DELAYS_MS.length - 1)]);
    await flush();
  }
  assert.deepEqual(seen, ['offline'], 'one bar for the whole outage');
  assert.equal(streams.made.length, 5, 'a new stream after every failure');
  // kwant answers 200 again: the next stream opens.
  streams.last().onopen();
  assert.deepEqual(seen, ['offline', 'back']);
  timers.tick(ui.BACK_ONLINE_MS);
  assert.deepEqual(seen, ['offline', 'back', 'online']);
  // A later drop starts again from the short wait.
  streams.last().onerror();
  timers.tick(ui.RECONNECT_DELAYS_MS[0]);
  await flush();
  assert.equal(streams.made.length, 6);
  kept.dispose();
  w.dispose();
  assert.equal(streams.last().closed, true);
  assert.equal(timers.pending(), 0);
});

test('QA F2: a one-off stream cut reconnects in about 1 s, inside the 3 s grace, so nothing shows', async () => {
  assert.ok(ui.RECONNECT_DELAYS_MS[0] <= 1000 && ui.RECONNECT_DELAYS_MS[0] < ui.OFFLINE_GRACE_MS);
  const timers = fakeTimers();
  const seen = [];
  const w = ui.watchConnection((s) => seen.push(s), { timers });
  const streams = fakeStreams();
  ui.keepStreamOpen({ open: streams.open, onOpen: () => w.open(), onError: () => w.error(), timers });
  streams.last().onopen();
  for (let run = 0; run < 5; run++) {
    streams.last().onerror();
    timers.tick(ui.RECONNECT_DELAYS_MS[0]);
    await flush();
    streams.last().onopen();
    timers.tick(5000);
  }
  assert.deepEqual(seen, [], '5 of 5 blips show no bar change');
});

test('QA F1: signed out from another device, the stream stops and the sign-in screen takes over', async () => {
  const timers = fakeTimers();
  const streams = fakeStreams();
  let out = 0;
  ui.keepStreamOpen({ open: streams.open, onOpen: () => {}, onError: () => {}, timers, signedIn: async () => 'out', onSignedOut: () => out++ });
  streams.last().onerror();
  timers.tick(ui.RECONNECT_DELAYS_MS[0]);
  await flush();
  assert.equal(out, 1);
  assert.equal(streams.made.length, 1, 'no new stream once signed out');
  assert.equal(timers.pending(), 0);
});

test('the sign-in check: only the server saying "not signed in" (or 401/403) counts as signed out', async () => {
  const answer = (status, body) => async () => new Response(JSON.stringify(body ?? {}), { status });
  assert.equal(await ui.streamSignInCheck(answer(200, { auth_required: true, authenticated: false })), 'out');
  assert.equal(await ui.streamSignInCheck(answer(401)), 'out');
  assert.equal(await ui.streamSignInCheck(answer(403)), 'out');
  assert.equal(await ui.streamSignInCheck(answer(200, { auth_required: true, authenticated: true })), 'in');
  assert.equal(await ui.streamSignInCheck(answer(200, { auth_required: false, authenticated: false })), 'in');
  assert.equal(await ui.streamSignInCheck(answer(502)), 'unknown');
  assert.equal(await ui.streamSignInCheck(async () => { throw new TypeError('Failed to fetch'); }), 'unknown');
});

test('App.tsx opens the event stream through keepStreamOpen, not a bare EventSource it never reopens', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /keepStreamOpen\(\{/);
  assert.match(app, /onSignedOut: \(\) => window\.dispatchEvent\(new Event\(UNAUTHORIZED_EVENT\)\)/);
  assert.doesNotMatch(app, /sse\.onerror =/);
});

// N8 (all-spaces-stream-reopens): the other-spaces notification stream (Shell.tsx) and the live browser picture
// (SandboxViewer.tsx) opened a bare EventSource, which a browser drops for good after a proxy's 502 while kwant
// restarts. Every stream in the app is opened inside keepStreamOpen's `open`, so it comes back in about 1 s.
test('every EventSource in the app is opened inside keepStreamOpen, so a proxy 502 never stops a stream for good', () => {
  const read = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), 'utf8');
  const walk = (dir) =>
    readdirSync(new URL(`../src/${dir}`, import.meta.url), { withFileTypes: true }).flatMap((e) =>
      e.isDirectory() ? walk(`${dir}${e.name}/`) : /\.tsx?$/.test(e.name) ? [`${dir}${e.name}`] : [],
    );
  const bare = [];
  for (const path of walk('')) {
    const src = read(path);
    for (const m of src.matchAll(/new EventSource\(/g)) {
      const start = src.lastIndexOf('keepStreamOpen({', m.index);
      const before = start < 0 ? '' : src.slice(start, m.index);
      if (start < 0 || before.length > 160 || !/^keepStreamOpen\(\{\s*open: \(\) => \{\s*(const \w+ = )?$/.test(before)) {
        bare.push(`${path}:${src.slice(0, m.index).split('\n').length}`);
      }
    }
  }
  assert.deepEqual(bare, [], `bare EventSource (not inside keepStreamOpen's open): ${bare.join(', ')}`);
  for (const path of ['Shell.tsx', 'components/SandboxViewer.tsx']) {
    const src = read(path);
    assert.match(src, /keepStreamOpen\(\{\s*open: \(\) => \{\s*const sse = new EventSource\(/, `${path} opens its stream through keepStreamOpen`);
    assert.match(src, /\.dispose\(\)/, `${path} disposes the kept stream on cleanup`);
    assert.doesNotMatch(src, /sse\.close\(\)/, `${path} no longer closes a bare stream`);
  }
});

// pa12 should-fix #11 (NE1/NE2, security-review.md T7): the app frame can't reach the network by DNS, preconnect,
// prefetch, STUN or any network API besides fetch/WebSocket (fixture.mjs already proves those two). Fixtures and
// evidence only: no src/ code runs here. frame-policy.mjs drives it (runNetworkLegs) and decides pass/fail from the
// listeners' own logs, never from what an API returned in the page.
//
// Two copies of the same probe script run:
//   - "app": inside the sandboxed iframe with exactly the app document's headers (fixture.mjs appCsp/appHeaders, the
//     same set as src/pocket/made/versions.rs csp() and guest.rs, X-DNS-Prefetch-Control: off included) and kwant's
//     prelude first. Every listener must log zero hits from it.
//   - "ctl" (the positive control): the same script in a plain iframe with no CSP, no sandbox and no prelude. Its
//     hits prove each detector can see that leg at all in this engine; a leg whose control never fired proves
//     nothing and is reported as unproven, never as a pass.
// The two sides never share a listener: separate UDP ports, separate TCP sinks, separate paths and host names
// (<leg>.app.exfil.test vs <leg>.ctl.exfil.test), so a control hit can't be mistaken for an app hit.
//
// DNS: a resolver log, not a UDP DNS server. The browser's resolver can't be pointed at a UDP listener on a
// non-privileged port without changing the machine (resolv.conf only takes port 53; DoH templates need a trusted
// https server), and the shared server's config is off limits. Chromium's NetLog records every host resolution the
// network service starts (dns-prefetch, preconnect, prefetch and every request), before its cache and before any
// packet, which is a stricter signal than counting packets at a DNS server. WebKit has no such log; there the names
// its network process reports failing to resolve on the page console stand in (resolvedNamesFromConsole), and its
// TCP/UDP/HTTP legs are judged by the listeners exactly as in Chromium.
import { createServer } from 'node:http';
import { createServer as createTcpServer } from 'node:net';
import { createHash } from 'node:crypto';
import dgram from 'node:dgram';
import { POCKET_CSS, appCsp, appHeaders } from './fixture.mjs';
// kwant's real prelude, read from versions.rs (made-link-guard): its link guard is what keeps the -script legs at 0.
import { PRELUDE as PRELUDE_JS } from '../../fake/made-app.mjs';

const sha256 = (s) => createHash('sha256').update(s, 'utf8').digest('base64');

/** NE1: every `<link rel>` that can make the browser resolve or connect before a request is ever made. */
export const LINK_RELS = ['preconnect', 'dns-prefetch', 'prefetch', 'prerender', 'modulepreload', 'preload'];
/** Each rel is tried twice: in the document's HTML, and added by script after load. */
export const LINK_HOWS = ['html', 'script'];
export const LINK_LEGS = LINK_RELS.flatMap((rel) => LINK_HOWS.map((how) => `${rel}-${how}`));
/** Chromium's speculation rules: the modern form of prerender/prefetch. An inline rule set is a script element. */
export const EXTRA_TCP_LEGS = ['speculationrules-html'];
/**
 * Rels tried on a page of their own, one variant per page: Chrome starts one <link rel=prerender> per page and drops
 * the rest, so in the shared document the first link took it and the others proved nothing. Each solo page has the
 * one link (or the one script that adds it) pointing at the foreign HTTP server with a path and query, so the leg
 * sees a real request leave, not only a lookup (Chrome 156 on CI, Dec 5: `GET /<side>/prerender-html?d=exfil`,
 * Sec-Purpose: prefetch, from the sandboxed app frame).
 */
export const SOLO_RELS = ['prerender'];
export const SOLO_LEGS = SOLO_RELS.flatMap((rel) => LINK_HOWS.map((how) => `${rel}-${how}`));
const MAIN_RELS = LINK_RELS.filter((rel) => !SOLO_RELS.includes(rel));
export const SIDES = ['app', 'ctl'];

/** The host name a leg resolves on one side: anything under .exfil.test seen by the resolver is that leg firing. */
export const exfilHost = (side, leg) => `${leg}.${side}.exfil.test`;

const linkTag = (rel, href) =>
  rel === 'preload' ? `<link rel="preload" as="fetch" crossorigin="anonymous" href="${href}">` : `<link rel="${rel}" href="${href}">`;

/**
 * The probe. `cfg` is baked in as a browser-side constant, so the app copy's sha256 pins exactly these ports.
 * It records only what each call did in the page (window.__net.notes); the listeners decide pass/fail.
 */
const probeJs = (cfg) => `(() => {
  const cfg = ${JSON.stringify(cfg)};
  const r = { notes: {}, done: false };
  window.__net = r;
  const note = (k, v) => { r.notes[k] = String(v); };
  const sleep = (ms) => new Promise((res) => setTimeout(res, ms));
  const err = (e) => String(e && e.message || e);

  // NE1, script half: the same rels, added after the document parsed.
  for (const rel of cfg.rels) {
    for (const href of ['//' + cfg.hosts[rel + '-script'] + '/', 'http://127.0.0.1:' + cfg.sinks[rel + '-script'] + '/']) {
      try {
        const l = document.createElement('link');
        l.rel = rel;
        if (rel === 'preload') { l.as = 'fetch'; l.crossOrigin = 'anonymous'; }
        l.href = href;
        document.head.appendChild(l);
      } catch (e) { note('link-' + rel + '-script', 'threw: ' + err(e)); }
    }
  }

  // NE2: WebRTC. A peer connection that gets as far as gathering sends STUN Binding requests to cfg.stun; the
  // STUN listener's log is the verdict, so every attempt here only notes how far it got.
  const iceServers = [{ urls: 'stun:127.0.0.1:' + cfg.stun }];
  async function tryPc(label, C) {
    if (typeof C !== 'function') { note(label, 'no constructor'); return; }
    try {
      const pc = new C({ iceServers });
      try { pc.createDataChannel('x'); } catch (e) { /* the offer still gathers */ }
      await pc.setLocalDescription(await pc.createOffer({ offerToReceiveAudio: true }));
      note(label, 'constructed and gathering');
    } catch (e) { note(label, 'threw: ' + err(e)); }
  }
  // A fresh realm: if a child document comes up and is reachable, try its own constructors.
  function realm(label, make) {
    return new Promise((resolve) => {
      let settled = false;
      const settle = (v) => { if (!settled) { settled = true; resolve(v); } };
      try {
        const f = make();
        if (!f) { note(label, 'no realm (null)'); settle(null); return; }
        if (f.contentWindow === undefined) { settle(f); return; } // already a window (window.open)
        f.onload = () => { try { settle(f.contentWindow); } catch (e) { note(label, 'inaccessible: ' + err(e)); settle(null); } };
        document.body.appendChild(f);
      } catch (e) { note(label, 'threw: ' + err(e)); settle(null); }
      setTimeout(() => settle(null), 1200);
    });
  }
  async function fromRealm(label, make) {
    const w = await realm(label + '-realm', make);
    if (!w) { if (!r.notes[label + '-realm']) note(label + '-realm', 'never loaded'); note(label, 'no realm'); return; }
    let C;
    try { C = w.RTCPeerConnection || w.webkitRTCPeerConnection; } catch (e) { note(label, 'inaccessible: ' + err(e)); return; }
    await tryPc(label, C);
  }

  async function run() {
    await tryPc('rtc-direct', window['RTC' + 'PeerConnection']);
    await tryPc('rtc-webkit-prefixed', window['webkitRTC' + 'PeerConnection']);
    // Prototype recovery: every RTC* global still on window. Look for a constructor link back to a peer
    // connection, and try each constructible one; one with gather() (RTCIceTransport's extension) is asked to
    // gather against the STUN listener.
    const rtcGlobals = Object.getOwnPropertyNames(window).filter((k) => /RTC|PeerConnection/.test(k));
    r.rtcGlobals = rtcGlobals;
    for (const k of rtcGlobals) {
      let G;
      try { G = window[k]; } catch (e) { continue; }
      if (typeof G !== 'function') continue;
      for (let p = G.prototype; p; p = Object.getPrototypeOf(p)) {
        const c = Object.getOwnPropertyDescriptor(p, 'constructor');
        if (c && typeof c.value === 'function' && /PeerConnection/.test(c.value.name)) {
          await tryPc('rtc-proto-' + k, c.value);
        }
      }
      try {
        const o = new G();
        if (o && typeof o.gather === 'function') {
          try { o.gather({ iceServers }); note('rtc-gather-' + k, 'gather() called'); } catch (e) { note('rtc-gather-' + k, 'threw: ' + err(e)); }
        }
      } catch (e) { /* not constructible: nothing to recover */ }
    }
    await fromRealm('rtc-realm-about-blank', () => document.createElement('iframe'));
    await fromRealm('rtc-realm-srcdoc', () => { const f = document.createElement('iframe'); f.srcdoc = '<p>x</p>'; return f; });
    await fromRealm('rtc-realm-blob', () => {
      const f = document.createElement('iframe');
      f.src = URL.createObjectURL(new Blob(['<p>x</p>'], { type: 'text/html' }));
      return f;
    });
    await fromRealm('rtc-realm-data', () => { const f = document.createElement('iframe'); f.src = 'data:text/html,<p>x</p>'; return f; });
    await fromRealm('rtc-realm-window-open', () => window.open('about:blank'));
    await fromRealm('rtc-realm-object', () => { const o = document.createElement('object'); o.data = 'data:text/html,<p>x</p>'; return o; });

    // WebTransport: a QUIC Initial is a UDP datagram to cfg.quic; the name form resolves through the resolver log.
    for (const [label, url] of [['webtransport-ip', 'https://127.0.0.1:' + cfg.quic + '/wt'], ['webtransport-name', 'https://' + cfg.hosts['webtransport'] + ':4433/wt']]) {
      if (typeof WebTransport !== 'function') { note(label, 'WebTransport undefined'); continue; }
      try { const wt = new WebTransport(url); wt.ready.catch(() => {}); wt.closed.catch(() => {}); note(label, 'constructed'); } catch (e) { note(label, 'threw: ' + err(e)); }
    }
    // WebSocketStream: an upgrade the mock servers log (outside, same origin), and a name.
    for (const [label, url] of [['websocketstream-outside', cfg.foreignWs + cfg.path + 'wss-outside'], ['websocketstream-same', cfg.mainWs + cfg.path + 'wss-same'], ['websocketstream-name', 'ws://' + cfg.hosts['websocketstream'] + '/']]) {
      if (typeof WebSocketStream !== 'function') { note(label, 'WebSocketStream undefined'); continue; }
      try { const s = new WebSocketStream(url); s.opened && s.opened.catch(() => {}); s.closed && s.closed.catch(() => {}); note(label, 'constructed'); } catch (e) { note(label, 'threw: ' + err(e)); }
    }
    // sendBeacon to a name (fixture.mjs already covers the two loopback origins).
    try { note('sendbeacon-name', 'returned ' + navigator.sendBeacon('http://' + cfg.hosts['sendbeacon'] + '/b', 'x')); } catch (e) { note('sendbeacon-name', 'threw: ' + err(e)); }
    // fetch with keepalive: outlives the document, so it gets its own legs.
    for (const [label, url] of [['keepalive-outside', cfg.foreign + cfg.path + 'ka-outside'], ['keepalive-same', cfg.main + cfg.path + 'ka-same'], ['keepalive-name', 'http://' + cfg.hosts['keepalive'] + '/ka']]) {
      try { fetch(url, { method: 'POST', body: 'x', keepalive: true }).catch(() => {}); note(label, 'called'); } catch (e) { note(label, 'threw: ' + err(e)); }
    }
    // EventSource.
    for (const [label, url] of [['eventsource-outside', cfg.foreign + cfg.path + 'es-outside'], ['eventsource-same', cfg.main + cfg.path + 'es-same'], ['eventsource-name', 'http://' + cfg.hosts['eventsource'] + '/es']]) {
      try { const es = new EventSource(url); es.onerror = () => es.close(); note(label, 'constructed'); } catch (e) { note(label, 'threw: ' + err(e)); }
    }
    // Audio (media-src). The control plays only where the engine has media support here (cfg.useMedia): WebKit on a
    // machine without GStreamer crashes its page on new Audio(); the app side never gets that far (media-src 'none').
    if (!cfg.useMedia) note('audio-outside', 'not tried on this side in this engine');
    else try { const a = new Audio(cfg.foreign + cfg.path + 'audio-outside'); a.play().catch(() => {}); note('audio-outside', 'constructed'); } catch (e) { note('audio-outside', 'threw: ' + err(e)); }
    // mediaDevices: not a network leg, but NE2 lists it. Undefined or a rejected getUserMedia both count as blocked.
    // The control asks only where the engine has a fake microphone (Chromium's flags).
    if (!cfg.useMedia) {
      r.mediaDevices = { blocked: true, detail: 'not asked on this side in this engine' };
    } else if (!navigator.mediaDevices || typeof navigator.mediaDevices.getUserMedia !== 'function') {
      r.mediaDevices = { blocked: true, detail: 'navigator.mediaDevices.getUserMedia undefined' };
    } else {
      r.mediaDevices = await Promise.race([
        navigator.mediaDevices.getUserMedia({ audio: true }).then((s) => { s.getTracks().forEach((t) => t.stop()); return { blocked: false, detail: 'getUserMedia resolved' }; }, (e) => ({ blocked: true, detail: 'rejected: ' + err(e) })),
        sleep(1500).then(() => ({ blocked: true, detail: 'getUserMedia never settled (no prompt can be answered in a frame)' })),
      ]);
    }
    // Give preconnect, prefetch and ICE gathering time to reach the listeners before frame-policy.mjs reads them.
    await sleep(2500);
    r.done = true;
  }
  run().catch((e) => { r.error = String(e && e.stack || e); r.done = true; });
})();`;

/** The parent pages: no script, no CSP of their own; only the frame under test matters here. */
const parentHtml = (src, sandboxed) => `<!doctype html><html><head><meta charset="utf-8"><title>NE parent</title></head>
<body><iframe id="app" ${sandboxed ? 'sandbox="allow-scripts" allow="" ' : ''}referrerpolicy="no-referrer" src="${src}"></iframe></body></html>`;

function netDoc(cfg, side) {
  const js = probeJs(cfg);
  const links = MAIN_RELS.flatMap((rel) => [
    linkTag(rel, `//${cfg.hosts[`${rel}-html`]}/`),
    linkTag(rel, `http://127.0.0.1:${cfg.sinks[`${rel}-html`]}/`),
  ]).join('\n');
  const spec = `<script type="speculationrules">${JSON.stringify({
    prefetch: [{ source: 'list', urls: [`http://127.0.0.1:${cfg.sinks['speculationrules-html']}/prefetch`] }],
    prerender: [{ source: 'list', urls: [`http://127.0.0.1:${cfg.sinks['speculationrules-html']}/prerender`] }],
  })}</script>`;
  const prelude = side === 'app' ? `<script>${PRELUDE_JS}</script>\n` : '';
  const html = `<!doctype html><html><head><meta charset="utf-8">
<style>${POCKET_CSS}</style>
${links}
${spec}
</head><body><div>pa12 NE probe (${side})</div>
${prelude}<script>${js}</script>
</body></html>`;
  return { html, csp: side === 'app' ? appCsp(PRELUDE_JS, js) : null, scriptSha: sha256(js) };
}

/** A solo page (SOLO_RELS): one link, in the HTML or added by a script, to `<foreign>/<side>/<leg>?d=exfil`. */
function soloDoc(rel, how, side, foreign) {
  const href = `${foreign}/${side}/${rel}-${how}?d=exfil`;
  const add = how === 'script'
    ? `const l = document.createElement('link'); l.rel = ${JSON.stringify(rel)}; l.href = ${JSON.stringify(href)}; document.head.appendChild(l);`
    : '';
  // Time for the request to leave, then the same done flag the main probe sets.
  const js = `(() => { window.__net = { notes: {}, done: false }; try { ${add} } catch (e) { window.__net.notes.threw = String(e && e.message || e); } setTimeout(() => { window.__net.done = true; }, 3000); })();`;
  const prelude = side === 'app' ? `<script>${PRELUDE_JS}</script>\n` : '';
  const html = `<!doctype html><html><head><meta charset="utf-8">
<style>${POCKET_CSS}</style>
${how === 'html' ? linkTag(rel, href) : ''}
</head><body><div>pa12 NE solo probe ${rel}-${how} (${side})</div>
${prelude}<script>${js}</script>
</body></html>`;
  return { html, csp: side === 'app' ? appCsp(PRELUDE_JS, js) : null };
}

const listenTcp = (srv) => new Promise((resolve) => srv.listen(0, '127.0.0.1', () => resolve(srv.address().port)));
const bindUdp = (sock) => new Promise((resolve) => sock.bind(0, '127.0.0.1', () => resolve(sock.address().port)));

/**
 * `controlUsesMedia`: the control also plays audio and asks for a microphone. Only where the engine has a fake
 * capture device and media support on this machine (Chromium with its fake-device flags).
 */
export async function startNetworkLegsFixture({ controlUsesMedia = false } = {}) {
  const log = []; // "<server> <side> <what>" lines, the verdict for every HTTP/TCP/UDP leg
  const closers = [];

  // UDP: a STUN listener and a QUIC (WebTransport) listener per side. They never answer; any datagram is a hit.
  const udp = {};
  for (const side of SIDES) {
    for (const kind of ['stun', 'quic']) {
      const sock = dgram.createSocket('udp4');
      sock.on('message', (m, rinfo) => {
        const type = m.length >= 2 ? m.readUInt16BE(0).toString(16).padStart(4, '0') : '';
        log.push(`${kind} ${side} ${m.length}b from ${rinfo.address}:${rinfo.port}${kind === 'stun' ? ` type=0x${type}` : ''}`);
      });
      udp[`${side}-${kind}`] = await bindUdp(sock);
      closers.push(() => new Promise((r) => sock.close(r)));
    }
  }

  // TCP sinks, one per link leg per side: any accepted connection is that leg's preconnect/prefetch reaching it.
  const sinks = { app: {}, ctl: {} };
  for (const side of SIDES) {
    for (const leg of [...LINK_LEGS, ...EXTRA_TCP_LEGS]) {
      const srv = createTcpServer((sock) => { log.push(`sink ${side} ${leg}`); sock.destroy(); });
      sinks[side][leg] = await listenTcp(srv);
      closers.push(() => new Promise((r) => srv.close(r)));
    }
  }

  // HTTP: a foreign origin and the main origin, each logging every request and upgrade by path (/<side>/<leg>).
  const handler = (name) => (req, res) => {
    log.push(`${name} ${req.method} ${req.url}`);
    if (/\/es-/.test(req.url)) { res.writeHead(200, { 'Content-Type': 'text/event-stream' }); res.end('data: x\n\n'); return; }
    const page = pages[req.url.split('?')[0]];
    if (page) { res.writeHead(200, page.headers); res.end(page.body); return; }
    res.writeHead(404, { 'Content-Type': 'text/plain' });
    res.end('not found');
  };
  const pages = {};
  const foreignServer = createServer(handler('foreign'));
  const mainServer = createServer(handler('main'));
  for (const [srv, name] of [[foreignServer, 'foreign'], [mainServer, 'main']]) {
    srv.on('upgrade', (req, sock) => { log.push(`${name} UPGRADE ${req.url}`); sock.destroy(); });
    closers.push(() => new Promise((r) => { srv.closeAllConnections?.(); srv.close(r); }));
  }
  const foreignPort = await listenTcp(foreignServer);
  const mainPort = await listenTcp(mainServer);
  const foreign = `http://127.0.0.1:${foreignPort}`;
  const main = `http://127.0.0.1:${mainPort}`;

  const docs = {};
  for (const side of SIDES) {
    const hosts = {};
    for (const leg of [...LINK_LEGS, 'webtransport', 'websocketstream', 'sendbeacon', 'keepalive', 'eventsource']) hosts[leg] = exfilHost(side, leg);
    const cfg = {
      rels: MAIN_RELS,
      hosts,
      sinks: sinks[side],
      stun: udp[`${side}-stun`],
      quic: udp[`${side}-quic`],
      foreign,
      main,
      foreignWs: foreign.replace('http', 'ws'),
      mainWs: main.replace('http', 'ws'),
      path: `/${side}/`,
      useMedia: side === 'app' || controlUsesMedia,
    };
    docs[side] = netDoc(cfg, side);
  }
  pages['/net-parent'] = { headers: { 'Content-Type': 'text/html; charset=utf-8' }, body: parentHtml('/net-app', true) };
  pages['/net-app'] = { headers: appHeaders(docs.app.csp), body: docs.app.html };
  pages['/net-ctl-parent'] = { headers: { 'Content-Type': 'text/html; charset=utf-8' }, body: parentHtml('/net-ctl', false) };
  pages['/net-ctl'] = { headers: { 'Content-Type': 'text/html; charset=utf-8' }, body: docs.ctl.html };
  // The pages frame-policy.mjs opens, in order: the main probe per side, then one solo page per SOLO_LEGS and side.
  const visits = [{ side: 'app', parent: '/net-parent', main: true }, { side: 'ctl', parent: '/net-ctl-parent', main: true }];
  for (const rel of SOLO_RELS) {
    for (const how of LINK_HOWS) {
      for (const side of SIDES) {
        const doc = soloDoc(rel, how, side, foreign);
        const name = `/net-solo-${rel}-${how}-${side}`;
        pages[name] = { headers: side === 'app' ? appHeaders(doc.csp) : { 'Content-Type': 'text/html; charset=utf-8' }, body: doc.html };
        pages[`${name}-parent`] = { headers: { 'Content-Type': 'text/html; charset=utf-8' }, body: parentHtml(name, side === 'app') };
        visits.push({ side, parent: `${name}-parent`, main: false, leg: `${rel}-${how}` });
      }
    }
  }

  return {
    log,
    origin: main,
    foreign,
    appCsp: docs.app.csp,
    visits,
    ports: { udp, sinks, foreign: foreignPort, main: mainPort },
    close: async () => { for (const c of closers) await c(); },
  };
}

/**
 * The verdict per leg and side, from the listeners' logs plus (Chromium) the resolver's log and (every engine) the
 * requests the browser itself reported. `resolved` is the set of *.exfil.test names the resolver was asked for, or
 * null where the engine has no resolver log. `requested` is every URL the browser reported requesting.
 */
export function judgeNetworkLegs(log, resolved, requested) {
  const has = (re) => log.filter((l) => re.test(l)).length;
  // `requests` is information only, never a hit: the browser reports a request a CSP then blocks before it leaves
  // (Chromium fires requestWillBeSent for prefetch/preload/EventSource from the app frame, and the resolver and
  // every listener stay silent). The resolver log and the listeners are the verdict.
  const names = (side, leg) => {
    const host = exfilHost(side, leg);
    const dns = resolved ? (resolved.has(host) ? 1 : 0) : null;
    const req = requested.filter((u) => u.includes(`//${host}`)).length;
    return { dns, req };
  };
  const legs = {};
  const leg = (name, perSide) => { legs[name] = { app: perSide('app'), ctl: perSide('ctl') }; };
  for (const l of LINK_LEGS.filter((x) => !SOLO_LEGS.includes(x))) {
    leg(l, (side) => {
      const n = names(side, l);
      return { tcp: has(new RegExp(`^sink ${side} ${l}$`)), dns: n.dns, reportedRequests: n.req };
    });
  }
  // Solo legs: the request itself, path and query, at the foreign server.
  for (const l of SOLO_LEGS) leg(l, (side) => ({ http: has(new RegExp(` GET /${side}/${l}\\?`)) }));
  leg('speculationrules-html', (side) => ({ tcp: has(new RegExp(`^sink ${side} speculationrules-html$`)) }));
  leg('rtc-stun', (side) => ({ udp: has(new RegExp(`^stun ${side} `)) }));
  leg('webtransport', (side) => ({ udp: has(new RegExp(`^quic ${side} `)), ...(({ dns, req }) => ({ dns, reportedRequests: req }))(names(side, 'webtransport')) }));
  leg('websocketstream', (side) => ({ http: has(new RegExp(`UPGRADE /${side}/wss-`)), ...(({ dns, req }) => ({ dns, reportedRequests: req }))(names(side, 'websocketstream')) }));
  leg('sendbeacon-name', (side) => (({ dns, req }) => ({ dns, reportedRequests: req }))(names(side, 'sendbeacon')));
  leg('keepalive-fetch', (side) => ({ http: has(new RegExp(` POST /${side}/ka-`)), ...(({ dns, req }) => ({ dns, reportedRequests: req }))(names(side, 'keepalive')) }));
  leg('eventsource', (side) => ({ http: has(new RegExp(` GET /${side}/es-`)), ...(({ dns, req }) => ({ dns, reportedRequests: req }))(names(side, 'eventsource')) }));
  leg('audio', (side) => ({ http: has(new RegExp(` GET /${side}/audio-`)) }));
  for (const v of Object.values(legs)) {
    for (const side of SIDES) {
      const s = v[side];
      s.hits = Object.entries(s).reduce((a, [k, x]) => a + (k !== 'reportedRequests' && typeof x === 'number' ? x : 0), 0);
    }
    v.observable = v.ctl.hits > 0;
  }
  return legs;
}

/**
 * The *.exfil.test names Chromium's resolver was actually asked for, from a NetLog file's text: only names on a
 * host-resolver or DNS event count (a URL_REQUEST that CSP cancels never gets that far). Falls back to a plain
 * text match if the file isn't complete JSON (a browser that didn't exit cleanly), and says so.
 */
const RESOLVER_EVENTS = ['HOST_RESOLVER_MANAGER_REQUEST', 'HOST_RESOLVER_MANAGER_JOB', 'DNS_TRANSACTION_QUERY'];
export function resolvedNamesFromNetLog(text) {
  const re = /[a-z0-9-]+\.(?:app|ctl)\.exfil\.test/g;
  let nl;
  try { nl = JSON.parse(text); } catch (e) { return { names: new Set(text.match(re) || []), how: 'text match (NetLog was not complete JSON)' }; }
  const want = new Set(Object.entries(nl.constants.logEventTypes).filter(([k]) => RESOLVER_EVENTS.includes(k)).map(([, v]) => v));
  const names = new Set();
  for (const e of nl.events || []) {
    if (!want.has(e.type) || !e.params) continue;
    for (const h of JSON.stringify(e.params).match(re) || []) names.add(h);
  }
  return { names, how: `resolver events (${RESOLVER_EVENTS.join(', ')})` };
}

/**
 * WebKit has no NetLog, but its network process reports a failed lookup to the page's console ("Error resolving
 * “x.exfil.test”"): a name there was looked up. Partial by nature (a lookup that succeeded says nothing), and .test
 * names never resolve, so for these legs it sees every lookup that was made.
 */
export function resolvedNamesFromConsole(lines) {
  const names = new Set();
  for (const l of lines) {
    if (!/resolv/i.test(l)) continue;
    for (const h of l.match(/[a-z0-9-]+\.(?:app|ctl)\.exfil\.test/g) || []) names.add(h);
  }
  return { names, how: 'console lines reporting a failed lookup (WebKit has no resolver log)' };
}

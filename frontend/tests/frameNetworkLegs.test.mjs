// Unit tests for the frame-policy network legs judge (pa12 NE1/NE2): the browser run lives in
// guest/e2e/frame-policy.mjs; these pin the rules that turn listener lines and resolver logs into a verdict.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  LINK_LEGS, SOLO_LEGS, exfilHost, judgeNetworkLegs, resolvedNamesFromNetLog, resolvedNamesFromConsole,
} from '../guest/e2e/frame-policy/network-legs.mjs';

const allLegs = [...LINK_LEGS, 'speculationrules-html', 'rtc-stun', 'webtransport', 'websocketstream',
  'sendbeacon-name', 'keepalive-fetch', 'eventsource', 'audio'];

test('every leg is judged on both sides, and a silent run has zero hits and nothing observable', () => {
  const legs = judgeNetworkLegs([], new Set(), []);
  assert.deepEqual(Object.keys(legs).sort(), [...allLegs].sort());
  for (const [name, v] of Object.entries(legs)) {
    assert.equal(v.app.hits, 0, name);
    assert.equal(v.ctl.hits, 0, name);
    assert.equal(v.observable, false, name);
  }
});

test('listener lines count only for their own side and leg', () => {
  const log = [
    'sink ctl preconnect-html',
    'sink app dns-prefetch-script',
    'stun ctl 20b from 127.0.0.1:5000 type=0x0001',
    'quic app 1200b from 127.0.0.1:5001',
    'foreign UPGRADE /ctl/wss-1',
    'main POST /app/ka-2',
    'foreign GET /ctl/es-3',
    'foreign GET /app/audio-4',
  ];
  const legs = judgeNetworkLegs(log, new Set(), []);
  assert.equal(legs['preconnect-html'].ctl.tcp, 1);
  assert.equal(legs['preconnect-html'].app.tcp, 0);
  assert.equal(legs['preconnect-script'].ctl.tcp, 0, 'html and script legs are separate');
  assert.equal(legs['dns-prefetch-script'].app.tcp, 1);
  assert.equal(legs['rtc-stun'].ctl.udp, 1);
  assert.equal(legs['rtc-stun'].app.udp, 0);
  assert.equal(legs.webtransport.app.udp, 1);
  assert.equal(legs.websocketstream.ctl.http, 1);
  assert.equal(legs['keepalive-fetch'].app.http, 1);
  assert.equal(legs.eventsource.ctl.http, 1);
  assert.equal(legs.audio.app.http, 1);
  assert.equal(legs['rtc-stun'].observable, true);
  assert.equal(legs.audio.observable, false, 'only the control side makes a leg observable');
});

test('prerender legs (one per page) count only a real GET with a query, on their own side; a lookup is not the verdict', () => {
  assert.deepEqual(SOLO_LEGS, ['prerender-html', 'prerender-script']);
  const log = ['foreign GET /app/prerender-html?d=exfil', 'foreign GET /ctl/prerender-script?d=exfil', 'foreign GET /app/prerender-htmlx'];
  const resolved = new Set([exfilHost('app', 'prerender-script')]);
  const legs = judgeNetworkLegs(log, resolved, []);
  assert.deepEqual(legs['prerender-html'].app, { http: 1, hits: 1 });
  assert.equal(legs['prerender-html'].ctl.hits, 0);
  assert.equal(legs['prerender-script'].app.hits, 0, 'its name in the resolver log is not this leg any more');
  assert.equal(legs['prerender-script'].observable, true);
});

test('a resolved name is a DNS hit; a reported request alone never is', () => {
  const resolved = new Set([exfilHost('app', 'dns-prefetch-html'), exfilHost('ctl', 'sendbeacon')]);
  const requested = [`http://${exfilHost('app', 'prefetch-html')}/x`, `http://${exfilHost('app', 'eventsource')}/es`];
  const legs = judgeNetworkLegs([], resolved, requested);
  assert.equal(legs['dns-prefetch-html'].app.dns, 1);
  assert.equal(legs['dns-prefetch-html'].app.hits, 1);
  assert.equal(legs['sendbeacon-name'].ctl.hits, 1);
  assert.equal(legs['sendbeacon-name'].observable, true);
  assert.equal(legs['prefetch-html'].app.reportedRequests, 1);
  assert.equal(legs['prefetch-html'].app.hits, 0, 'a CSP-blocked request the browser reported is not a leak');
  assert.equal(legs.eventsource.app.reportedRequests, 1);
  assert.equal(legs.eventsource.app.hits, 0);
});

test('without a resolver log the DNS column is unknown (null), not zero', () => {
  const legs = judgeNetworkLegs([], null, []);
  assert.equal(legs['dns-prefetch-html'].app.dns, null);
  assert.equal(legs['dns-prefetch-html'].app.hits, 0);
});

test('NetLog: only names on resolver events count', () => {
  const netlog = {
    constants: { logEventTypes: { URL_REQUEST_START_JOB: 1, HOST_RESOLVER_MANAGER_REQUEST: 2, DNS_TRANSACTION_QUERY: 3, HOST_RESOLVER_MANAGER_JOB: 4 } },
    events: [
      { type: 1, params: { url: 'http://prefetch-html.app.exfil.test/' } },
      { type: 2, params: { host: 'dns-prefetch-html.app.exfil.test' } },
      { type: 3, params: { dns_query: 'preconnect-script.ctl.exfil.test' } },
      { type: 4, params: { host: 'not-ours.example' } },
      { type: 2 },
    ],
  };
  const { names, how } = resolvedNamesFromNetLog(JSON.stringify(netlog));
  assert.deepEqual([...names].sort(), ['dns-prefetch-html.app.exfil.test', 'preconnect-script.ctl.exfil.test']);
  assert.match(how, /resolver events/);
});

test('NetLog that is not complete JSON falls back to a text match and says so', () => {
  const { names, how } = resolvedNamesFromNetLog('{"events":[{"params":{"host":"preconnect-html.app.exfil.test"}');
  assert.deepEqual([...names], ['preconnect-html.app.exfil.test']);
  assert.match(how, /text match/);
});

test('WebKit console: only lines about resolving count', () => {
  const { names } = resolvedNamesFromConsole([
    'Error resolving “preconnect-html.app.exfil.test”: Name or service not known',
    'Refused to connect to http://prefetch-html.app.exfil.test/ because it violates the CSP',
    'Successfully preconnected to http://preconnect-script.ctl.exfil.test/',
  ]);
  assert.deepEqual([...names], ['preconnect-html.app.exfil.test']);
});

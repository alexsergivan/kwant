// make_video's network cut, preloaded into every Node process of a render (NODE_OPTIONS=--require).
// Sockets may only reach loopback or a unix path, and DNS answers nothing. Chrome reaches the page
// only through HyperFrames' own proxy (PRODUCER_RESTRICT_PAGE_NETWORK, which already refuses
// loopback and private addresses except its page server), and that proxy is Node: so the page has
// no way out either. Tested in core-trial.md §4 with a composition that fetches outside.
'use strict';
const net = require('net');
const dns = require('dns');
// exact: a name that only starts with "127." (127.x.nip.io) is not loopback
const ok = (h) => h === undefined || h === 'localhost' || h === '::1' || /^127(\.\d{1,3}){3}$/.test(String(h));
const refuse = (h) => Object.assign(new Error(`kwant: the network is off while a video renders (${h})`), { code: 'ECONNREFUSED' });
const connect = net.Socket.prototype.connect;
net.Socket.prototype.connect = function (...a) {
  // net.connect() hands over its normalised [options, cb] array; direct callers pass (options|port, host?)
  const first = Array.isArray(a[0]) ? a[0][0] : a[0];
  const o = first && typeof first === 'object' ? first : { port: first, host: typeof a[1] === 'string' ? a[1] : undefined };
  if (o.path === undefined && !ok(o.host)) {
    process.nextTick(() => this.destroy(refuse(o.host)));
    return this;
  }
  return connect.apply(this, a);
};
const notFound = (h) => Object.assign(new Error(`kwant: no DNS while a video renders (${h})`), { code: 'ENOTFOUND' });
const lookup = dns.lookup;
dns.lookup = function (h, o, cb) {
  if (typeof o === 'function') cb = o;
  if (ok(h)) return lookup.apply(this, arguments);
  process.nextTick(() => cb(notFound(h)));
};
const lookupP = dns.promises.lookup;
dns.promises.lookup = async (h, o) => { if (ok(h)) return lookupP(h, o); throw notFound(h); };
for (const k of ['resolve', 'resolve4', 'resolve6', 'resolveAny', 'resolveCname', 'resolveTxt']) {
  dns[k] = (h, ...r) => { const cb = r.pop(); process.nextTick(() => cb(notFound(h))); };
  dns.promises[k] = async (h) => { throw notFound(h); };
}

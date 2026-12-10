// cb7 import-browser-passwords: a browser's password export, read in the page. Fixtures use each
// browser's real header row (Chrome with and without `note`, Edge, Brave, Firefox, Safari) and the
// rows that trip parsers up. Nothing from the file may reach console.* or Web Storage.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  export * from './src/passwordImport';
`);

const CRLF = (s) => s.replace(/\n/g, '\r\n');

// ---------------------------------------------------------------- fixtures (real header rows)

const CHROME_OLD = `name,url,username,password
example.com,https://example.com/login,alice,DUMMY-PW-1
"Shop, Inc",https://shop.test:8443/account?next=%2F,"bob@shop.test","DUMMY-PW-""quoted"",comma"
`;

const CHROME_NOTE = `name,url,username,password,note
example.com,https://example.com/,alice,DUMMY-PW-1,
bank.test,https://bank.test/,carol,DUMMY-PW-2,"line one
line two, with a comma"
android,android://AbC123==@com.example.app/,dave,DUMMY-PW-APP,
blank.test,https://blank.test/,erin,,
example.com,https://example.com/other,alice,DUMMY-PW-DUP,
`;

// Edge writes Chrome's file (newer Edge adds note too)
const EDGE = CRLF(`name,url,username,password,note
login.live.com,https://login.live.com/,me@outlook.test,DUMMY-PW-EDGE,
intranet,http://intranet.local:8080/,me,DUMMY-PW-HTTP,
`);

// Brave writes Chrome's file; this one starts with a UTF-8 BOM
const BRAVE = `﻿name,url,username,password,note
github.com,https://github.com/session,octo,DUMMY-PW-BRAVE,
settings,chrome://settings/,x,DUMMY-PW-CHROME-URL,
`;

const FIREFOX = `"url","username","password","httpRealm","formActionOrigin","guid","timeCreated","timeLastUsed","timePasswordChanged"
"https://www.mozilla.org","fox","DUMMY-PW-FOX","","https://www.mozilla.org","{0b9c1b8c-1111-2222-3333-444455556666}","1700000000000","1700000000000","1700000000000"
"chrome://FirefoxAccounts","acc","DUMMY-PW-FXA","Firefox Accounts credentials","","{aaaaaaaa-1111-2222-3333-444455556666}","1700000000000","1700000000000","1700000000000"
"https://www.mozilla.org","fox","DUMMY-PW-FOX-AGAIN","","https://www.mozilla.org","{bbbbbbbb-1111-2222-3333-444455556666}","1700000000000","1700000000000","1700000000000"
`;

const SAFARI = `Title,URL,Username,Password,Notes,OTPAuth
apple.com (me@icloud.test),https://appleid.apple.com/,me@icloud.test,DUMMY-PW-SAFARI,,otpauth://totp/Apple:me?secret=DUMMYOTPSECRET&issuer=Apple
notes.test,https://notes.test/,n,DUMMY-PW-NOTES,"a ""quoted"" note
over two lines",
no-url,,u,DUMMY-PW-NOURL,,
`;

const UNKNOWN = `login_uri,login_username,login_password
https://x.test,u,DUMMY-PW-X
`;

const sites = (plan) => m.previewRows(plan).map((r) => `${r.site} ${r.username}`);

// ---------------------------------------------------------------- CSV

test('CSV: quoted commas, doubled quotes, newlines inside quotes, CRLF and a BOM', () => {
  assert.deepEqual(m.parseCsv('﻿a,b\r\n"x, y","say ""hi""\r\nthere"\r\n\r\n,last'), [
    ['a', 'b'],
    ['x, y', 'say "hi"\r\nthere'],
    ['', 'last'],
  ]);
  assert.deepEqual(m.parseCsv('a,b\n1,2'), [['a', 'b'], ['1', '2']], 'no newline at the end');
});

// ---------------------------------------------------------------- each browser

test('Chrome without note: header found, quoted comma and doubled quotes kept in the password', () => {
  const p = m.planImport(CHROME_OLD, []);
  assert.equal(p.format, 'chrome');
  assert.equal(p.rows, 2);
  assert.deepEqual(p.toAdd, [
    { origin: 'https://example.com', username: 'alice', password: 'DUMMY-PW-1' },
    { origin: 'https://shop.test:8443', username: 'bob@shop.test', password: 'DUMMY-PW-"quoted",comma' },
  ]);
});

test('Chrome with note: a newline in a note, android:// and blank passwords can’t be used, duplicates skip', () => {
  const p = m.planImport(CHROME_NOTE, []);
  assert.equal(p.format, 'chrome');
  assert.equal(p.rows, 5);
  assert.deepEqual(sites(p), ['example.com alice', 'bank.test carol']);
  assert.deepEqual(p.unusable, [
    { site: 'android://AbC123==@com.example.app/', username: 'dave', reason: 'app' },
    { site: 'blank.test', username: 'erin', reason: 'no-password' },
  ]);
  assert.deepEqual(p.duplicates, [{ origin: 'https://example.com', site: 'example.com', username: 'alice', where: 'file' }], 'first row wins');
  assert.equal(p.toAdd[0].password, 'DUMMY-PW-1');
});

test('Edge: CRLF line ends, an http address keeps its scheme', () => {
  const p = m.planImport(EDGE, []);
  assert.equal(p.format, 'chrome');
  assert.deepEqual(sites(p), ['login.live.com me@outlook.test', 'http://intranet.local:8080 me']);
  assert.equal(p.toAdd[1].origin, 'http://intranet.local:8080');
});

test('Brave: a BOM before the header, chrome:// can’t be used', () => {
  const p = m.planImport(BRAVE, []);
  assert.equal(p.format, 'chrome');
  assert.deepEqual(sites(p), ['github.com octo']);
  assert.deepEqual(p.unusable.map((u) => u.reason), ['not-web']);
});

test('Firefox: every field quoted, chrome://FirefoxAccounts can’t be used, a repeated login skips', () => {
  const p = m.planImport(FIREFOX, []);
  assert.equal(p.format, 'firefox');
  assert.deepEqual(p.toAdd, [{ origin: 'https://www.mozilla.org', username: 'fox', password: 'DUMMY-PW-FOX' }]);
  assert.deepEqual(p.unusable, [{ site: 'chrome://FirefoxAccounts', username: 'acc', reason: 'not-web' }]);
  assert.equal(p.duplicates.length, 1);
});

test('Safari: OTPAuth is never imported but counted, a multi-line note, a row without a URL', () => {
  const p = m.planImport(SAFARI, []);
  assert.equal(p.format, 'safari');
  assert.deepEqual(sites(p), ['appleid.apple.com me@icloud.test', 'notes.test n']);
  assert.equal(p.otpIgnored, 1);
  assert.deepEqual(p.unusable, [{ site: '', username: 'u', reason: 'no-address' }]);
  assert.equal(JSON.stringify(p).includes('DUMMYOTPSECRET'), false, 'the one-time code secret is not in the plan');
});

test('an unknown header is a plain error naming the browsers it reads; an empty file says so', () => {
  assert.throws(() => m.planImport(UNKNOWN, []), (e) => e instanceof m.ImportFileError && e.problem === 'unknown-format' && /Chrome, Edge, Brave, Opera, Vivaldi, Firefox or Safari/.test(e.message));
  assert.throws(() => m.planImport('', []), (e) => e.problem === 'empty');
  assert.throws(() => m.planImport('﻿\r\n', []), (e) => e.problem === 'empty');
  assert.throws(() => m.planImport('name,url,username,password\n', []), (e) => e.problem === 'empty', 'a header only is an empty export');
});

test('a login already saved here is skipped, never overwritten', () => {
  const p = m.planImport(CHROME_OLD, [{ origin: 'https://example.com', username: 'alice' }]);
  assert.deepEqual(p.toAdd.map((l) => l.username), ['bob@shop.test']);
  assert.deepEqual(p.duplicates, [{ origin: 'https://example.com', site: 'example.com', username: 'alice', where: 'saved' }]);
});

test('the preview rows and the unusable/duplicate lists carry no password', () => {
  for (const f of [CHROME_OLD, CHROME_NOTE, EDGE, BRAVE, FIREFOX, SAFARI]) {
    const p = m.planImport(f, []);
    const shown = JSON.stringify({ rows: m.previewRows(p), unusable: p.unusable, duplicates: p.duplicates });
    assert.equal(/DUMMY-PW/.test(shown), false, shown);
  }
});

test('a stray quote is a plain character: it never swallows the rows after it', () => {
  const stray = 'name,url,username,password\na,https://a.test/,u,pa"ss,word\nb,https://b.test/,v,DUMMY-PW-3\nc,https://c.test/,w,x"y"z\n';
  const p = m.planImport(stray, []);
  assert.equal(p.rows, 3);
  assert.deepEqual(p.toAdd.map((l) => [l.origin, l.username, l.password]), [
    ['https://a.test', 'u', 'pa"ss'],
    ['https://b.test', 'v', 'DUMMY-PW-3'],
    ['https://c.test', 'w', 'x"y"z'],
  ]);
  assert.deepEqual(m.parseCsv('a,"q""x"tail,b\n'), [['a', 'q"xtail', 'b']], 'text after a closing quote stays in the field');
  assert.deepEqual(m.parseCsv('a,""\n'), [['a', '']], 'an empty quoted last field is kept');
});

test('a quote still open at the end of the file is an unreadable file, not one merged login', () => {
  const open = 'name,url,username,password\na,https://a.test/,u,"DUMMY-PW-1\nb,https://b.test/,v,DUMMY-PW-2\n';
  assert.throws(() => m.planImport(open, []), (e) => e instanceof m.ImportFileError && e.problem === 'unreadable');
});

// ---------------------------------------------------------------- import

test('import sends batches, sums the answers and stops at the first failing batch', async () => {
  assert.equal(m.IMPORT_MAX, 2000, 'the server cap');
  const logins = Array.from({ length: 1201 }, (_, i) => ({ origin: `https://s${i}.test`, username: 'u', password: `DUMMY-${i}` }));
  const sent = [];
  const progress = [];
  const send = async (_id, b) => {
    sent.push(b.length);
    return { added: b.length - 1, skipped_duplicates: 1, failed: [] };
  };
  assert.equal(m.IMPORT_BATCH, 100, 'short calls: Bitwarden saves and syncs one login at a time');
  const one = await m.importLogins('k1', logins, send);
  assert.equal(sent.length, 13, 'batches of 100 by default');
  assert.deepEqual([sent[0], sent[12], one.added], [100, 1, 1188]);
  sent.length = 0;
  const ok = await m.importLogins('k1', logins, send, (d, t) => progress.push(`${d}/${t}`), 500);
  assert.deepEqual(sent, [500, 500, 201]);
  assert.deepEqual(progress, ['500/1201', '1000/1201', '1201/1201']);
  assert.deepEqual([ok.added, ok.skipped_duplicates, ok.error, ok.notSent], [1198, 3, null, 0]);

  let n = 0;
  const bad = await m.importLogins('k1', logins, async () => {
    if (++n === 2) throw new Error('Bitwarden is locked.');
    return { added: 500, skipped_duplicates: 0, failed: [{ origin: 'https://a.test', username: 'u', why: 'no password' }] };
  }, undefined, 500);
  assert.equal(n, 2, 'nothing more is sent after a failure');
  assert.deepEqual([bad.added, bad.failed.length, bad.error, bad.notSent], [500, 1, 'Bitwarden is locked.', 701]);
});

// ---------------------------------------------------------------- nothing leaks

test('nothing from the file reaches console.* or Web Storage during parse, preview and import', async () => {
  const seen = [];
  const methods = ['log', 'info', 'warn', 'error', 'debug', 'trace', 'dir', 'table'];
  const saved = Object.fromEntries(methods.map((k) => [k, console[k]]));
  for (const k of methods) console[k] = (...a) => seen.push(`console.${k} ${a.map(String).join(' ')}`);
  const store = (name) => ({
    getItem: () => null,
    setItem: (k, v) => seen.push(`${name}.setItem ${k}=${v}`),
    removeItem: () => {},
    clear: () => {},
    key: () => null,
    length: 0,
  });
  const prev = { l: globalThis.localStorage, s: globalThis.sessionStorage };
  Object.defineProperty(globalThis, 'localStorage', { value: store('localStorage'), configurable: true, writable: true });
  Object.defineProperty(globalThis, 'sessionStorage', { value: store('sessionStorage'), configurable: true, writable: true });
  try {
    for (const f of [CHROME_OLD, CHROME_NOTE, EDGE, BRAVE, FIREFOX, SAFARI]) {
      const p = m.planImport(f, [{ origin: 'https://example.com', username: 'alice' }]);
      m.previewRows(p);
      await m.importLogins('k1', p.toAdd, async () => ({ added: 1, skipped_duplicates: 0, failed: [] }));
    }
    assert.throws(() => m.planImport(UNKNOWN, []));
    await m.importLogins('k1', [{ origin: 'https://x.test', username: 'u', password: 'DUMMY-PW-FAIL' }], async () => {
      throw new Error('nope');
    });
  } finally {
    for (const k of methods) console[k] = saved[k];
    Object.defineProperty(globalThis, 'localStorage', { value: prev.l, configurable: true, writable: true });
    Object.defineProperty(globalThis, 'sessionStorage', { value: prev.s, configurable: true, writable: true });
  }
  assert.deepEqual(seen, []);
});

test('readExportFile refuses a file over 5 MB before reading it', async () => {
  await assert.rejects(m.readExportFile({ size: m.MAX_FILE_BYTES + 1 }), (e) => e.problem === 'too-big');
});

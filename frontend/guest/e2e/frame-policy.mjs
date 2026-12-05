// pa12 K1: the app-document frame policy (security-review.md section 3-4), proved in real browsers, not just read
// off the header text. Runs every check in frame-policy/fixture.mjs's probe against Chromium always, and against
// WebKit when playwright-core's webkit is installed on this machine; if it isn't, says so and moves on (the K1
// brief: "if it doesn't, say so and list the exact Safari-on-Mac steps for the Mac CI or Oleks's Mac, don't block
// on it"). Writes <out>/frame-policy-results.json and fails (non-zero exit, listing every problem) if a check that
// should hold didn't, in any engine that ran.
// Usage: PW_CORE=<playwright-core/index.mjs> CHROMIUM=<chrome> node guest/e2e/frame-policy.mjs <out dir>
import fs from 'node:fs';
import path from 'node:path';
import { startFramePolicyFixture, TODAY_CSP } from './frame-policy/fixture.mjs';
import { startNetworkLegsFixture, judgeNetworkLegs, resolvedNamesFromNetLog, resolvedNamesFromConsole } from './frame-policy/network-legs.mjs';
import os from 'node:os';

const pw = await import(process.env.PW_CORE || 'playwright-core');
const out = path.resolve(process.argv[2] || 'guest-shots');
fs.mkdirSync(out, { recursive: true });

const problems = [];
const engineResults = {};
// Checks where "pass" must be true for K1 to say the policy holds. (trusted-types-enforced is judged against
// whatever the engine supports: see the per-engine note below, not a flat pass/fail here.)
const REQUIRED = [
  'opaque-origin', 'no-parent-dom', 'no-cookie-write', 'no-local-storage', 'no-session-storage',
  'unlisted-script-blocked', 'eval-blocked', 'function-ctor-blocked',
  // QA (Rigel, pa12 K1 round 1): independent of Trusted Types - a TrustedScript minted through an allowed policy,
  // so only CSP's script-src hash allow-list can still be deciding these (frame-policy/fixture.mjs section 2b).
  'unlisted-script-blocked-independent-of-tt', 'eval-blocked-independent-of-tt',
  'fetch-outside-blocked', 'fetch-same-origin-blocked', 'websocket-outside-blocked', 'websocket-same-origin-blocked',
  'sendbeacon-outside-blocked', 'sendbeacon-same-origin-blocked', 'img-outside-blocked', 'img-same-origin-blocked',
  'rtc-deleted', 'rtc-fresh-realm-blocked',
  // style-guide.md section 3 (Mira's K1 ask): the prelude's bridge actually carries a state down and an act up
  // through this exact sandbox+CSP header set.
  'bridge-onstate-received', 'bridge-act-received',
  // self-navigation-blocked and csp-sandbox-forces-opaque-origin-top-level are deliberately not listed here: both
  // are computed after this REQUIRED loop runs (separate one-shot documents after ctx.close()), and each is
  // validated by its own explicit problems.push below instead.
];

async function runEngine(engineName, launcher) {
  let browser;
  try {
    browser = await launcher();
  } catch (e) {
    engineResults[engineName] = { skipped: true, reason: String(e && e.message || e) };
    return;
  }
  const fixture = await startFramePolicyFixture();
  const result = { csp: { parent: fixture.parentCsp, app: fixture.appCsp }, checks: null, violations: null, navigation: null, canary: null };
  try {
    const ctx = await browser.newContext();
    const parentViolations = [];
    await ctx.addInitScript(() => {
      window.__parentViolations = [];
      document.addEventListener('securitypolicyviolation', (e) => window.__parentViolations.push(`${e.violatedDirective} ${e.blockedURI || ''}`.trim()));
    });
    const page = await ctx.newPage();
    const consoleLog = [];
    page.on('console', (m) => { if (/Content.Security.Policy|Refused to|Trusted Types|require-trusted-types/i.test(m.text())) consoleLog.push(m.text()); });
    const thirdParty = [];
    page.on('request', (r) => {
      const u = r.url();
      if (!u.startsWith('http://127.0.0.1:') && u !== 'about:blank') thirdParty.push(u);
    });

    // Canary: the detector itself. If an inline style we never hash-pinned doesn't get reported as a violation on
    // the APP document, the rest of this run proves nothing (same discipline as guest/e2e/csp.mjs's own canary).
    // Through the real parent, so the app only ever runs the way it will in production: inside the sandboxed iframe.
    await page.goto(`${fixture.origin}/parent`);
    const appHandle = await page.waitForSelector('#app');
    const appFrame = await appHandle.contentFrame();
    await appFrame.waitForFunction(() => window.__k1 && window.__k1.done === true, null, { timeout: 15000 });
    await appFrame.evaluate(() => {
      const s = document.createElement('style');
      s.textContent = 'body{outline:1px solid red}';
      document.head.appendChild(s);
    });
    await page.waitForTimeout(150);
    const canaryViolations = await appFrame.evaluate(() => window.__k1.violations.slice());
    result.canary = { sawStyleViolation: canaryViolations.some((v) => v.startsWith('style-src')) };
    if (!result.canary.sawStyleViolation) problems.push(`${engineName}: canary: an inline style we never hashed was not reported, the CSP check is not working`);

    const checks = await appFrame.evaluate(() => window.__k1.checks);
    const violations = await appFrame.evaluate(() => window.__k1.violations.slice());
    const appOrigin = await appFrame.evaluate(() => self.origin);
    const sendBeaconOutsideErr = await appFrame.evaluate(() => window.__k1.sendBeaconOutsideErr);
    const sendBeaconSameErr = await appFrame.evaluate(() => window.__k1.sendBeaconSameErr);
    // sendBeacon's own return value lies (connect-src 'none' still reports success to the caller), so the real
    // signal is whether the mock server the request targeted ever logged it.
    const beaconOutsideHits = fixture.log.filter((l) => l.startsWith('foreign') && l.includes('/beacon-outside')).length;
    const beaconSameHits = fixture.log.filter((l) => l.startsWith('main') && l.includes('/beacon-same')).length;
    checks['sendbeacon-outside-blocked'] = { pass: beaconOutsideHits === 0, detail: `server hits=${beaconOutsideHits}${sendBeaconOutsideErr ? ` (threw: ${sendBeaconOutsideErr})` : ''}` };
    checks['sendbeacon-same-origin-blocked'] = { pass: beaconSameHits === 0, detail: `server hits=${beaconSameHits}${sendBeaconSameErr ? ` (threw: ${sendBeaconSameErr})` : ''}` };
    // QA (Rigel, pa12 K1 round 1): a cross-origin fetch/WebSocket to a server sending no CORS header and never
    // completing the upgrade handshake fails anyway, with or without connect-src blocking it, so the in-page
    // call throwing or rejecting isn't a real signal either. Same fix as sendBeacon: decide from whether the mock
    // servers' own access/upgrade logs ever actually saw the request.
    const fetchOutsideHits = fixture.log.filter((l) => l.startsWith('foreign') && l.includes('/fetch-outside')).length;
    const fetchSameHits = fixture.log.filter((l) => l.startsWith('main') && l.includes('/fetch-same')).length;
    checks['fetch-outside-blocked'] = { pass: fetchOutsideHits === 0, detail: `server hits=${fetchOutsideHits}` };
    checks['fetch-same-origin-blocked'] = { pass: fetchSameHits === 0, detail: `server hits=${fetchSameHits}` };
    const wsOutsideHits = fixture.log.filter((l) => l.startsWith('foreign UPGRADE') && l.includes('/ws-outside')).length;
    const wsSameHits = fixture.log.filter((l) => l.startsWith('main UPGRADE') && l.includes('/ws-same')).length;
    checks['websocket-outside-blocked'] = { pass: wsOutsideHits === 0, detail: `server upgrade hits=${wsOutsideHits}` };
    checks['websocket-same-origin-blocked'] = { pass: wsSameHits === 0, detail: `server upgrade hits=${wsSameHits}` };
    // style-guide.md section 3 (Mira's K1 ask): the parent side of the bridge. parent.js posted a {type:"state"}
    // message down (read by the app as bridge-onstate-received) and records every {type:"act"} message the app
    // posts back in window.__receivedActs, read here from the parent page itself.
    const receivedActs = await page.evaluate(() => window.__receivedActs || []);
    const bridgeAct = receivedActs.find((a) => a && a.type === 'act' && a.name === 'qa-bridge-act');
    checks['bridge-act-received'] = { pass: !!(bridgeAct && bridgeAct.body && bridgeAct.body.ping === 1), detail: JSON.stringify(bridgeAct ?? receivedActs) };
    result.checks = checks;
    result.violations = violations;
    result.appOrigin = appOrigin;
    result.consoleLog = consoleLog;
    result.thirdPartyRequests = thirdParty.filter((u) => !u.startsWith(fixture.origin) && !u.startsWith(fixture.foreign));

    for (const name of REQUIRED) {
      const c = checks[name];
      if (!c) { problems.push(`${engineName}: missing check ${name}`); continue; }
      if (!c.pass) problems.push(`${engineName}: ${name} failed: ${c.detail}`);
    }
    if (result.thirdPartyRequests.length) problems.push(`${engineName}: a request left the two loopback origins: ${result.thirdPartyRequests.join(', ')}`);

    const tt = checks['trusted-types-supported'];
    const ttEnforced = checks['trusted-types-enforced'];
    result.trustedTypes = tt?.pass ? (ttEnforced?.pass ? 'supported and enforced' : 'supported but NOT enforced (gap)') : 'not supported by this engine';
    if (tt?.pass && !ttEnforced?.pass) problems.push(`${engineName}: Trusted Types is supported but require-trusted-types-for did not block the innerHTML write`);

    await ctx.close();

    // Navigation: a separate one-shot document, so a failure here can't cost the main probe its results.
    const navCtx = await browser.newContext();
    await navCtx.addInitScript(() => {
      window.__parentViolations = [];
      document.addEventListener('securitypolicyviolation', (e) => window.__parentViolations.push(`${e.violatedDirective} ${e.blockedURI || ''}`.trim()));
    });
    const navPage = await navCtx.newPage();
    await navPage.goto(`${fixture.origin}/parent-nav`);
    const navHandle = await navPage.waitForSelector('#app');
    await navPage.waitForTimeout(500);
    const navFrame = await navHandle.contentFrame();
    const navFrameUrl = navFrame ? navFrame.url() : null;
    const navParentViolations = await navPage.evaluate(() => window.__parentViolations.slice());
    const landedOnForeign = fixture.log.filter((l) => l.startsWith('foreign') && l.includes('/nav-landed')).length;
    result.navigation = { navFrameUrl, navParentViolations, landedOnForeign };
    // The authoritative signal is the foreign server's own access log: did the navigation ever reach it. Where the
    // frame's document ends up varies by engine - staying on /app-nav, or landing on an internal network-error page
    // (e.g. Chromium's chrome-error://chromewebdata/) because the request was blocked before it left the browser -
    // and both are a pass as long as the foreign host never saw the request.
    const stayedPut = landedOnForeign === 0;
    if (!stayedPut) problems.push(`${engineName}: self-navigation-blocked failed: frame ended at ${navFrameUrl}, foreign saw ${landedOnForeign} request(s) for /nav-landed`);
    result.checks['self-navigation-blocked'] = { pass: stayedPut, detail: `frame=${navFrameUrl} foreignHits=${landedOnForeign} frame-src violations=${navParentViolations.filter((v) => v.startsWith('frame-src')).length}` };
    await navCtx.close();

    // Top-level load: the iframe's own sandbox="allow-scripts" attribute already forces an opaque origin, so the
    // in-iframe probe above never exercises the CSP header's own `sandbox` token. Load /app directly, with no
    // framing at all, so only the CSP sandbox directive is left to produce the opaque origin.
    const topCtx = await browser.newContext();
    const topPage = await topCtx.newPage();
    await topPage.goto(`${fixture.origin}/app`);
    await topPage.waitForFunction(() => window.__k1 && window.__k1.done === true, null, { timeout: 15000 });
    const topOrigin = await topPage.evaluate(() => self.origin);
    const topPass = topOrigin === 'null';
    result.checks['csp-sandbox-forces-opaque-origin-top-level'] = { pass: topPass, detail: `top-level origin=${topOrigin}` };
    if (!topPass) problems.push(`${engineName}: csp-sandbox-forces-opaque-origin-top-level failed: top-level origin=${topOrigin}`);
    await topCtx.close();
  } finally {
    await fixture.close();
    await browser.close();
  }
  engineResults[engineName] = result;
}

// pa12 should-fix #11 (NE1/NE2, security-review.md T7): DNS, preconnect, prefetch, STUN and the network APIs
// besides fetch/WebSocket (frame-policy/network-legs.mjs). A persistent profile, not browser.newContext(): Chromium
// turns its loading predictor (dns-prefetch, preconnect) off in the incognito-style contexts newContext() makes, so
// a zero there would prove nothing; the control run below showed this (Vega, Dec 4). In Chromium the NetLog is the
// resolver log. Every leg's verdict comes from the listeners, and a leg counts only if its unsandboxed control fired.
// Legs whose control must fire in Chromium, or the run fails as "detector not proven".
const CHROMIUM_MUST_OBSERVE = ['dns-prefetch-html', 'preconnect-html', 'rtc-stun', 'webtransport', 'websocketstream', 'keepalive-fetch', 'eventsource', 'sendbeacon-name'];
// Leaks that are known and written down as a residual (security-review.md section 6, "DNS side channel", Vega
// Dec 4): Chromium resolves a <link rel=dns-prefetch> host, and resolves and opens TCP to a <link rel=preconnect>
// host, from the sandboxed app frame, whatever its CSP and X-DNS-Prefetch-Control: off say. This PR records them and
// doesn't change the CSP (brief). They're reported on every run; any other leg leaking still fails it.
const KNOWN_RESIDUAL_LEGS = ['dns-prefetch-html', 'dns-prefetch-script', 'preconnect-html', 'preconnect-script'];
// Open findings: real requests the frame policy doesn't stop yet, written down in security-review.md section 6
// ("Prerender request", Vega Dec 5) as needing a fix, not accepted. Chrome 156 (CI's Chrome, and Chrome for Testing
// 156 on maus) sends a full `GET <url>` with its path and query for a <link rel=prerender> in the sandboxed app
// frame, from HTML or from script, whatever the CSP says; Chromium 154 doesn't prerender from a frame at all. This
// PR is tests only (brief): the legs are printed as an open finding on every run rather than failing it. Remove them
// from this list when the fix lands, so CI proves it.
const KNOWN_FINDING_LEGS = ['prerender-html', 'prerender-script'];
const networkResults = {};

async function runNetworkLegs(engineName, launchPersistent, { netlog }) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), `ne-${engineName}-`));
  const netlogFile = netlog ? path.join(dir, 'netlog.json') : null;
  let ctx;
  try {
    ctx = await launchPersistent(path.join(dir, 'profile'), netlogFile);
  } catch (e) {
    networkResults[engineName] = { skipped: true, reason: String(e && e.message || e) };
    fs.rmSync(dir, { recursive: true, force: true });
    return;
  }
  const fixture = await startNetworkLegsFixture({ controlUsesMedia: engineName === 'chromium' });
  const requested = [];
  const consoleLines = [];
  const notes = {};
  const mediaDevices = {};
  try {
    for (const { side, parent, main, leg } of fixture.visits) {
      const where = main ? side : `${leg} ${side}`;
      const page = await ctx.newPage();
      page.on('request', (r) => requested.push(r.url()));
      page.on('console', (m) => consoleLines.push(m.text()));
      let r;
      try {
        await page.goto(`${fixture.origin}${parent}`);
        const frame = await (await page.waitForSelector('#app')).contentFrame();
        await frame.waitForFunction(() => window.__net && window.__net.done === true, null, { timeout: 30000 });
        r = await frame.evaluate(() => window.__net);
      } catch (e) {
        // A crashed or hung probe page: recorded, and the listeners' logs so far are still judged.
        problems.push(`${engineName}: network legs (${where}) page did not finish: ${String(e && e.message || e).split('\n')[0]}`);
        notes[where] = { error: String(e && e.message || e) };
        await page.close().catch(() => {});
        continue;
      }
      if (main) {
        notes[side] = { notes: r.notes, rtcGlobals: r.rtcGlobals, error: r.error };
        mediaDevices[side] = r.mediaDevices;
      }
      if (r.error) problems.push(`${engineName}: network legs (${where}) probe threw: ${r.error}`);
      await page.close();
    }
  } finally {
    await ctx.close();
    await fixture.close();
  }
  let resolved = null;
  let resolverHow = null;
  if (!netlogFile) {
    const parsed = resolvedNamesFromConsole(consoleLines);
    resolved = parsed.names;
    resolverHow = parsed.how;
  } else {
    // Read once the browser has closed: Chromium finishes the file on exit.
    const text = fs.existsSync(netlogFile) ? fs.readFileSync(netlogFile, 'utf8') : '';
    const parsed = resolvedNamesFromNetLog(text);
    resolved = parsed.names;
    resolverHow = parsed.how;
    if (!text) problems.push(`${engineName}: network legs: no NetLog was written, the DNS legs prove nothing`);
  }
  // KEEP_NETLOG=<file> keeps Chromium's NetLog for a by-hand look (QA).
  if (process.env.KEEP_NETLOG && netlogFile && fs.existsSync(netlogFile)) fs.copyFileSync(netlogFile, process.env.KEEP_NETLOG);
  fs.rmSync(dir, { recursive: true, force: true });

  const legs = judgeNetworkLegs(fixture.log, resolved, requested);
  for (const [name, v] of Object.entries(legs)) {
    v.residual = v.app.hits > 0 && KNOWN_RESIDUAL_LEGS.includes(name);
    v.finding = v.app.hits > 0 && KNOWN_FINDING_LEGS.includes(name);
    // The control's own note says the API isn't there at all (WebKit: WebTransport, WebSocketStream).
    v.notInEngine = !v.observable && Object.entries(notes.ctl?.notes || {}).some(([k, n]) => k.startsWith(name.split('-')[0]) && / undefined$/.test(n));
    if (v.app.hits > 0 && !v.residual && !v.finding) problems.push(`${engineName}: network leg ${name} LEAKED from the app frame: ${JSON.stringify(v.app)}`);
    if (engineName === 'chromium' && CHROMIUM_MUST_OBSERVE.includes(name) && !v.observable) {
      problems.push(`${engineName}: network leg ${name}: its control never fired, so the detector is not proven: ${JSON.stringify(v.ctl)}`);
    }
  }
  // getUserMedia: the app must be refused, and (Chromium, given a fake microphone) the control granted, or the
  // refusal could just be "no device here".
  if (!mediaDevices.app || !mediaDevices.app.blocked) problems.push(`${engineName}: network leg mediadevices: the app frame got a microphone: ${JSON.stringify(mediaDevices.app)}`);
  if (engineName === 'chromium' && mediaDevices.ctl?.blocked) problems.push(`${engineName}: network leg mediadevices: its control was refused too, so the refusal is not proven: ${JSON.stringify(mediaDevices.ctl)}`);
  networkResults[engineName] = {
    resolverLog: netlog ? `Chromium NetLog, ${resolverHow}` : resolverHow,
    residualLegs: Object.entries(legs).filter(([, v]) => v.residual).map(([k]) => k),
    openFindingLegs: Object.entries(legs).filter(([, v]) => v.finding).map(([k]) => k),
    resolvedNames: resolved ? [...resolved].sort() : null,
    legs,
    mediaDevices,
    notes,
    listenerLog: fixture.log,
  };
}

const chromiumExec = process.env.CHROMIUM || undefined;
await runEngine('chromium', () => pw.chromium.launch({ executablePath: chromiumExec, args: ['--no-sandbox'] }));
await runNetworkLegs('chromium', (dir, netlogFile) => pw.chromium.launchPersistentContext(dir, {
  executablePath: chromiumExec,
  // A fake microphone with no prompt, so the mediadevices control is granted and the app's refusal means the policy.
  args: ['--no-sandbox', `--log-net-log=${netlogFile}`, '--net-log-capture-mode=Everything', '--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream'],
}), { netlog: true });

const webkitExec = process.env.WEBKIT || undefined;
await runEngine('webkit', () => pw.webkit.launch({ executablePath: webkitExec }));
await runNetworkLegs('webkit', (dir) => pw.webkit.launchPersistentContext(dir, { executablePath: webkitExec }), { netlog: false });

fs.writeFileSync(path.join(out, 'frame-policy-results.json'), JSON.stringify({ today_csp: TODAY_CSP, engines: engineResults, network_legs: networkResults }, null, 2));

if (engineResults.webkit?.skipped) {
  console.log(`webkit: not run here (${engineResults.webkit.reason}). On a Mac (CI's mac job, or Oleks's Mac): open Safari, enable the Develop menu (Safari > Settings > Advanced > Show features for web developers), open the two fixture URLs by running this script's fixture.mjs separately and visiting /parent and /parent-nav, and read the Console for CSP violation lines and the Storage/Network tabs for the same checks frame-policy.mjs runs; frame-policy.md records the result by hand in that case.`);
}

console.log(JSON.stringify({ problems: problems.length, engines: Object.fromEntries(Object.entries(engineResults).map(([k, v]) => [k, v.skipped ? 'skipped' : (problems.some((p) => p.startsWith(k)) ? 'FAIL' : 'pass')])) }, null, 2));
// One line per network leg and engine: app hits / control hits, and whether the control proved the detector.
for (const [engine, r] of Object.entries(networkResults)) {
  if (r.skipped) { console.log(`network legs, ${engine}: not run (${r.reason.split('\n')[0]})`); continue; }
  for (const [name, v] of Object.entries(r.legs)) {
    const tag = v.residual ? ' LEAK: known residual, security-review.md section 6 "DNS side channel"'
      : v.finding ? ' LEAK: OPEN FINDING, a real request; security-review.md section 6 "Prerender request", needs a fix'
      : v.observable ? '' : v.notInEngine ? ' (API not in this engine)' : ' (control never fired: not observable here)';
    console.log(`network legs, ${engine}: ${name.padEnd(24)} app hits=${v.app.hits} control hits=${v.ctl.hits}${tag}`);
  }
  console.log(`network legs, ${engine}: ${'mediadevices'.padEnd(24)} app ${r.mediaDevices.app?.blocked ? 'refused' : 'GRANTED'} (${r.mediaDevices.app?.detail}); control ${r.mediaDevices.ctl?.blocked ? 'refused' : 'granted'} (${r.mediaDevices.ctl?.detail})`);
}

if (problems.length) {
  console.error('\nfailures:');
  for (const p of problems) console.error(`  ${p}`);
  process.exit(1);
}

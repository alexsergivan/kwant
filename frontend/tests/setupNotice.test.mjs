import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  export { SetupNeededCard, parseSetupMeta, ollamaDownDetail } from './src/components/SetupNeededCard';
  export { canRunNow } from './src/engines';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createElement } from 'react';
`);

const card = (props) =>
  m.renderToStaticMarkup(
    m.createElement(m.SetupNeededCard, { botName: 'Architect', spaceName: 'Default', canRun: false, onOpenAccounts: () => {}, ...props }),
  );

test('only setup_needed meta becomes a setup card', () => {
  // What src/drivers/engines.rs no_engine_notice saves on the message.
  assert.deepEqual(m.parseSetupMeta({ kind: 'setup_needed', reason: 'no_account' }), { reason: 'no_account' });
  assert.deepEqual(m.parseSetupMeta({ kind: 'setup_needed', reason: 'host_off' }), { reason: 'host_off' });
  assert.deepEqual(m.parseSetupMeta({ kind: 'setup_needed' }), { reason: 'no_account' });
  // The messages API sends meta as a JSON string.
  assert.deepEqual(m.parseSetupMeta('{"kind":"setup_needed","reason":"no_account"}'), { reason: 'no_account' });
  assert.equal(m.parseSetupMeta({ kind: 'ask_user' }), null);
  assert.equal(m.parseSetupMeta(null), null);
  assert.equal(m.parseSetupMeta('setup_needed'), null);
  assert.equal(m.parseSetupMeta('{"kind":"ask_user"}'), null);
});

test('the card offers Add an account, and says where it is', () => {
  const html = card({ meta: { reason: 'no_account' } });
  assert.match(html, /Architect can(’|&#x27;|')t answer yet/);
  assert.match(html, /No account can run bots in Default yet/);
  assert.match(html, /<button[^>]*>.*Add an account<\/button>/s);
  assert.doesNotMatch(html, /Settings → Engines/);

  const off = card({ meta: { reason: 'host_off' } });
  assert.match(off, /This computer(’|&#x27;|')s AI accounts are off in Default/);
  assert.match(off, /Add an account/);
});

test('once an account works, the card says to send again and drops the button', () => {
  const html = card({ meta: { reason: 'no_account' }, canRun: true });
  assert.match(html, /Architect can answer now/);
  assert.match(html, /Send your message again/);
  assert.doesNotMatch(html, /<button/);
});

// What src/server/profile_turn.rs signed_out_notice saves on the message.
const SIGNED_OUT = {
  kind: 'setup_needed',
  reason: 'signed_out',
  line: 'The Claude sign-in on this computer no longer works.',
  account: { profile_id: 'prf_system_claude', name: 'This machine', engine: 'Claude', fix: 'sign_in' },
};

/** Every element in a rendered tree with `prop` set. */
const withProp = (node, prop) => {
  if (Array.isArray(node)) return node.flatMap((n) => withProp(n, prop));
  if (!node || typeof node !== 'object' || !node.props) return [];
  return [...(prop in node.props ? [node] : []), ...withProp(node.props.children, prop)];
};

test('a lost sign-in names the account and its button opens it, never "add one"', () => {
  const meta = m.parseSetupMeta(JSON.stringify(SIGNED_OUT));
  const html = card({ meta });
  assert.match(html, /data-setup-card="signed_out"/);
  assert.match(html, /Architect can(’|&#x27;|')t answer right now/);
  assert.match(html, /The Claude sign-in on this computer no longer works\. Sign in again and your bots carry on\./);
  assert.match(html, /<button[^>]*>.*Sign in again<\/button>/s);
  assert.doesNotMatch(html, /Add an account|No account can run bots/);

  // The button opens that account
  const opened = [];
  let tree;
  const Probe = () => (tree = m.SetupNeededCard({ meta, botName: 'Architect', spaceName: 'Default', canRun: false, onOpenAccounts: (...a) => opened.push(a) }));
  m.renderToStaticMarkup(m.createElement(Probe));
  const [button] = withProp(tree, 'data-setup-accounts');
  button.props.onClick({ type: 'click' });
  assert.deepEqual(opened, [['prf_system_claude']]);
});

test('a refused key asks for a new key, not a sign-in', () => {
  const line = 'The key for the Claude account "Work" no longer works.';
  const meta = m.parseSetupMeta({ ...SIGNED_OUT, line, account: { profile_id: 'prf_1', name: 'Work', engine: 'Claude', fix: 'update_key' } });
  const html = card({ meta });
  assert.match(html, /no longer works\. Update it and your bots carry on\./);
  assert.match(html, /<button[^>]*>.*Update key<\/button>/s);
});

test('a lost sign-in that works again says so, like any other setup card', () => {
  const html = card({ meta: m.parseSetupMeta(SIGNED_OUT), canRun: true });
  assert.match(html, /data-setup-card="signed_out"/);
  assert.match(html, /Architect can answer now/);
  assert.match(html, /Send your message again/);
  assert.doesNotMatch(html, /<button/);
});

test('a signed_out card without an account to open falls back to Add an account', () => {
  for (const over of [{ account: null }, { account: { profile_id: '' } }, { account: { profile_id: 7 } }, { line: 3 }, { line: undefined }]) {
    assert.deepEqual(m.parseSetupMeta({ ...SIGNED_OUT, ...over }), { reason: 'no_account' }, JSON.stringify(over));
  }
});

test('canRunNow is unknown while loading or checking, never a false "nothing can run"', () => {
  const e = (id, status, over = {}) => ({ id, status, enabled: true, ...over });
  assert.equal(m.canRunNow(null), null);
  assert.equal(m.canRunNow([]), null);
  assert.equal(m.canRunNow([e('claude', 'checking'), e('codex', 'signed_out')]), null);
  assert.equal(m.canRunNow([e('claude', 'signed_out'), e('codex', 'not_installed')]), false);
  assert.equal(m.canRunNow([e('claude', 'checking', { enabled: false }), e('codex', 'signed_out')]), false);
  assert.equal(m.canRunNow([e('claude', 'signed_out', { ready: true })]), true);
  assert.equal(m.canRunNow([e('claude', 'ready'), e('codex', 'checking')]), true);
  assert.equal(m.canRunNow([e('claude', 'ready', { enabled: false })]), false);
});

test('a bot pinned to Ollama that cannot reach it gets an Ollama card with Re-check, not Add an account', () => {
  // What src/drivers/engines.rs ollama_down_notice saves on the message.
  assert.deepEqual(m.parseSetupMeta({ kind: 'setup_needed', reason: 'ollama_down', url: 'http://127.0.0.1:11434' }), {
    reason: 'ollama_down',
    url: 'http://127.0.0.1:11434',
  });
  assert.deepEqual(m.parseSetupMeta({ kind: 'setup_needed', reason: 'ollama_down' }), { reason: 'ollama_down', url: undefined });
  assert.deepEqual(m.parseSetupMeta({ kind: 'setup_needed', reason: 'ollama_down', url: 42 }), { reason: 'ollama_down', url: undefined });

  const meta = { reason: 'ollama_down', url: 'http://127.0.0.1:11434' };
  const html = card({ meta, onRecheck: () => {}, ollamaReady: false });
  assert.match(html, /Architect can(’|&#x27;|')t answer yet/);
  assert.match(html, /Ollama isn(’|&#x27;|')t answering at http:\/\/127\.0\.0\.1:11434\. Start it, then try again\./);
  assert.match(html, /data-setup-recheck/);
  assert.match(html, /Re-check<\/button>/);
  assert.doesNotMatch(html, /Add an account/);
  // Another account working does not fix a bot pinned to Ollama
  assert.match(card({ meta, onRecheck: () => {}, ollamaReady: false, canRun: true }), /can(’|&#x27;|')t answer yet/);

  const checking = card({ meta, onRecheck: () => {}, rechecking: true });
  assert.match(checking, /Checking…/);
  // The spinner stops under reduced motion; the label carries the state
  assert.match(checking, /class="[^"]*animate-spin motion-reduce:animate-none"/);
  // Same fallback phrase as the server's (src/drivers/engines.rs shown_url)
  assert.match(card({ meta: { reason: 'ollama_down' }, onRecheck: () => {} }), /at the address in Settings\./);
  // Without a Re-check handler there is no button at all, never Accounts
  assert.doesNotMatch(card({ meta }), /<button/);

  const fixed = card({ meta, onRecheck: () => {}, ollamaReady: true });
  assert.match(fixed, /Architect can answer now/);
  assert.match(fixed, /Ollama is answering now\. Send your message again/);
  assert.doesNotMatch(fixed, /<button/);
});

test('a Re-check that finds Ollama still down says so', () => {
  assert.equal(
    m.ollamaDownDetail('http://127.0.0.1:11434', false),
    "Ollama isn't answering at http://127.0.0.1:11434. Start it, then try again.",
  );
  assert.equal(
    m.ollamaDownDetail('http://127.0.0.1:11434', true),
    "Ollama still isn't answering at http://127.0.0.1:11434. Start it, then try again.",
  );
  assert.equal(m.ollamaDownDetail(undefined, true), "Ollama still isn't answering at the address in Settings. Start it, then try again.");
  assert.equal(m.ollamaDownDetail(undefined, false), "Ollama isn't answering at the address in Settings. Start it, then try again.");
});

// message-answered-after-sign-in: `parked` and `parked_id`, from src/server/kept_messages.rs
test('a card whose message is kept says the bot answers it, and offers no Send again', () => {
  const retry = { text: 'Plan my week', attachments: [] };
  const kept = (parked, canRun, over = {}) =>
    card({ meta: m.parseSetupMeta({ ...SIGNED_OUT, parked_id: 'p1', parked, ...over }), canRun, retry, onSendAgain: () => {} });

  const out = kept('waiting', false);
  assert.match(out, /Sign in again and Architect answers your message\./);
  assert.match(out, /<button[^>]*>.*Sign in again<\/button>/s);
  assert.doesNotMatch(out, /Send again|carry on/);

  const back = kept('waiting', true);
  assert.match(back, /An account works in Default now\. Architect answers your message next\./);
  assert.doesNotMatch(back, /<button|[Ss]end your message again/);

  // Its turn has started: the card stays that way, also when the sign-in is lost once more
  for (const canRun of [true, false]) {
    const ran = kept('ran', canRun);
    assert.match(ran, /Architect picked up your message</);
    assert.match(ran, />It waited until an account worked again\.</);
    assert.doesNotMatch(ran, /<button|[Ss]end your message again|can answer now|can't answer/);
  }
});

test('a card whose message is not kept, or no longer, still offers Send again', () => {
  for (const over of [{}, { parked_id: 'p1' }, { parked: null }, { parked: 'later' }]) {
    const meta = m.parseSetupMeta({ ...SIGNED_OUT, ...over });
    assert.equal(meta.kept, undefined);
    const html = card({ meta, canRun: true, retry: { text: 'Plan my week', attachments: [] }, onSendAgain: () => {} });
    assert.match(html, /data-setup-send-again/, JSON.stringify(over));
  }
});

// kept-message-loose-ends: `parked_for`, from the same place, and how each hold ends
const HOLDS = {
  spend_stopped: "today's spending stop lifts",
  bot_budget: 'you raise its monthly budget or press Continue this month',
  space_moving: "this space's move is over, if the space still runs here",
  space_moved: 'this space is back on this computer',
};
const plain = (html) => html.replace(/&#x27;/g, "'");

test('a card whose message something else holds too says what it waits for', () => {
  const held = (parked_for, canRun, over = {}) =>
    plain(card({ meta: m.parseSetupMeta({ ...SIGNED_OUT, parked_id: 'p1', parked: 'waiting', parked_for, ...over }), canRun }));
  for (const [hold, until] of Object.entries(HOLDS)) {
    // An account works: nothing to press here, and it doesn't look done
    const back = held(hold, true);
    assert.match(back, /Architect can't answer yet</, hold);
    assert.ok(back.includes(`>An account works in Default now. Architect answers your message when ${until}.<`), back);
    assert.doesNotMatch(back, /<button|answers your message next|can answer now|text-ok/, hold);

    const out = held(hold, false);
    assert.match(out, /Architect can't answer right now</, hold);
    assert.ok(out.includes(`>${SIGNED_OUT.line} Sign in again. Architect answers your message when ${until}.<`), out);
    assert.match(out, /<button[^>]*>.*Sign in again<\/button>/s, hold);
  }
  const key = held('bot_budget', false, { account: { ...SIGNED_OUT.account, fix: 'update_key' } });
  assert.match(key, / Update it\. Architect answers your message when you raise its monthly budget or press Continue this month\./);
});

test('a hold this app does not know, or on a card whose message no longer waits, changes nothing', () => {
  const meta = (over) => m.parseSetupMeta({ ...SIGNED_OUT, parked_id: 'p1', ...over });
  for (const parked_for of ['later', 'toString', 7, null]) {
    assert.deepEqual(meta({ parked: 'waiting', parked_for }), meta({ parked: 'waiting' }), String(parked_for));
  }
  assert.deepEqual(meta({ parked: 'ran', parked_for: 'bot_budget' }), meta({ parked: 'ran' }));
  assert.deepEqual(meta({ parked_for: 'bot_budget' }), meta({}));
});

// cloud-hides-the-internal-model-name: on kwant Cloud the AI is called "kwant AI" wherever a reply's model was named.
// "kwant-ai/everyday" and "kwant-ai/hard" are our own names and never reach the page. Your own kwant keeps every word.
// The places: the bar, a reply's Details, the hover on a bot at rest and while it replies, the bar's drawer, and who
// checked a task on its review card.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'CustomEvent', 'MutationObserver']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = g.window.matchMedia || ((q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} }));
g.matchMedia = g.window.matchMedia;
g.ResizeObserver = g.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.window.scrollTo = () => {};
g.window.Element.prototype.scrollTo = g.window.Element.prototype.scrollIntoView = () => {};
g.fetch = g.window.fetch = async () => new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { hostedStore } from './src/hosted';
  export { engineTip, modelBadgeFor, pinnedCantRun } from './src/engines';
  export { setBadgeBots } from './src/modelBadgeData';
  export { turnStarted, turnEnded, turnRunsOn, forgetLastRuns } from './src/kwantActivity';
  export { noteTurnStartedUsage, noteRunsOnUsage, noteTurnUsage, resetUsage } from './src/statusBar';
  export { cliRunLineEffort, effortWords, isCliRunLine } from './src/reasoningEcho';
  export { ChatView } from './src/components/ChatView';
  export { ModernAvatar } from './src/components/ModernAvatar';
  export { PerformancePanel } from './src/components/PerformancePanel';
  export { ReplyMeta } from './src/components/ReplyMeta';
  export { Sidebar } from './src/components/Sidebar';
  export { StatusBar } from './src/components/StatusBar';
  export { ReviewItemView } from './src/components/ReviewItemView';
  export { checkerMeta } from './src/reviewItem';
  export { FIXTURE_REVIEW_ITEMS } from './src/api/inbox';
`);
const { React } = m;
const h = React.createElement;
const noop = () => {};
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const as = (hosted) => m.hostedStore.prime({ hosted, accountUrl: null });

let roots = [];
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  roots.push(root);
  m.flushSync(() => root.render(el));
  await settle();
  return host;
};
const BOT = 'k_sandy';
afterEach(() => {
  for (const r of roots) r.unmount();
  roots = [];
  document.body.innerHTML = '';
  localStorage.clear();
  m.turnEnded(BOT);
  m.forgetLastRuns();
  m.setBadgeBots([]);
  m.resetUsage();
  m.hostedStore.reset();
});

/** What the Cloud server says a turn ran on: one Custom API account for every bot, two models. */
const ran = (model, picked_by = 'kwant') => ({ engine: 'custom_api', family: 'custom', model, model_label: model, tier: null, picked_by });
const MODELS = ['kwant-ai/everyday', 'kwant-ai/hard'];
/** Auto, nothing saved, and picks a bot can bring along from an own kwant. */
const PICKS = ['auto', null, 'claude/sonnet', 'custom:kwant-ai/hard'];

/** Everything the page says: its text, and what hovering or a screen reader adds. */
const words = (root) => [root.textContent, ...[...root.querySelectorAll('*')].flatMap((e) => ['title', 'aria-label', 'aria-description', 'alt'].map((a) => e.getAttribute(a) ?? ''))].join('\n');
const INTERNAL = /kwant-ai\//;

const usage = (kwant_id, model, more = {}) => ({ kwant_id, turn_id: 't1', context_id: 'c1', model, model_name: model, input_tokens: 1200, output_tokens: 80, model_calls: 1, tool_calls: 2, elapsed_ms: 900, ...more });
/** The bar with its drawer open. `by`: the bot whose reply it was. `said`: the server told what the turn runs on. */
const bar = async ({ model, pick = 'auto', running = false, by = BOT, said = true, picked_by, numbers = true }) => {
  const run = ran(model, picked_by);
  if (!numbers) m.resetUsage();
  m.noteTurnStartedUsage({ turn_id: 't1', context_id: 'c1', kwant_id: by });
  if (said) m.noteRunsOnUsage({ turn_id: 't1', context_id: 'c1', kwant_id: by, ...run });
  if (numbers) m.noteTurnUsage(usage(by, model));
  if (running) {
    m.turnStarted(BOT, 'c1');
    if (said) m.turnRunsOn(BOT, run);
  }
  const bot = { id: BOT, name: 'Sandy', avatar_sprite: 'architect', preferred_model: pick, last_ran_on: running ? null : run };
  const turn = running ? { turn_id: 't1', since: new Date().toISOString() } : null;
  const host = await mount(h(m.StatusBar, { bot, contextId: 'c1', turn, action: running ? 'working on it' : null, steps: null, engines: null }));
  if (!host.querySelector('[data-statusbar="open"]')) {
    m.flushSync(() => host.querySelector('button[aria-expanded]').click());
    await settle();
  }
  assert.ok(host.querySelector('[data-statusbar="open"]'), 'the drawer is open');
  return { host, model: host.querySelector('[data-statusbar] .truncate.text-ink').textContent, drawer: host.querySelector('.kw-sb-grid').textContent };
};

const details = async (props) => {
  const host = await mount(h(m.ReplyMeta, { name: 'Sandy', defaultOpen: true, ...props }));
  const row = [...host.querySelectorAll('[data-reply-details] dt')].find((dt) => dt.textContent === 'Ran on');
  return { host, ranOn: row?.nextElementSibling.textContent ?? null };
};
const reply = (model) => ({ ranOn: `Custom API · ${model}`, model, account: 'kwant AI', effort: 'medium effort' });

const space = { id: 'spc_default', name: 'Default', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 } };
/** The hover on the bot's avatar and on its row in the list. */
const hovers = async ({ model, pick = 'auto', running = false, picked_by }) => {
  const run = ran(model, picked_by);
  const bot = { id: BOT, name: 'Sandy', title: 'Role', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: pick, last_ran_on: run };
  m.setBadgeBots([bot]);
  if (running) {
    m.turnStarted(BOT, 'c1');
    m.turnRunsOn(BOT, run);
  }
  const host = await mount(
    h('div', null,
      h(m.ModernAvatar, { name: 'Sandy', size: 40, kwantId: BOT, modelBadge: true }),
      h(m.Sidebar, {
        space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
        kwants: [bot], channels: [], teams: [], selectedId: '', isChannel: false, onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop,
        onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenParallel: noop, onOpenMissions: noop, missionBoard: true,
        onEditKwant: noop, onUpdateTeamMembers: noop, onManageTeam: noop,
      })),
  );
  const row = [...host.querySelectorAll('[title]')].map((e) => e.getAttribute('title')).find((t) => t.startsWith('Sandy · ') && /picks the AI|Runs on|picked|Moved to/.test(t));
  return { host, avatar: host.querySelector('.kw-avatar').getAttribute('title').split('\n')[1], row: row?.split('\n')[0] };
};

/** Mission board > Performance, answering like the server: a model per row only when asked by model. */
const performance = async (model) => {
  const asked = [];
  const row = { task_class: 'general', kwant_id: BOT, kwant_name: 'Sandy', engine: 'custom_api', n: 9, verified: 5, failed: 3, unverified: 1, verified_rate: 0.55, verified_ci95: [0.27, 0.81], median_latency_ms: 81234, median_fresh_tokens: 23110, cost_usd: 1.38, cost_per_task_usd: 0.15, interventions_per_task: 0.4, low_confidence: false };
  const load = async (q) => {
    asked.push(q.by);
    return { since: '2026-11-23T00:00:00Z', report_only: true, min_n: 5, groups: [q.by === 'model' ? { ...row, model } : row] };
  };
  const host = await mount(h(m.PerformancePanel, { load }));
  const button = (name) => [...host.querySelectorAll('button')].find((b) => b.textContent === name);
  return { host, asked, button, group: () => host.querySelector('[role="group"][aria-label="Group by"]') };
};

// ---------------------------------------------------------------------------------------------------- kwant Cloud

for (const model of MODELS) {
  test(`Cloud, ${model}: the bar says "kwant AI" at rest and while a reply runs`, async () => {
    as(true);
    for (const pick of PICKS)
      for (const running of [false, true])
        for (const said of [true, false]) {
          const at = `pick ${pick}, running ${running}, the server said ${said}`;
          const b = await bar({ model, pick, running, said });
          assert.equal(b.model, 'kwant AI', at);
          assert.doesNotMatch(words(b.host), INTERNAL, at);
        }
  });

  test(`Cloud, ${model}: a reply's Details say "Ran on kwant AI", and the effort stays`, async () => {
    as(true);
    const d = await details(reply(model));
    assert.equal(d.ranOn, 'kwant AI · medium effort');
    assert.doesNotMatch(words(d.host), INTERNAL);
    // Before the model list is read, and for older replies, only the engine's own words are there.
    assert.equal((await details({ ranOn: `Custom API · ${model}`, account: 'kwant AI' })).ranOn, 'kwant AI');
  });

  test(`Cloud, ${model}: hovering a bot at rest doesn't name its last reply's model`, async () => {
    as(true);
    for (const pick of PICKS) {
      const tip = pick && pick !== 'auto' ? 'Runs on kwant AI' : 'kwant picks the AI';
      const t = await hovers({ model, pick });
      assert.equal(t.avatar, tip, `avatar, pick ${pick}`);
      assert.equal(t.row, `Sandy · ${tip}`, `row, pick ${pick}`);
      assert.doesNotMatch(words(t.host), INTERNAL);
    }
  });

  test(`Cloud, ${model}: hovering a bot that replies says "Runs on kwant AI", after a move too`, async () => {
    as(true);
    for (const pick of PICKS)
      for (const picked_by of ['kwant', 'fallback']) {
        const t = await hovers({ model, pick, running: true, picked_by });
        assert.equal(t.avatar, 'Runs on kwant AI', `avatar, pick ${pick}, ${picked_by}`);
        assert.equal(t.row, 'Sandy · Runs on kwant AI', `row, pick ${pick}, ${picked_by}`);
        assert.doesNotMatch(words(t.host), INTERNAL);
      }
  });

  test(`Cloud, ${model}: the bar's drawer says "Ran on kwant AI." after another bot's reply`, async () => {
    as(true);
    for (const said of [true, false]) {
      const b = await bar({ model, by: 'k_other', said });
      assert.match(b.drawer, /Ran on kwant AI\./, `the server said ${said}`);
      assert.doesNotMatch(words(b.host), INTERNAL);
    }
  });

  test(`Cloud, ${model}: the bar's drawer has no "Moved to" line, with numbers or before them`, async () => {
    as(true);
    for (const numbers of [true, false]) {
      const b = await bar({ model, running: true, picked_by: 'fallback', numbers });
      assert.equal(/tokens in/.test(b.drawer), numbers, 'both spots of the drawer are drawn');
      assert.doesNotMatch(b.drawer, /Moved to|the move/, `numbers ${numbers}`);
      assert.doesNotMatch(words(b.host), INTERNAL, `numbers ${numbers}`);
    }
  });

  test(`Cloud, ${model}: Performance has no "By bot / By model" switch and shows by bot`, async () => {
    as(true);
    const p = await performance(model);
    assert.ok(!p.group() && !p.button('By bot') && !p.button('By model'), 'no switch');
    assert.deepEqual([...new Set(p.asked)], ['bot']);
    assert.match(p.host.querySelector('[data-perf-row]').textContent, /Sandy/);
    assert.equal(p.host.querySelectorAll('select').length, 3, 'the other filters stay');
    assert.doesNotMatch(words(p.host), INTERNAL);
  });
}

test('Cloud: Performance goes back to by bot when the app learns it is on Cloud after "By model" was picked', async () => {
  as(false);
  const p = await performance(MODELS[0]);
  m.flushSync(() => p.button('By model').click());
  await settle();
  assert.match(words(p.host), INTERNAL);
  m.flushSync(() => as(true));
  await settle();
  assert.ok(!p.group(), 'no switch');
  assert.equal(p.asked.at(-1), 'bot');
  assert.doesNotMatch(words(p.host), INTERNAL);
});

test('Cloud: a saved engine that is signed out here changes neither the hover nor the dot', () => {
  as(true);
  const engines = [{ id: 'claude', name: 'Claude Code CLI', kind: 'cli', status: 'needs_auth', detail: null, version: null, models: [], checked_at: null, enabled: true, ready: false }];
  const bot = { preferred_model: 'claude/sonnet', profile_failover: false };
  assert.equal(m.modelBadgeFor(bot, null, engines).label, 'Runs on kwant AI');
  assert.equal(m.pinnedCantRun(bot, engines), null, 'it runs on kwant AI, so it can run');
  assert.equal(m.engineTip('claude/sonnet', engines), 'Runs on kwant AI');
  as(false);
  assert.match(m.pinnedCantRun(bot, engines), /signed out$/, 'own kwant: said as before');
});

test('Cloud: the run line under a reply\'s steps ("Model: kwant-ai/…") is not shown; its effort goes after "Ran on"', () => {
  for (const model of MODELS) {
    const line = `Model: ${model} [Effort: low]`;
    as(true);
    assert.equal(m.isCliRunLine(line), true, model);
    assert.equal(m.effortWords(line), 'low effort', model);
    assert.equal(m.isCliRunLine(`Model: ${model} (Unauthenticated)`), true, model);
    assert.equal(m.effortWords(`Model: ${model} (Unauthenticated)`), null, 'no effort is invented');
    assert.equal(m.isCliRunLine(`${line}\nI compared both plans.`), false, 'real reasoning still shows');
    as(false);
    assert.equal(m.isCliRunLine(line), false, 'own kwant: as before');
    assert.equal(m.effortWords(line), null, 'own kwant: as before');
  }
});

/** A chat with one reply, as the Cloud server saves it, its Details open. */
const chatDetails = async (model) => {
  const meta = JSON.stringify({ ran_on: { ...ran(model), engine_name: 'Custom API', effort: 'low', account: 'kwant AI' } });
  const msg = { id: 'm1', sender_role: 'kwant', sender_name: 'Sandy', kwant_id: BOT, text: 'Here is a plan.', created_at: '2026-12-23T10:00:00Z', tokens_used: 1240, tool_calls: null, reasoning_content: `Model: ${model} [Effort: low]`, meta };
  const host = await mount(h(m.ChatView, {
    title: 'Sandy', messages: [msg], streamingText: '', streamingThinking: '', isStreaming: false, pendingApprovals: [], onSendMessage: async () => true, onResolveApproval: noop,
    kwants: [{ id: BOT, name: 'Sandy', status: 'idle' }], teams: [], onContinueFrom: noop, home: { kind: 'bot', bot: { id: BOT, name: 'Sandy' } }, contextKey: 'c1',
  }));
  m.flushSync(() => [...host.querySelectorAll('button')].find((b) => /^Details/.test(b.textContent.trim())).click());
  await settle();
  return host;
};
const ranOnIn = (host) => [...host.querySelectorAll('[data-reply-details] dt')].find((dt) => dt.textContent === 'Ran on').nextElementSibling.textContent;

test('Cloud: a real chat\'s open Details never name our model, also when the chat was drawn before the app knew', async () => {
  for (const model of MODELS) {
    as(false);
    const host = await chatDetails(model);
    assert.match(words(host), INTERNAL, 'own kwant: as before');
    assert.ok(host.querySelector('[data-reasoning-toggle]'), 'own kwant: the run line is still there');
    m.flushSync(() => as(true));
    await settle();
    assert.equal(ranOnIn(host), 'kwant AI · low effort');
    assert.equal(host.querySelector('[data-reasoning-toggle]'), null);
    assert.doesNotMatch(words(host), INTERNAL);
  }
});

test('Cloud: a reply that came along from an own kwant keeps what it really ran on', async () => {
  as(true);
  assert.equal((await details({ ranOn: 'Claude · Opus 5.5', model: 'Claude Opus 5.5', account: 'Work account' })).ranOn, 'Claude Opus 5.5, on your Work account');
});

test('Cloud: a reply that saved nothing about its model gets no "Ran on"', async () => {
  as(true);
  assert.equal((await details({ tokens: { label: '1.2k tokens', detail: 'in and out' } })).ranOn, null);
});

test('the words follow when the app learns it is on Cloud', async () => {
  as(false);
  const t = await hovers({ model: MODELS[0] });
  assert.match(t.avatar, /Last reply: /);
  m.flushSync(() => as(true));
  await settle();
  assert.equal(t.host.querySelector('.kw-avatar').getAttribute('title').split('\n')[1], 'kwant picks the AI');
});

// ---------------------------------------------------------------------------------------------------- own kwant

test('own kwant: all five places name the model as before', async () => {
  as(false);
  const model = 'acme/fast-1';
  assert.match((await bar({ model })).model, /^Auto · last reply: .*acme\/fast-1$/);
  assert.match((await bar({ model, running: true })).model, /acme\/fast-1$/);
  m.turnEnded(BOT);
  m.resetUsage();
  assert.match((await bar({ model, by: 'k_other' })).drawer, /Ran on .*acme\/fast-1\./);
  assert.equal((await details({ ranOn: `Custom API · ${model}`, model, account: 'Acme', effort: 'medium effort' })).ranOn, 'acme/fast-1, on the Acme account · medium effort');
  assert.match((await hovers({ model })).avatar, /^kwant picks the AI\. Last reply: .*acme\/fast-1$/);
  assert.match((await hovers({ model, running: true })).avatar, /^kwant picked .*acme\/fast-1 for this reply$/);
  assert.match((await hovers({ model, running: true, picked_by: 'fallback' })).row, /^Sandy · Moved to .*acme\/fast-1 for this reply$/);
});

test('own kwant: the drawer still says where a reply moved to, with numbers and before them', async () => {
  as(false);
  const model = 'acme/fast-1';
  assert.match((await bar({ model, running: true, picked_by: 'fallback' })).drawer, /Moved to .*acme\/fast-1 for this reply\. Tokens and cost count from the move\./);
  assert.match((await bar({ model, running: true, picked_by: 'fallback', numbers: false })).drawer, /Moved to .*acme\/fast-1 for this reply\./);
});

test('own kwant: Performance keeps "By bot / By model", and by model names the model', async () => {
  as(false);
  const p = await performance('acme/fast-1');
  assert.ok(p.group());
  assert.equal(p.button('By bot').getAttribute('aria-pressed'), 'true');
  m.flushSync(() => p.button('By model').click());
  await settle();
  assert.equal(p.asked.at(-1), 'model');
  assert.match(p.host.querySelector('[data-perf-row]').textContent, /acme\/fast-1/);
});

// ---- The review card: who checked it (cloud-review-card-says-kwant-ai) ----

/** A finished task checked by `engine` today at 12:10 AM, 4 of 6 steps. `size`: the same AI in another size checked it. */
const checkedBy = (engine, size = false) => {
  const t = new Date();
  const item = m.FIXTURE_REVIEW_ITEMS.needsYou;
  const checked_at = new Date(t.getFullYear(), t.getMonth(), t.getDate(), 0, 10).toISOString();
  return { ...item, verdict: { ...item.verdict, checker: { engine, model: engine, tier_note: size ? 'different_tier' : null }, checked_at, steps_run: 4, steps_total: 6 } };
};
const card = (item) => mount(h(m.ReviewItemView, { item, entry: 'inbox', onDone: noop }));
/** The line on the card, with the narrow space some clocks put before AM as a plain one. */
const line = (host) => host.querySelector('[data-checker-meta]').textContent.replace(/\s/g, ' ');
const AT = '(?:12:10 AM|0?0:10)';

test('Cloud, review card: "Checked by fresh eyes on kwant AI", for both of our models', async () => {
  as(true);
  for (const model of MODELS) {
    const host = await card(checkedBy(model));
    assert.match(line(host), new RegExp(`^Checked by fresh eyes on kwant AI at ${AT} · 4 of 6 steps$`));
    assert.doesNotMatch(words(host), INTERNAL);
  }
});

test('Cloud, review card: another size of our AI checked it, and nothing about setting up another AI', async () => {
  as(true);
  for (const model of MODELS) {
    const host = await card(checkedBy(model, true));
    assert.equal(line(host), 'Checked by a different size of kwant AI · 4 of 6 steps');
    assert.doesNotMatch(words(host), INTERNAL);
  }
});

test('Cloud, review card: a check that came along from an own kwant keeps the AI that did it', async () => {
  as(true);
  for (const engine of ['Codex', 'Claude', 'glm-4.6']) {
    assert.match(line(await card(checkedBy(engine))), new RegExp(`^Checked by fresh eyes on ${engine} at ${AT} · 4 of 6 steps$`));
    assert.equal(line(await card(checkedBy(engine, true))), `Checked by a different size of ${engine} · 4 of 6 steps`);
  }
});

test('Cloud, review card: the line corrects itself when the app learns late that it is on Cloud', async () => {
  as(false);
  const host = await card(checkedBy('kwant-ai/everyday'));
  assert.match(line(host), /on kwant-ai\/everyday at/);
  m.flushSync(() => as(true));
  await settle();
  assert.match(line(host), /^Checked by fresh eyes on kwant AI at/);
});

test('Own kwant, review card: every word stays, whatever checked it', async () => {
  as(false);
  for (const engine of ['Codex', 'Claude', 'glm-4.6', ...MODELS]) {
    assert.match(line(await card(checkedBy(engine))), new RegExp(`^Checked by fresh eyes on ${engine} at ${AT} · 4 of 6 steps$`));
    assert.equal(line(await card(checkedBy(engine, true))), `Checked by a different size of ${engine} (no other AI is set up) · 4 of 6 steps`);
  }
});

test('Review card: no checker, no line, on Cloud and on an own kwant', () => {
  const item = checkedBy('kwant-ai/everyday');
  for (const hosted of [true, false]) {
    as(hosted);
    assert.equal(m.checkerMeta({ ...item, verdict: { ...item.verdict, checker: null } }), null);
    assert.equal(m.checkerMeta({ ...item, verdict: { ...item.verdict, result: 'none' } }), null);
  }
});

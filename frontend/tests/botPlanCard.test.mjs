// kg6a guide-plan-card (Iris): a bot's plan as one card on the BotActionCard frame, with Set it all up,
// Undo all (and its 409 line), the destructive row and "This one's yours" with [I added it].
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export * as p from './src/botPlans';
  export { ApiError } from './src/botActions';
  export { planFixtures, planMeta, yoursStep } from './src/dev/planFixtures';
  export { PlanCard } from './src/components/PlanCard';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
`);
const { p, planFixtures: fx } = m;
const h = m.createElement;

const text = (html) => html.replace(/<[^>]+>/g, ' ').replace(/’/g, "'").replace(/&#x27;|&#39;/g, "'").replace(/&quot;/g, '"').replace(/&amp;/g, '&').replace(/\s+/g, ' ').trim();
const buttons = (html) => [...html.matchAll(/<button[^>]*>([\s\S]*?)<\/button>/g)].map((x) => text(x[1]));
const props = (raw, over = {}) => ({ meta: p.parseBotPlanMeta(raw), messageId: 'm1', kwantName: 'Pip', kwantId: 'pip', onAct: async () => {}, onStepDone: async () => {}, ...over });
const render = (raw, over) => m.renderToStaticMarkup(h(m.PlanCard, props(raw, over)));
// The plan's own section (not the yours cards after it).
const planPart = (html) => html.split('</section>')[0];
const statusTag = (html) => (planPart(html).match(/role="status"[^>]*>\s*<span[^>]*>/) ?? [''])[0];
const status = (html) => text((planPart(html).match(/role="status"[^>]*>([\s\S]*?)<\/p>/) ?? [])[1] ?? '');

test('the plan meta parses, and anything it cannot read falls back to the message text', () => {
  const meta = p.parseBotPlanMeta(JSON.stringify(fx.proposed()));
  assert.equal(meta.plan_id, 'p1');
  assert.equal(meta.steps.length, 6);
  assert.equal(meta.total, 6);
  assert.equal(meta.can_apply, true);
  assert.equal(p.parseBotPlanMeta({ ...fx.undone(), can_undo: true }).can_undo, false, 'a finished plan offers nothing');
  assert.equal(p.parseBotPlanMeta({ ...fx.proposed(), status: 'weird' }), null);
  assert.equal(p.parseBotPlanMeta({ ...fx.proposed(), steps: [{ nope: 1 }] }), null);
  assert.equal(p.parseBotPlanMeta({ kind: 'bot_action', action_id: 'a' }), null);
  assert.equal(p.parseBotPlanMeta('not json'), null);
});

test('proposed: wants to set up 6 things, nothing changes until you tap, Set it all up / Change / Not now', () => {
  const html = render(fx.proposed(), { onChange: () => {} });
  const t = text(html);
  assert.match(t, /Pip wants to set up 6 things/);
  assert.match(t, /A team for your bakery: 3 bots, 1 team, 2 routines\./);
  assert.equal(status(html), 'Nothing changes until you tap. One Undo takes back all 6.');
  assert.deepEqual(buttons(html), ['Set it all up', 'Change', 'Not now']);
  assert.equal((html.match(/data-plan-row="todo"/g) ?? []).length, 6);
  assert.match(html, /aria-labelledby="bot-plan-m1"/);
  assert.match(html, /<ul aria-label="The changes"/);
  assert.match(t, /to do: .*Bot .*Made bot 'Orders'/);
  assert.doesNotMatch(html, /holo|kw-sticker/);
  // No composer hook: Change is left out
  assert.deepEqual(buttons(render(fx.proposed())), ['Set it all up', 'Not now']);
});

test('applying: per-step progress from the meta, a disabled Setting up…, the spinner stops under reduced motion', () => {
  const html = render(fx.applying());
  assert.match(text(html), /Pip is setting up 6 things/);
  assert.equal(status(html), "Setting up 4 of 6… Undo all comes back when it's finished.");
  assert.equal((html.match(/data-plan-row="done"/g) ?? []).length, 4);
  assert.equal((html.match(/data-plan-row="current"/g) ?? []).length, 1);
  assert.equal((html.match(/data-plan-row="waiting"/g) ?? []).length, 1);
  assert.deepEqual(buttons(html), ['Setting up…']);
  assert.match(html, /<button type="button" disabled=""/);
  for (const spin of html.match(/class="[^"]*animate-spin[^"]*"/g)) assert.match(spin, /motion-reduce:animate-none/);
  assert.match(html, /border-sky-800/);
});

test('applied: Done. 6 of 6. and Undo all 6', () => {
  const html = render(fx.applied());
  assert.match(text(html), /Pip set up 6 things/);
  assert.equal(status(html), 'Done. 6 of 6.');
  assert.deepEqual(buttons(html), ['Undo all 6']);
  assert.match(statusTag(html), /text-ok/);
  assert.match(html, /border-ok\/25/);
});

test('applied with a failed step: Done. 5 of 6., the row gets a plain err chip, Undo all 5', () => {
  const html = render(fx.appliedFailed());
  const t = text(html);
  assert.match(t, /Pip set up 5 things/);
  assert.equal(status(html), "Done. 5 of 6. One didn't go through: a bot named 'Suppliers' already exists.");
  assert.match(html, /data-plan-row="failed"/);
  assert.match(html, /kw-chip kw-chip-bad[^"]*"><span>Not done: a bot named &#x27;Suppliers&#x27; already exists/);
  assert.deepEqual(buttons(html), ['Undo all 5']);
  // Something didn't go through, so the line is info, not success; the card keeps its teal border.
  assert.equal(p.planStatus(p.parseBotPlanMeta(fx.appliedFailed())).tone, 'info');
  assert.doesNotMatch(statusTag(html), /text-ok/);
  assert.match(html, /border-ok\/25/);
});

test('applied with every step failed: couldn\'t set up any, Nothing went through, info tone, zinc border, no buttons', () => {
  const raw = fx.appliedAllFailed();
  const html = render(raw);
  assert.match(text(html), /Pip couldn't set up any of the 6 things/);
  assert.doesNotMatch(text(html), /Pip set up 0 things/);
  assert.equal(status(html), 'Nothing went through. Each row says why.');
  assert.equal(p.planStatus(p.parseBotPlanMeta(raw)).tone, 'info');
  assert.doesNotMatch(statusTag(html), /text-ok/);
  assert.doesNotMatch(planPart(html), /border-ok/);
  assert.match(planPart(html), /border-zinc-800 bg-zinc-900\/60|bg-zinc-900\/60 shadow-sm border-zinc-800/);
  assert.equal([...html.matchAll(/data-plan-row="failed"/g)].length, 6);
  assert.deepEqual(buttons(html), []);
  // One thing that failed reads in the singular.
  const one = p.parseBotPlanMeta(raw);
  one.steps = one.steps.slice(0, 1);
  one.total = 1;
  assert.equal(p.planHeader(one, 'Pip'), 'Pip couldn’t set up the one thing');
});

test('undone: struck through, Undone. All 6 are back, no buttons; a step that stays is named', () => {
  const html = render(fx.undone());
  assert.match(planPart(html), /line-through/);
  assert.equal(status(html), 'Undone. All 6 are back the way they were.');
  assert.equal((html.match(/data-plan-row="undone"/g) ?? []).length, 6);
  assert.deepEqual(buttons(html), []);

  const stays = render(fx.undoneStays());
  assert.equal(status(stays), "Undone. 5 are back the way they were. Made routine 'Tomorrow's orders', every day 6:00 PM in #bakery stays.");
  assert.match(stays, /data-plan-row="stays"/);
  // With Undo all's reply at hand, its "it stays: …" reason is used
  const meta = p.parseBotPlanMeta(fx.undoneStays());
  assert.equal(
    p.planStatus(meta, null, [{ id: 'a5', step: 5, action: 'routine_create', summary: '', status: 'applied', reason: 'it stays: it already ran.' }]).label,
    "Undone. 5 are back the way they were. Made routine 'Tomorrow's orders', every day 6:00 PM in #bakery: it stays: it already ran.",
  );
});

test('declined: struck through, Declined. Nothing changed., no buttons', () => {
  const html = render(fx.declined());
  assert.match(text(html), /Pip wanted to set up 6 things/);
  assert.equal(status(html), 'Declined. Nothing changed.');
  assert.deepEqual(buttons(html), []);
  assert.equal((html.match(/data-plan-row="not_done"/g) ?? []).length, 6);
});

test('a destructive step is an amber row that asks on its own card, and is not counted', () => {
  const html = render(fx.destructive());
  const t = text(html);
  assert.match(t, /Pip wants to set up 6 things/);
  assert.match(t, /needs your OK: .*Space .*Archive space 'Bakery test' · asks you on its own card/);
  assert.match(html, /data-plan-row="own"/);
  assert.equal(status(html), 'Nothing changes until you tap. One Undo takes back all 6.');
});

test('live merge: a step event’s plan replaces the older meta; a finished plan never goes back', () => {
  const proposed = p.parseBotPlanMeta(fx.proposed());
  // bot_action_updated { action: { …, plan } } for each step
  let map = p.applyBotPlan({}, p.planOf({ id: 'a4', status: 'applied', plan: fx.applying() }));
  assert.equal(map.p1.status, 'applying');
  assert.equal(map.p1.done, 4);
  assert.equal(p.botPlanView(proposed, map.p1).done, 4);
  map = p.applyBotPlan(map, fx.applied());
  assert.equal(map.p1.status, 'applied');
  // An older proposed card can't take it back
  assert.equal(p.applyBotPlan(map, fx.proposed()), map);
  map = p.applyBotPlan(map, fx.undone());
  assert.equal(p.applyBotPlan(map, fx.applied()), map);
  // The card renders the live meta over the message's
  const html = render(fx.proposed(), { live: p.parseBotPlanMeta(fx.applying()) });
  assert.equal(status(html), "Setting up 4 of 6… Undo all comes back when it's finished.");
  // A route reply ({plan, results}) feeds the same store
  assert.equal(p.applyBotPlan({}, p.planOf({ plan: fx.applied(), results: [] })).p1.status, 'applied');
  assert.equal(p.planResults({ plan: {}, results: [{ id: 'a1', step: 1, status: 'applied', reason: null }] })[0].id, 'a1');
  // An older card that says a yours step still waits doesn't undo the person's Done
  const done = p.applyBotPlan({}, fx.yoursDone());
  assert.equal(p.applyBotPlan(done, fx.yoursWaiting()).p1.steps.at(-1).status, 'done');
});

test('Undo all 409 is told apart from a double tap', () => {
  assert.equal(p.isUndoConflict(new m.ApiError('Something changed after this. Undo that first, or undo these one by one.', 409)), true);
  assert.equal(p.isUndoConflict(new m.ApiError('this plan is being undone right now', 409)), false);
  assert.equal(p.isUndoConflict(new m.ApiError('Something changed after this.', 500)), false);
});

test('yours waiting: Hand header, plain Needs you chip, what, why, Where in real labels, I added it', () => {
  const html = render(fx.yoursWaiting());
  const yours = html.split('</section>')[1];
  const t = text(yours);
  assert.match(t, /This one's yours Needs you/);
  assert.match(yours, /kw-chip kw-chip-warn">Needs you/);
  assert.match(t, /Add an OpenAI key, so Social posts can draw a picture for each post\./);
  assert.match(t, /Why: Pip never enters keys\. They stay yours\./);
  assert.match(t, /Where Settings › This space › Apps & accounts/);
  assert.match(t, /The other 6 are done and work without it\./);
  assert.deepEqual(buttons(yours), ['I added it'], 'Show me only with a handler; no Skip');
  assert.deepEqual(buttons(render(fx.yoursWaiting(), { onShowMe: () => {} }).split('</section>')[1]), ['Show me', 'I added it']);
  // The yours step isn't counted in the plan
  assert.equal(status(html), 'Done. 6 of 6.');
  assert.doesNotMatch(yours, /holo|kw-sticker/);
});

test('yours done (by the person or the server spotting the key): ok border, the note, no buttons', () => {
  const html = render(fx.yoursDone());
  const yours = html.split('</section>')[1];
  assert.match(text(yours), /This one was yours/);
  assert.match(text(yours), /Done, by you\. Nothing for Pip to undo\./);
  assert.match(yours, /border-ok\/25/);
  assert.doesNotMatch(yours, /Needs you/);
  assert.deepEqual(buttons(yours), []);
});

// --- Interaction

const mounted = new Set();
afterEach(() => {
  for (const u of mounted) u();
  document.body.replaceChildren();
});
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const mount = async (pr) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const draw = (next) => root.render(h(m.PlanCard, next));
  draw(pr);
  await settle();
  const u = () => {
    if (!mounted.delete(u)) return;
    root.unmount();
    host.remove();
  };
  mounted.add(u);
  return { host, draw };
};
const click = async (el) => {
  el.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  await settle();
};
const btn = (host, label) => [...host.querySelectorAll('button')].find((b) => b.textContent.trim() === label);

test('Set it all up posts apply and reads as applying while it runs', async () => {
  const calls = [];
  let finish;
  const { host } = await mount(props(fx.proposed(), { onAct: (id, a) => (calls.push([id, a]), new Promise((r) => (finish = r))) }));
  await click(btn(host, 'Set it all up'));
  assert.deepEqual(calls, [['p1', 'apply']]);
  assert.match(host.textContent, /Pip is setting up 6 things/);
  assert.match(host.textContent, /Setting up 0 of 6…/);
  assert.ok(btn(host, 'Setting up…').disabled);
  finish({ results: [] });
  await settle();
});

// A step of `raw` with one change to the settings, and the reply of a route that left `reason` on it.
const settingsPlan = (raw, summary, status) => ({
  ...raw,
  steps: [{ ...raw.steps[0], action: 'settings_update', target_kind: 'settings', summary, status, can_undo: status === 'applied' }],
  done: status === 'applied' ? 1 : 0,
  total: 1,
});
const settingsReply = (summary, reason) => ({ results: p.planResults({ results: [{ id: 'a1', step: 1, action: 'settings_update', summary, status: 'applied', reason }] }) });
const alerts = (host) => [...host.querySelectorAll('[role="alert"]')].map((a) => a.textContent);

test('Set it all up that saved only some settings says what it couldn’t save, and nothing about putting back', async () => {
  // What settings_update tells the bot; only the last two sentences are for the person
  const reason =
    'Saved timezone = "Europe/Berlin" (for every space). The person sees a card with Undo. Tell them in one sentence what will happen. Not everything was saved: Could not save your city. Check free disk space, then save again.';
  const saved = 'changed settings: timezone = "Europe/Berlin"';
  let pr;
  const { host, draw } = await mount(
    (pr = props(settingsPlan(fx.proposed(), 'change settings: timezone = "Europe/Berlin", location = "Berlin"', 'pending'), {
      onAct: async () => {
        draw({ ...pr, live: p.parseBotPlanMeta(settingsPlan(fx.applied(), saved, 'applied')) });
        return settingsReply(saved, reason);
      },
    })),
  );
  await click(btn(host, 'Set it all up'));
  assert.deepEqual(alerts(host), ['Not everything was saved: Could not save your city. Check free disk space, then save again.']);
  assert.doesNotMatch(host.textContent, /put back|The person sees|Tell them/);
  assert.ok(btn(host, 'Undo'), 'what was saved can be undone');
});

test('Undo that couldn’t put a step back still says so', async () => {
  const saved = 'changed settings: timezone = "Europe/Berlin"';
  const { host } = await mount(
    props(settingsPlan(fx.applied(), saved, 'applied'), { onAct: async () => settingsReply(saved, 'Could not save your time zone. Check free disk space, then save again.') }),
  );
  await click(btn(host, 'Undo'));
  assert.deepEqual(alerts(host), [`Couldn’t put back ${saved}: Could not save your time zone. Check free disk space, then save again.`]);
});

test('a 409 on Undo all keeps the button and shows the server line as a plain err chip', async () => {
  const line = 'Something changed after this. Undo that first, or undo these one by one.';
  const calls = [];
  const { host } = await mount(props(fx.applied(), { onAct: async (id, a) => (calls.push([id, a]), { conflict: line }) }));
  await click(btn(host, 'Undo all 6'));
  assert.deepEqual(calls, [['p1', 'undo']]);
  assert.ok(btn(host, 'Undo all 6'), 'the button stays');
  assert.equal(btn(host, 'Undo all 6').disabled, false);
  const alert = host.querySelector('[role="alert"]');
  assert.equal(alert.textContent, line);
  assert.match(alert.innerHTML, /kw-chip kw-chip-bad/);
  assert.doesNotMatch(host.innerHTML, /Show the changes/);
});

test('any other failure: "I couldn’t finish: …" as a plain err chip, and the buttons come back', async () => {
  const { host } = await mount(props(fx.proposed(), { onAct: async () => ({ error: 'I couldn’t finish: the space is archived. Nothing else changed.' }) }));
  await click(btn(host, 'Set it all up'));
  assert.match(host.querySelector('[role="alert"]').textContent, /I couldn’t finish: the space is archived\. Nothing else changed\./);
  assert.equal(btn(host, 'Set it all up').disabled, false);
});

test('Not now posts decline; Change puts the plan in the composer', async () => {
  const calls = [];
  const drafts = [];
  const { host } = await mount(props(fx.proposed(), { onAct: async (id, a) => void calls.push(a), onChange: (t) => drafts.push(t) }));
  await click(btn(host, 'Change'));
  assert.deepEqual(drafts, ['Change the plan: A team for your bakery: 3 bots, 1 team, 2 routines.']);
  await click(btn(host, 'Not now'));
  assert.deepEqual(calls, ['decline']);
});

test('[I added it] posts to the right step, and the card shows done from the reply', async () => {
  const posted = [];
  let pr;
  const { host, draw } = await mount(
    (pr = props(fx.yoursWaiting(), {
      onStepDone: async (id, step) => {
        posted.push([id, step]);
        // The app stores the reply (the card meta) as the live card
        draw({ ...pr, live: p.parseBotPlanMeta(fx.yoursDone()) });
      },
    })),
  );
  await click(btn(host, 'I added it'));
  assert.deepEqual(posted, [['p1', 7]]);
  const yours = host.querySelector('[data-yours-step="7"]');
  assert.equal(yours.dataset.yoursStatus, 'done');
  assert.match(yours.textContent, /This one was yours/);
  assert.match(yours.textContent, /Done, by you\. Nothing for Pip to undo\./);
  assert.equal(yours.querySelectorAll('button').length, 0);
});

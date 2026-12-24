// Pip's suggested questions (pip-chips-above-the-box, Oleks, Dec 24: "when i click on suggestions, my bubble should
// appear below"): they sit in a strip above the box, never in the conversation; a tap shows your bubble at once.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { GuideLayer, openGuidePanel, closeGuidePanel } from './src/components/PipHome';
  export { clearMoods, moodTurnStarted, moodTurnEnded, setMoodNeedsYou } from './src/kwantMood';
  export { turnStarted, turnEnded } from './src/kwantActivity';
`);
const h = m.React.createElement;
const [WHO, MAKE, ONE] = ['Who answers in #general?', 'How do I make a channel?', 'How do I ask one bot only?'];

/** Waits for the condition, with a deadline; says what never came. */
const until = async (what, fn, ms = 3000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = fn();
    if (v) return v;
    if (Date.now() > end) assert.fail(`never happened: ${what}`);
    await new Promise((r) => setTimeout(r, 5));
  }
};

let ids = 0;
const mine = (text) => ({ id: `u${++ids}`, sender_role: 'user', sender_id: 'PlayerHero', text });
const pips = (text) => ({ id: `p${++ids}`, sender_role: 'kwant', sender_id: 'pip1', text });

/** Pip's open panel on #general over a pretend server: `chat` is what it has saved; each send waits for accept() or refuse(). */
async function panel(chat, { phone = false } = {}) {
  const was = g.fetch;
  const sends = [];
  g.fetch = g.window.fetch = (url, init) => {
    if (url !== '/api/chat/send') return Promise.resolve({ ok: true, json: async () => [...chat] });
    const prompt = JSON.parse(init.body).prompt;
    return new Promise((answer) =>
      sends.push({
        prompt,
        accept() {
          const saved = mine(prompt);
          chat.push(saved);
          answer({ ok: true, json: async () => ({ status: 'dispatched', user_message_id: saved.id }) });
        },
        refuse: (status = 500) => answer({ ok: false, status, json: async () => ({}) }),
      }),
    );
  };
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  m.flushSync(() => root.render(h(m.GuideLayer, { guide: { id: 'pip1', name: 'Pip', removed: false }, phone, screen: { id: 'chat/general', path: ['#general'] }, version: '0.12.39', onOpenChat() {}, onRemove: async () => null })));
  m.flushSync(() => m.openGuidePanel('help'));
  const list = () => host.querySelector('[data-guide-messages]');
  const chips = () => [...host.querySelectorAll('[data-guide-chips] button')].map((b) => b.textContent);
  const field = () => host.querySelector('[aria-label="Ask Pip"]');
  await until('the messages load', () => !host.querySelector('[aria-label="Loading"]'));
  return {
    host, sends, list, chips, field,
    tap: (q) => m.flushSync(() => [...host.querySelectorAll('[data-guide-chips] button')].find((b) => b.textContent === q).click()),
    type: (text) =>
      m.flushSync(() => {
        Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set.call(field(), text);
        field().dispatchEvent(new window.Event('input', { bubbles: true }));
      }),
    submit: () => m.flushSync(() => host.querySelector('[data-guide-panel] form').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }))),
    turnStarts: () => m.flushSync(() => (m.turnStarted('pip1', 't1'), m.moodTurnStarted('pip1'))),
    turnEnds: () => m.flushSync(() => (m.turnEnded('pip1', 't1'), m.moodTurnEnded('pip1', 'completed'))),
    /** What the conversation says, top to bottom. */
    reads: () => list().textContent,
    times: (q) => list().textContent.split(q).length - 1,
    close() {
      m.flushSync(() => m.closeGuidePanel());
      root.unmount();
      host.remove();
      m.turnEnded('pip1', 't1');
      m.clearMoods();
      g.fetch = g.window.fetch = was;
    },
  };
}

test('the suggestions sit above the box, not in the conversation', async () => {
  for (const phone of [false, true]) {
    const p = await panel([pips('Hi, I am Pip.')], { phone });
    try {
      assert.deepEqual(p.chips(), [WHO, MAKE, ONE]);
      const strip = p.host.querySelector('[data-guide-chips]');
      assert.equal(p.list().contains(strip), false, 'outside the scrolling list');
      assert.ok(strip.closest('form'), 'in the form');
      assert.ok(strip.compareDocumentPosition(p.field()) & 4, 'before the box');
    } finally {
      p.close();
    }
  }
});

test('a tap shows your bubble last, then "Reading the manual…", before the server has answered', async () => {
  const p = await panel([mine('Hello?'), pips('Hi, I am Pip.')]);
  try {
    p.tap(ONE);
    assert.equal(p.sends.length, 1, 'still on its way');
    assert.match(p.reads(), /Hi, I am Pip\.How do I ask one bot only\?Reading the manual…$/);
  } finally {
    p.close();
  }
});

test('one bubble from tap to answer, and no suggestions until the answer is there', async () => {
  const chat = [pips('Hi, I am Pip.')];
  const p = await panel(chat);
  try {
    p.tap(ONE);
    assert.deepEqual(p.chips(), [], 'hidden while it sends');
    p.sends[0].accept();
    await until('the saved message is on screen', () => !p.host.querySelector('[data-guide-pending]'));
    assert.equal(p.times(ONE), 1);
    assert.match(p.reads(), /Reading the manual…$/, 'sent, turn not started yet');
    assert.deepEqual(p.chips(), []);
    p.turnStarts();
    assert.match(p.reads(), /Reading the manual…$/);
    assert.deepEqual(p.chips(), []);
    chat.push(pips('Write @ and its name.'));
    p.turnEnds();
    assert.match(p.reads(), /Reading the manual…$/, 'the turn is over, its answer not loaded yet');
    assert.deepEqual(p.chips(), []);
    await until('the answer', () => /How do I ask one bot only\?Write @ and its name\.$/.test(p.reads().trim()));
    assert.equal(p.times(ONE), 1);
    assert.deepEqual(p.chips(), [WHO, MAKE], 'back, without the one just asked');
  } finally {
    p.close();
  }
});

test('asking the same words again shows a second bubble at once', async () => {
  const p = await panel([mine(ONE), pips('Write @ and its name.')]);
  try {
    p.type(ONE);
    p.submit();
    assert.equal(p.times(ONE), 2);
    assert.match(p.reads(), /How do I ask one bot only\?Reading the manual…$/);
  } finally {
    p.close();
  }
});

test('a question already asked is not offered, whatever its case or spaces; with none left there is no strip', async () => {
  const some = await panel([mine('  how do I ask ONE bot only? '), pips('Write @ and its name.')]);
  try {
    assert.deepEqual(some.chips(), [WHO, MAKE]);
  } finally {
    some.close();
  }
  const all = await panel([mine(WHO), mine(MAKE), mine(ONE), pips('All answered.')]);
  try {
    assert.equal(all.host.querySelector('[data-guide-chips]'), null);
  } finally {
    all.close();
  }
});

test('no suggestions while Pip waits for you: a tap would count as your answer', async () => {
  const p = await panel([pips('Shall I make the channel?')]);
  try {
    m.flushSync(() => m.setMoodNeedsYou(['pip1']));
    assert.deepEqual(p.chips(), []);
    assert.doesNotMatch(p.reads(), /Reading the manual/);
  } finally {
    p.close();
  }
});

test('a failed send takes the bubble back, puts the question in the box, and Send again sends it', async () => {
  const p = await panel([pips('Hi, I am Pip.')]);
  try {
    p.tap(ONE);
    p.sends[0].refuse();
    const again = await until('Send again', () => [...p.host.querySelectorAll('button')].find((b) => b.textContent === 'Send again'));
    assert.equal(p.times(ONE), 0, 'no bubble for what was not sent');
    assert.doesNotMatch(p.reads(), /Reading the manual/);
    assert.equal(p.field().value, ONE);
    assert.deepEqual(p.chips(), [], 'no strip beside the error: on a short page the two push the box out of view');
    m.flushSync(() => again.click());
    assert.deepEqual(p.sends.map((s) => s.prompt), [ONE, ONE]);
    assert.equal(p.times(ONE), 1);
    assert.equal(p.field().value, '');
  } finally {
    p.close();
  }
});

const DRAFT_CASES = [
  [500, 'fails', 'kwant hit an error. Show details has the log line.'],
  [503, 'meets a restarting kwant', 'kwant is restarting.'],
];
for (const [status, why, cause] of DRAFT_CASES)
  test(`a tap leaves your draft in the box, also when the send ${why}; Send again sends the question`, async () => {
    const p = await panel([pips('Hi, I am Pip.')]);
    try {
      p.type('Can Pip read my');
      p.tap(ONE);
      assert.equal(p.field().value, 'Can Pip read my');
      p.sends[0].refuse(status);
      const again = await until('Send again', () => [...p.host.querySelectorAll('button')].find((b) => b.textContent === 'Send again'));
      assert.equal(p.field().value, 'Can Pip read my');
      const said = p.host.querySelector('[data-problem="pip-send"]').textContent;
      assert.ok(said.includes('Not sent to Pip'), said);
      assert.ok(said.includes(`${cause} Send again sends “${ONE}”.`), said);
      assert.doesNotMatch(said, /Your text is kept|comes back by itself/);
      assert.deepEqual(p.chips(), [], 'no strip beside the error');
      m.flushSync(() => again.click());
      assert.equal(p.sends[1].prompt, ONE);
      p.sends[1].accept();
      await until('the saved message is on screen', () => !p.host.querySelector('[data-guide-pending]'));
      assert.equal(p.field().value, 'Can Pip read my');
    } finally {
      p.close();
    }
  });

test('when sending again cannot work, there is no button, and the question is a suggestion again', async () => {
  const p = await panel([pips('Hi, I am Pip.')]);
  try {
    p.type('Can Pip read my');
    p.tap(ONE);
    p.sends[0].refuse(404);
    const said = await until('the error', () => p.host.querySelector('[data-problem="pip-send"]'));
    assert.ok(said.textContent.includes('This one is gone.'), said.textContent);
    assert.doesNotMatch(p.host.textContent, /Send again/);
    assert.equal(p.field().value, 'Can Pip read my');
    assert.deepEqual(p.chips(), [WHO, MAKE, ONE]);
  } finally {
    p.close();
  }
});

test('a long question is cut at 60 characters where the error names it, and sent whole', async () => {
  const long = 'Can a routine that runs every weekday morning also send its result to two channels?';
  const p = await panel([pips('Hi, I am Pip.')]);
  try {
    p.type(long);
    m.flushSync(() => p.host.querySelector('[aria-label="Send"]').click());
    p.type('Can Pip read my');
    p.sends[0].refuse();
    const again = await until('Send again', () => [...p.host.querySelectorAll('button')].find((b) => b.textContent === 'Send again'));
    const quoted = /Send again sends “(.*?)”/.exec(p.host.querySelector('[data-problem="pip-send"]').textContent)?.[1] ?? '';
    assert.ok(quoted.endsWith('…') && quoted.length <= 60 && long.startsWith(quoted.slice(0, -1)), quoted);
    m.flushSync(() => again.click());
    assert.equal(p.sends[1].prompt, long);
  } finally {
    p.close();
  }
});

// ---------- pip-chips-short-page ----------

const sendAgain = (p) => [...p.host.querySelectorAll('button')].find((b) => b.textContent === 'Send again');
const said = (p) => p.host.querySelector('[data-problem="pip-send"]')?.textContent ?? '';

test('no strip beside any failed send, a restart too; it comes back when the failed question is deleted', async () => {
  for (const status of [500, 503, 404]) {
    const p = await panel([pips('Hi, I am Pip.')], { phone: true });
    try {
      p.tap(ONE);
      p.sends[0].refuse(status);
      await until('the error', () => said(p));
      assert.equal(p.field().value, ONE);
      assert.deepEqual(p.chips(), [], `${status}: only the error and the box`);
      assert.doesNotMatch(p.list().className, /(^|\s)p[ytb]?-/, 'space on the list itself is height it cannot give to the box on a short page');
      p.type('How do I ask one');
      assert.ok(said(p), 'editing the question keeps the error');
      p.type('');
      assert.equal(said(p), '', 'nothing left to send again');
      assert.deepEqual(p.chips(), [WHO, MAKE, ONE]);
    } finally {
      p.close();
    }
  }
});

test('after Send again, focus is in the box on a computer and on the panel on a phone, never on the page', async () => {
  for (const phone of [false, true])
    for (const draft of ['', 'Can Pip read my']) {
      const p = await panel([pips('Hi, I am Pip.')], { phone });
      try {
        p.tap(ONE);
        if (draft) p.type(draft);
        p.sends[0].refuse();
        const again = await until('Send again', () => sendAgain(p));
        again.focus();
        m.flushSync(() => again.click());
        assert.equal(p.sends[1].prompt, ONE);
        const want = phone ? p.host.querySelector('[data-guide-panel]') : p.field();
        assert.ok(document.activeElement === want, `${phone ? 'phone' : 'computer'}: ${document.activeElement.outerHTML.slice(0, 80)}`);
      } finally {
        p.close();
      }
    }
});

const [FIRST, SECOND, THIRD] = ['Can a routine post to two channels?', 'Can Pip read my files?', 'Where is my data?'];

/** FIRST was sent, SECOND typed meanwhile, and FIRST failed. */
async function firstFailed() {
  const p = await panel([pips('Hi, I am Pip.')]);
  p.type(FIRST);
  p.submit();
  p.type(SECOND);
  p.sends[0].refuse();
  await until('Send again', () => sendAgain(p));
  return p;
}

test('a typed question that failed stays with Send again when you send something else', async () => {
  const p = await firstFailed();
  try {
    p.submit();
    assert.equal(p.sends[1].prompt, SECOND);
    assert.equal(p.field().value, '');
    // One line now: on a short page the full error leaves no room for the bubble and the answer.
    const small = () => {
      assert.equal(said(p), `Not sent: “${FIRST}”Send again`);
      assert.equal(p.host.querySelector('[data-problem="pip-send"] details'), null, 'no Show details');
    };
    small();
    assert.equal(sendAgain(p).disabled, true, 'one send at a time');
    p.sends[1].accept();
    await until('the second is saved', () => !p.host.querySelector('[data-guide-pending]') && !sendAgain(p).disabled);
    small();
    m.flushSync(() => sendAgain(p).click());
    assert.equal(p.sends[2].prompt, FIRST);
    assert.equal(said(p), '');
  } finally {
    p.close();
  }
});

test('both fail: one is in the box and the other behind Send again, whatever the second error is', async () => {
  for (const status of [500, 503, 404]) {
    const p = await firstFailed();
    try {
      p.submit();
      p.sends[1].refuse(status);
      await until('the second is back in the box', () => p.field().value === SECOND);
      assert.ok(said(p).includes(`Send again sends “${FIRST}”.`), `${status}: ${said(p)}`);
      assert.match(said(p), /^Not sent to Pip/, `${status}: the whole error again`);
      m.flushSync(() => sendAgain(p).click());
      assert.equal(p.sends[2].prompt, FIRST);
      assert.equal(p.field().value, SECOND);
    } finally {
      p.close();
    }
  }
});

test('two fail while you type a third: Send again sends them one after the other, and the third stays in the box', async () => {
  for (const status of [500, 404]) {
    const p = await firstFailed();
    try {
      p.submit();
      p.type(THIRD);
      p.sends[1].refuse(status);
      await until('the second failed', () => !p.host.querySelector('[data-guide-pending]') && !sendAgain(p).disabled);
      for (const [i, q] of [FIRST, SECOND].entries()) {
        assert.ok(said(p).includes(i ? `Not sent: “${q}”` : `Send again sends “${q}”.`), said(p));
        m.flushSync(() => sendAgain(p).click());
        assert.equal(p.sends[2 + i].prompt, q);
        p.sends[2 + i].accept();
        await until('it is saved', () => !p.host.querySelector('[data-guide-pending]') && !sendAgain(p)?.disabled);
      }
      assert.equal(said(p), '');
      assert.equal(p.field().value, THIRD);
    } finally {
      p.close();
    }
  }
});

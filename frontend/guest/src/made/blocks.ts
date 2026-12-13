// pa12 P2: kwant's ready-made blocks for "Make your own" pocket apps (path (b), pa12/plan.md section 3). A bot
// describes its screens as data (`screens.<surface>.blocks`) and this file draws them on the phone, the big screen and
// the host remote. No bot-written code runs here. Text goes in through text nodes only (dom.ts `h`), nothing sets a
// style attribute, and nothing works out a number: counts, tallies, scores and the timer's end all come from the box.
// The shapes are in autonomy/pocket-apps/pa12/P2/blocks.md, the contract for Lin's validator and Vega's builder.
import { creature, h, Kid } from '../dom';
import { Block, clock, Collection, Field, fmt, MadeView, MoneyView, secondsLeft, Surface, Value, who } from './view';

/** Sends one action; resolves to an error sentence to show by the block, or null when the box took it. */
export type Send = (name: string, body: Record<string, unknown>) => Promise<string | null>;

/** What the page keeps between draws: typed drafts, which block is waiting on the box, the last refusal per block. */
export interface Ui {
  drafts: Map<string, string>;
  busy: Set<string>;
  errors: Map<string, string>;
  redraw: () => void;
}
export const newUi = (redraw: () => void): Ui => ({ drafts: new Map(), busy: new Set(), errors: new Map(), redraw });

export interface Ctx {
  v: MadeView;
  surface: Surface;
  send: Send;
  ui: Ui;
  /** This device's clock and the box's lead on it, for the countdown. */
  now: number;
  skew: number;
}

const plural = (n: number, noun: [string, string]): string => `${n.toLocaleString(undefined)} ${n === 1 ? noun[0] : noun[1]}`;
const shown = (x: Value | undefined): string => (x === undefined ? '' : typeof x === 'boolean' ? (x ? 'Yes' : 'No') : String(x));
const can = (c: Ctx, action: string) => c.surface === 'remote' && c.v.can.includes(action);
/** A cost's client_id, as desk/outbox.ts clientId (copied so the made chunk doesn't share a chunk with the desk). */
const clientId = (now: number): string => `c${now.toString(36)}${Math.floor(Math.random() * 36 ** 6).toString(36).padStart(6, '0')}`;

async function run(c: Ctx, key: string, name: string, body: Record<string, unknown>, after?: () => void, place?: (err: string) => boolean): Promise<void> {
  if (c.ui.busy.has(key)) return;
  c.ui.busy.add(key);
  c.ui.errors.delete(key);
  c.ui.redraw();
  const err = await c.send(name, body);
  c.ui.busy.delete(key);
  if (err) {
    if (!place?.(err)) c.ui.errors.set(key, err);
  } else after?.();
  c.ui.redraw();
}

const btn = (c: Ctx, key: string, label: string, onclick: () => void, cls = 'gbtn', extra: Record<string, string | boolean> = {}) =>
  h('button', { type: 'button', class: cls, disabled: c.ui.busy.has(key), 'aria-busy': c.ui.busy.has(key) ? 'true' : null, onclick, ...extra }, label);
const errLine = (c: Ctx, key: string) => h('p', { class: 'err', role: 'alert', id: `${key}-err` }, c.ui.errors.get(key) ?? '');

function face(c: Ctx, id: string | null | undefined, cls = 'mface'): Kid {
  const p = who(c.v, id);
  return p ? creature(p.avatar, cls) : null;
}
const nameOf = (c: Ctx, id: string | null | undefined): string => (id && id === c.v.me ? 'You' : who(c.v, id)?.name ?? 'Someone');

function card(type: string, title: string | null, ...kids: Kid[]): HTMLElement {
  return h('section', { class: `mb mb-${type}`, 'data-block': type }, title ? h('h2', { class: 'mbh' }, title) : null, ...kids);
}

function say(c: Ctx, b: Extract<Block, { type: 'say' }>): HTMLElement | null {
  const text = b.text ?? c.v.step?.say;
  return text ? h('section', { class: `mb mb-say${b.big ? ' big' : ''}`, 'data-block': 'say' }, h('p', null, text)) : null;
}

function input(c: Ctx, key: string, f: Field, locked: boolean): Kid {
  const id = `${key}-${f.name}`;
  const draft = c.ui.drafts.get(id) ?? '';
  const keep = (e: Event) => c.ui.drafts.set(id, (e.target as HTMLInputElement).value);
  const common = { id, name: f.name, disabled: locked || c.ui.busy.has(key), 'aria-describedby': `${key}-err` };
  if (f.type === 'choice')
    return h('fieldset', { class: 'mchoice' }, h('legend', { class: 'lbl' }, f.label),
      ...(f.of ?? []).map((o, i) => h('label', { class: `mopt${draft === o ? ' on' : ''}` },
        h('input', { type: 'radio', ...common, id: `${id}-${i}`, value: o, checked: draft === o, onchange: (e: Event) => (keep(e), c.ui.redraw()) }), h('span', null, o))));
  if (f.type === 'people') return people(c, key, f, locked);
  if (f.type === 'money') {
    // The box reads the amount (pa12/money "## Contract"): it is sent as typed and its refusal shows under the box.
    const code = c.v.money && (!f.currency || f.currency === c.v.money.currency.code) ? c.v.money.currency : null;
    const err = c.ui.errors.get(`${key}:${f.name}`);
    return h('div', null, h('label', { class: 'lbl', for: id }, f.label),
      h('div', { class: 'mmoney' },
        h('input', { class: 'input', ...common, 'aria-describedby': `${id}-cur ${id}-err`, 'aria-invalid': err ? 'true' : null, type: 'text', inputmode: 'decimal', value: draft, autocomplete: 'off', oninput: keep }),
        h('span', { class: 'mcur', id: `${id}-cur` }, code ? code.code : f.currency ?? 'EUR')),
      h('p', { class: 'err', role: 'alert', id: `${id}-err` }, err ?? ''));
  }
  if (f.type === 'bool')
    return h('label', { class: 'mopt mbool' }, h('input', { type: 'checkbox', ...common, checked: draft === 'true', onchange: (e: Event) => c.ui.drafts.set(id, String((e.target as HTMLInputElement).checked)) }), h('span', null, f.label));
  return h('div', null, h('label', { class: 'lbl', for: id }, f.label, f.type === 'text' && f.max ? h('small', null, `up to ${f.max}`) : null),
    h('input', { class: 'input', ...common, type: f.type === 'int' ? 'number' : 'text', inputmode: f.type === 'int' ? 'numeric' : null, value: draft, maxlength: f.type === 'text' ? f.max ?? null : null, min: f.min ?? null, max: f.type === 'int' ? f.max ?? null : null, autocomplete: 'off', oninput: keep }));
}

/** A people field: one chip per player in the app, at most the field's `max` on; ids are sent, names shown. */
function people(c: Ctx, key: string, f: Field, locked: boolean): Kid {
  const id = `${key}-${f.name}`;
  const on = (c.ui.drafts.get(id) ?? '').split(',').filter(Boolean);
  const max = f.max && f.max > 0 ? f.max : Infinity;
  const full = on.length >= max;
  const err = c.ui.errors.get(`${key}:${f.name}`);
  const flip = (pid: string) => {
    const next = on.includes(pid) ? on.filter((x) => x !== pid) : max === 1 ? [pid] : [...on, pid];
    c.ui.drafts.set(id, next.join(','));
    c.ui.redraw();
  };
  return h('fieldset', { class: 'mchoice mpeople', 'aria-describedby': `${id}-err` }, h('legend', { class: 'lbl' }, f.label, max !== Infinity && max > 1 ? h('small', null, `up to ${max}`) : null),
    c.v.players.length
      ? h('div', { class: 'mchips' }, ...c.v.players.map((p, i) => {
          const picked = on.includes(p.id);
          return h('label', { class: `mopt mchip${picked ? ' on' : ''}` },
            h('input', { type: max === 1 ? 'radio' : 'checkbox', id: `${id}-${i}`, name: f.name, value: p.id, checked: picked, disabled: locked || c.ui.busy.has(key) || (!picked && full && max !== 1), onchange: () => flip(p.id) }),
            face(c, p.id), h('span', null, p.id === c.v.me ? `${p.name} (you)` : p.name));
        }))
      : h('p', { class: 'small' }, 'Nobody has joined yet.'),
    h('p', { class: 'err', role: 'alert', id: `${id}-err` }, err ?? ''));
}

/** How a row's value reads: money in the app's currency (the box's cents, only formatted). A people list isn't in a row's values here. */
function shownAs(c: Ctx, f: Field | undefined, x: Value | undefined): string {
  if (f?.type === 'money' && typeof x === 'number' && c.v.money) return fmt(x, c.v.money.currency);
  return shown(x);
}

function form(c: Ctx, b: Extract<Block, { type: 'form' }>, i: number): HTMLElement | null {
  const col = c.v.collections[b.into];
  const key = `b${i}`;
  if (c.surface === 'screen') return null;
  if (c.surface === 'remote') {
    // The host doesn't fill guests' forms: the remote shows how many came in and the lock.
    const locked = col?.locked === true;
    return card('form', b.label,
      h('p', { class: 'mcount' }, plural(col?.count ?? 0, b.noun), ' in', locked ? ' · locked' : ''),
      can(c, locked ? 'unlock' : 'lock') ? btn(c, key, locked ? 'Unlock' : 'Lock', () => void run(c, key, locked ? 'unlock' : 'lock', { collection: b.into }), 'gbtn ghost') : null,
      errLine(c, key));
  }
  const locked = !col || col.locked;
  const mine = col?.rows?.filter((r) => r.mine) ?? [];
  const submit = (e: Event) => {
    e.preventDefault();
    const vals: Record<string, Value | string[]> = {};
    for (const f of b.fields) c.ui.errors.delete(`${key}:${f.name}`);
    for (const f of b.fields) {
      const d = c.ui.drafts.get(`${key}-${f.name}`) ?? '';
      if (f.type === 'people') {
        // In the players' order, not the order they were tapped; someone who left is no longer a chip to send.
        const picked = d.split(',');
        const ids = c.v.players.map((p) => p.id).filter((id) => picked.includes(id));
        if (ids.length) vals[f.name] = ids;
      } else if (f.type === 'int') {
        if (d.trim() === '') continue;
        vals[f.name] = Number(d);
      } else if (f.type === 'bool') vals[f.name] = d === 'true';
      else if (d.trim()) vals[f.name] = d.trim();
    }
    if (!Object.keys(vals).length) {
      c.ui.errors.set(key, 'Fill in at least one box first.');
      return c.ui.redraw();
    }
    // split_add takes the cost's fields at the top, and the guest who adds a cost is the one who paid it. One client_id
    // per cost draft, kept while a send fails (the box stores it only with an added cost), so a resend after a dropped
    // connection or a second tap is the same cost to money.rs, not another one. It goes with the drafts on success.
    const cid = `${key}-client_id`;
    if (b.action === 'split_add' && !c.ui.drafts.has(cid)) c.ui.drafts.set(cid, clientId(Date.now()));
    const body = b.action === 'split_add' ? { ...vals, ...(c.v.me ? { paid_by: c.v.me } : {}), client_id: c.ui.drafts.get(cid) } : { collection: b.into, values: vals };
    void run(c, key, b.action, body, () => [...b.fields.map((f) => `${key}-${f.name}`), cid].forEach((k) => c.ui.drafts.delete(k)), (err) => {
      // The box's line names its field ("amount: ..."): it goes under that field if the field draws its own line
      // (money and people), else under the form as the box wrote it ("title: ...").
      const f = b.fields.find((x) => (x.type === 'money' || x.type === 'people') && err.startsWith(`${x.name}: `));
      if (!f) return false;
      c.ui.errors.set(`${key}:${f.name}`, err.slice(f.name.length + 2).replace(/^./, (ch) => ch.toUpperCase()));
      return true;
    });
  };
  return card('form', b.label,
    h('form', { class: 'mform', novalidate: true, onsubmit: submit },
      ...b.fields.map((f) => input(c, key, f, locked)),
      h('button', { type: 'submit', class: 'gbtn', disabled: locked || c.ui.busy.has(key), 'aria-busy': c.ui.busy.has(key) ? 'true' : null }, locked ? 'Closed for now' : b.submit)),
    mine.length ? h('p', { class: 'mdone', role: 'status' }, b.done, ' ', h('span', { class: 'soft' }, b.fields.map((f) => shownAs(c, f, mine[mine.length - 1].values[f.name])).filter(Boolean).join(' · '))) : null,
    errLine(c, key));
}

function countOnly(col: Collection | undefined, noun: [string, string]): HTMLElement {
  return h('p', { class: 'mcount' }, plural(col?.count ?? 0, noun), ' in');
}

function list(c: Ctx, b: Extract<Block, { type: 'list' }>, i: number): HTMLElement {
  const col = c.v.collections[b.from];
  const key = `b${i}`;
  const title = b.label;
  if (!col?.rows) return card('list', title, countOnly(col, b.noun));
  if (!col.rows.length) return card('list', title, h('p', { class: 'mempty muted' }, b.empty));
  const more = col.count - col.rows.length;
  return card('list', title,
    h('ul', { class: 'mlist', 'data-total': col.count, 'data-noun': b.noun.join('|') }, ...col.rows.map((r) =>
      h('li', { class: `mrow${r.mine ? ' me' : ''}` },
        face(c, r.owner),
        h('span', { class: 'mtext' }, h('b', null, shown(r.values[b.show[0]])), ...b.show.slice(1).map((s) => (r.values[s] !== undefined ? h('span', { class: 'muted' }, ' · ', shown(r.values[s])) : null))),
        r.mine && c.surface === 'phone' ? h('span', { class: 'mtag' }, 'You') : null,
        r.mine && b.take_back && c.surface === 'phone' && !col.locked ? btn(c, `${key}-${r.id}`, 'Take back', () => void run(c, `${key}-${r.id}`, 'take_back', { collection: b.from, id: r.id }), 'gbtn ghost msm', { 'aria-label': `Take back ${shown(r.values[b.show[0]])}` }) : null))),
    more > 0 ? h('p', { class: 'small mmore' }, `and ${plural(more, b.noun)} more`) : null,
    errLine(c, key));
}

/** One bar: an SVG rect whose width is this row's share of the ballots. The number beside it is the box's. */
function bar(n: number, total: number): SVGSVGElement {
  const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  s.setAttribute('viewBox', '0 0 100 6');
  s.setAttribute('preserveAspectRatio', 'none');
  s.setAttribute('class', 'mbar');
  s.setAttribute('aria-hidden', 'true');
  const r = document.createElementNS('http://www.w3.org/2000/svg', 'rect');
  r.setAttribute('width', total > 0 ? String((n / total) * 100) : '0');
  r.setAttribute('height', '6');
  r.setAttribute('rx', '3');
  s.append(r);
  return s;
}

function board(c: Ctx, b: Extract<Block, { type: 'board' }>, i: number): HTMLElement {
  const from = c.v.collections[b.from];
  const votes = c.v.collections[b.vote];
  const key = `b${i}`;
  const title = b.label;
  if (!from?.rows) return card('board', title, countOnly(from, b.noun));
  if (!from.rows.length) return card('board', title, h('p', { class: 'mempty muted' }, b.empty));
  const tally = votes?.tally;
  const total = tally ? Object.values(tally).reduce((a, n) => a + n, 0) : 0;
  const myPick = votes?.rows?.find((r) => r.mine)?.values.pick;
  const open = c.surface === 'phone' && !!votes && !votes.locked;
  return card('board', title,
    h('ul', { class: 'mboard', 'data-total': from.count, 'data-noun': b.noun.join('|'), role: open ? 'group' : null, 'aria-label': open ? (title ? `Vote: ${title}` : 'Vote') : null }, ...from.rows.map((r) => {
      const label = shown(r.values[b.show]);
      const n = tally?.[r.id];
      const picked = myPick === r.id;
      const body: Kid[] = [face(c, r.owner), h('span', { class: 'mtext' }, h('b', null, label)), tally ? h('span', { class: 'mn tab', 'aria-label': plural(n ?? 0, ['vote', 'votes']) }, String(n ?? 0)) : null];
      return h('li', { class: `mopt-row${picked ? ' on' : ''}` },
        open
          ? h('button', { type: 'button', class: 'mvote', 'aria-pressed': picked ? 'true' : 'false', disabled: c.ui.busy.has(key), onclick: () => void run(c, key, 'vote', { collection: b.vote, value: r.id }) }, ...body)
          : h('div', { class: 'mvote' }, ...body),
        tally ? bar(n ?? 0, total) : null);
    })),
    from.count > from.rows.length ? h('p', { class: 'small mmore' }, `and ${plural(from.count - from.rows.length, b.noun)} more`) : null,
    // With no tally the counts stay hidden. A phone holds only its own ballot, so it can't say how many are in.
    !tally && votes ? h('p', { class: 'small' }, votes.rows ? 'The counts are hidden for now.' : votes.count === 0 ? 'No votes yet.' : votes.count === 1 ? '1 vote in.' : `${plural(votes.count, ['vote', 'votes'])} in. The counts are hidden for now.`) : null,
    open ? h('p', { class: 'small' }, myPick ? 'Tap another one to change your vote.' : 'Tap one to vote.') : null,
    c.surface === 'phone' && votes?.locked ? h('p', { class: 'small' }, 'Voting is closed.') : null,
    errLine(c, key));
}

function timer(c: Ctx, b: Extract<Block, { type: 'timer' }>, i: number): HTMLElement {
  const t = c.v.timer;
  const key = `b${i}`;
  const left = secondsLeft(t, c.now, c.skew);
  return card('timer', null,
    h('p', { class: 'mlbl' }, b.label),
    h('p', { class: `mclock tab${t?.running ? ' run' : ''}`, role: 'timer', 'aria-live': 'off', 'data-timer': t?.running ? '1' : null }, left === null ? '--:--' : clock(left)),
    !t ? h('p', { class: 'small' }, 'No timer running.') : null,
    can(c, 'timer_start') ? btn(c, key, 'Start', () => void run(c, key, 'timer_start', {})) : null,
    can(c, 'timer_stop') ? btn(c, key, 'Stop', () => void run(c, key, 'timer_stop', {}), 'gbtn ghost') : null,
    errLine(c, key));
}

function scores(c: Ctx, b: Extract<Block, { type: 'scores' }>): HTMLElement {
  const s = c.v.scores;
  if (!s?.length) return card('scores', 'Scores', h('p', { class: 'mempty muted' }, 'No points yet.'));
  return card('scores', 'Scores',
    h('ol', { class: 'mscores' }, ...s.slice(0, b.top).map((r, i) =>
      h('li', { class: r.player === c.v.me ? 'me' : null }, h('span', { class: 'mrank tab' }, String(r.rank ?? i + 1)), face(c, r.player), h('span', { class: 'mtext' }, nameOf(c, r.player)), h('b', { class: 'tab' }, r.points.toLocaleString(undefined))))));
}

function turn(c: Ctx, i: number): HTMLElement {
  const t = c.v.turn;
  const key = `b${i}`;
  const mine = !!t && t.player === c.v.me && c.surface === 'phone';
  return card('turn', null,
    t ? h('div', { class: `mturn${mine ? ' me' : ''}` }, face(c, t.player, 'mface lg'), h('p', { class: 'mbig' }, mine ? 'Your turn' : `${who(c.v, t.player)?.name ?? 'Someone'}'s turn`)) : h('p', { class: 'muted' }, 'Turns start soon.'),
    t?.next ? h('p', { class: 'small' }, 'Then ', nameOf(c, t.next)) : null,
    can(c, 'turn_next') ? btn(c, `${key}n`, 'Next turn', () => void run(c, `${key}n`, 'turn_next', {})) : null,
    can(c, 'turn_skip') ? btn(c, `${key}s`, 'Skip', () => void run(c, `${key}s`, 'turn_skip', {}), 'gbtn ghost') : null,
    errLine(c, `${key}n`),
    errLine(c, `${key}s`));
}

function reveal(c: Ctx, b: Extract<Block, { type: 'reveal' }>, i: number): HTMLElement {
  const items = c.v.revealed[b.secret];
  const key = `b${i}`;
  return card('reveal', b.label,
    items ? h('ol', { class: 'mreveal' }, ...items.map((x) => h('li', null, shown(x[b.show])))) : h('p', { class: 'mhidden muted' }, b.hidden ?? (c.surface === 'remote' ? 'Hidden until you press Reveal.' : 'Revealed at the end.')),
    !items && can(c, 'reveal') ? btn(c, key, 'Reveal', () => void run(c, key, 'reveal', {})) : null,
    errLine(c, key));
}

/** "gets back" / "owes" / "is square" by the sign of the box's net; the amount is its own text. */
const netWord = (net: number, you: boolean): string => (net > 0 ? (you ? 'get back' : 'gets back') : net < 0 ? (you ? 'owe' : 'owes') : you ? 'are square' : 'is square');

/**
 * pa12-money: `view.money` (contract pa12/money/impl.md and pa12/money-undo/impl.md). Total and balances everywhere; on
 * the phone and the remote also who pays whom and the newest payments. Mark paid shows only on a guest's own lines (they
 * pay), Undo exactly where `mine`. The big screen gets no buttons. Every amount is the box's own text.
 */
function money(c: Ctx, b: Extract<Block, { type: 'money' }>, i: number): HTMLElement {
  const m = c.v.money;
  const key = `b${i}`;
  if (!m) return card('money', b.label, h('p', { class: 'mempty muted' }, 'Nothing to count yet.'));
  const screen = c.surface === 'screen';
  const total = h('div', { class: 'mtotal' }, h('p', { class: 'mlbl', id: `${key}-tl` }, 'Total spent'), h('p', { class: 'mbig tab', 'aria-describedby': `${key}-tl` }, m.total_text));
  const balances = m.balances.length
    ? h('ul', { class: 'mlist mbal', 'aria-label': 'Balances' }, ...m.balances.map((x) =>
        h('li', { class: `mrow${x.id === c.v.me ? ' me' : ''}` },
          face(c, x.id),
          h('span', { class: 'mtext' }, x.id === c.v.me ? 'You' : x.name, h('span', { class: 'muted' }, ' ', netWord(x.net, x.id === c.v.me))),
                    // The word says owes or gets back, so the amount has no sign ("You owe €15.00", as the Split kit writes it).
          x.net !== 0 ? h('b', { class: `tab mnet${x.net > 0 ? ' gets' : ''}` }, fmt(Math.abs(x.net), m.currency)) : null)))
    : null;
  if (m.total === 0 && !m.payments.length) return card('money', b.label, total, h('p', { class: 'mempty muted' }, screen ? 'No costs yet.' : 'No costs yet. Add one and the balances show here.'));
  if (screen) return card('money', b.label, total, balances);
  // Mark paid and Undo are replaced once they work, so focus goes to the "Who pays whom" heading (the redraw keeps it by id).
  const head = `${key}-pw`;
  const toHead = () => document.getElementById(head)?.focus();
  const lines = m.settle.length
    ? h('ul', { class: 'mlist msettle', 'aria-label': 'Who pays whom' }, ...m.settle.map((l) => {
        const k = `${key}-s-${l.from}-${l.to}`;
        const mine = c.surface === 'phone' && l.from === c.v.me;
        return h('li', { class: `mrow${mine ? ' me' : ''}` },
          face(c, l.from),
          h('span', { class: 'mtext' }, l.from === c.v.me ? 'You pay ' : `${l.from_name} pays `, l.to === c.v.me ? 'you' : l.to_name),
          h('b', { class: 'tab' }, l.text),
          mine ? btn(c, k, 'Mark paid', () => void run(c, k, 'settle', { from: l.from, to: l.to, cents: l.cents }, toHead), 'gbtn ghost msm', { 'aria-label': `Mark paid: you paid ${l.to_name} ${l.text}`, 'aria-describedby': `${k}-err` }) : null,
          c.ui.errors.has(k) ? errLine(c, k) : null);
      }))
    : h('p', { class: 'mdone' }, 'Everyone is square.');
  const shares = myShares(c, m);
  const paid = m.payments.length
    ? h('div', { class: 'mpaid' }, h('h3', { class: 'mlbl' }, 'Marked paid'),
        h('ul', { class: 'mlist' }, ...[...m.payments].reverse().map((p) => {
          const k = `${key}-p-${p.id}`;
          const by = p.by && p.by !== p.from ? (p.by === 'host' ? (c.surface === 'remote' ? 'you' : 'the host') : nameOf(c, p.by)) : null;
          return h('li', { class: 'mrow' },
            face(c, p.from),
            h('span', { class: 'mtext' }, `${nameOf(c, p.from)} paid ${p.to === c.v.me ? 'you' : nameOf(c, p.to)}`, by ? h('span', { class: 'muted' }, ` · marked by ${by === 'You' ? 'you' : by}`) : null),
            h('b', { class: 'tab' }, p.text),
            p.mine && !screen ? btn(c, k, 'Undo', () => void run(c, k, 'undo_paid', { payment_id: p.id }, toHead), 'gbtn ghost msm', { 'aria-label': `Undo: ${nameOf(c, p.from)} paid ${nameOf(c, p.to)} ${p.text}`, 'aria-describedby': `${k}-err` }) : null,
            c.ui.errors.has(k) ? errLine(c, k) : null);
        })),
        m.payments_count > m.payments.length ? h('p', { class: 'small mmore' }, `and ${plural(m.payments_count - m.payments.length, ['payment', 'payments'])} more`) : null)
    : null;
  return card('money', b.label, total, balances, h('h3', { class: 'mlbl', id: head, tabindex: -1 }, 'Who pays whom'), lines, shares, paid);
}

/** A guest's own share of each of the newest costs (`my_shares`), next to the cost it belongs to. */
function myShares(c: Ctx, m: MoneyView): HTMLElement | null {
  const ids = m.my_shares ? Object.keys(m.my_shares) : [];
  if (!ids.length || c.surface !== 'phone') return null;
  const rows = Object.values(c.v.collections).flatMap((col) => col.rows ?? []).filter((r) => ids.includes(r.id));
  if (!rows.length) return null;
  return h('div', { class: 'mshares' }, h('h3', { class: 'mlbl' }, 'Your shares'),
    h('ul', { class: 'mlist' }, ...rows.slice().reverse().map((r) =>
      h('li', { class: 'mrow' },
        h('span', { class: 'mtext' }, typeof r.values.what === 'string' ? r.values.what : 'A cost', typeof r.values.amount === 'number' ? h('span', { class: 'muted' }, ' · ', fmt(r.values.amount, m.currency)) : null),
        h('b', { class: 'tab' }, fmt(m.my_shares![r.id], m.currency))))));
}

/** Every block of this surface, in the spec's order. A block that has nothing to say on this surface is left out. */
/**
 * The big screen can't scroll, so a list or board draws only the rows that fit, in the box's order, and then says how
 * many more there are ("and 9 books more"): the box's count less the rows on screen. Runs after the page is drawn,
 * since only the browser knows how tall a row is; a drawn row is never cut in half.
 */
export function fitRows(root: HTMLElement): void {
  const pad = window.innerWidth * 0.02;
  const limit = window.innerHeight - pad;
  root.querySelectorAll<HTMLUListElement>('ul[data-total]').forEach((ul) => {
    const card = ul.closest<HTMLElement>('.mb');
    if (!card || card.getBoundingClientRect().bottom <= limit) return;
    const total = Number(ul.dataset.total);
    const [one, many] = (ul.dataset.noun ?? '|').split('|');
    let line = card.querySelector<HTMLElement>('.mmore');
    if (!line) {
      line = h('p', { class: 'small mmore' });
      ul.after(line);
    }
    const say = () => (line!.textContent = `and ${plural(total - ul.children.length, [one, many])} more`);
    say();
    while (ul.children.length > 1 && card.getBoundingClientRect().bottom > limit) {
      ul.lastElementChild!.remove();
      say();
    }
  });
}

export function drawBlocks(c: Ctx): HTMLElement[] {
  const out: HTMLElement[] = [];
  c.v.blocks.forEach((b, i) => {
    const el =
      b.type === 'say' ? say(c, b)
      : b.type === 'form' ? form(c, b, i)
      : b.type === 'list' ? list(c, b, i)
      : b.type === 'board' ? board(c, b, i)
      : b.type === 'timer' ? timer(c, b, i)
      : b.type === 'scores' ? scores(c, b)
      : b.type === 'turn' ? turn(c, i)
      : b.type === 'money' ? money(c, b, i)
      : reveal(c, b, i);
    if (el) out.push(el);
  });
  return out;
}

/** The remote's step bar: where the host is in `steps[]`, the step's line, and Next step when the box allows it. */
export function stepBar(c: Ctx): HTMLElement | null {
  const s = c.v.step;
  if (!s) return null;
  return h('section', { class: 'mb mstep', 'data-block': 'step' },
    h('p', { class: 'small' }, `Step ${s.index + 1} of ${s.of}`),
    s.say ? h('p', { class: 'mbig' }, s.say) : null,
    can(c, 'step') ? btn(c, 'step', 'Next step', () => void run(c, 'step', 'step', {})) : null,
    errLine(c, 'step'));
}

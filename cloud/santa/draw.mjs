// The Secret Santa draw, ported from src/pocket/toolkit.rs draw_loop: one loop through everyone (giver k buys for k+1),
// nobody draws themselves, kept-apart pairs never meet in either direction. Random numbers come from
// crypto.getRandomValues. The search is capped lower than kwant's 2,000,000 steps to stay inside a Worker's CPU budget.

export const MIN_PEOPLE = 3;
const SHUFFLES = 2000;
export const SEARCH_STEPS = 200_000;

/** A uniform integer in [0, n) without modulo bias. */
export function below(n) {
  if (n <= 1) return 0;
  const lim = Math.floor(0x1_0000_0000 / n) * n;
  const buf = new Uint32Array(1);
  for (;;) {
    crypto.getRandomValues(buf);
    if (buf[0] < lim) return buf[0] % n;
  }
}

export function shuffle(a) {
  for (let i = a.length - 1; i > 0; i--) {
    const j = below(i + 1);
    [a[i], a[j]] = [a[j], a[i]];
  }
  return a;
}

/**
 * `apart(i, j)` says i and j are kept apart. Returns {ok: true, order} or {ok: false, code: 'too_few' | 'no_one_left' |
 * 'no_loop', who}, where `who` is the index left with no one to buy for (no_one_left only).
 */
export function drawLoop(n, apart, steps = SEARCH_STEPS) {
  if (n < MIN_PEOPLE) return { ok: false, code: 'too_few' };
  const ok = (a, b) => a !== b && !apart(a, b) && !apart(b, a);
  for (let i = 0; i < n; i++) {
    let c = 0;
    for (let j = 0; j < n; j++) if (ok(i, j)) c++;
    if (c < 2) return { ok: false, code: 'no_one_left', who: i };
  }
  const order = Array.from({ length: n }, (_, i) => i);
  for (let t = 0; t < SHUFFLES; t++) {
    shuffle(order);
    let fits = true;
    for (let k = 0; k < n && fits; k++) fits = ok(order[k], order[(k + 1) % n]);
    if (fits) return { ok: true, order };
  }
  // Tight rules: a randomised depth-first search finds a loop or shows there is none (within the step cap).
  const start = below(n);
  const path = [start];
  const used = new Array(n).fill(false);
  used[start] = true;
  const budget = { steps };
  const extend = () => {
    const last = path[path.length - 1];
    if (path.length === n) return ok(last, path[0]);
    if (budget.steps === 0) return false;
    budget.steps--;
    const next = shuffle([...Array(n).keys()].filter((j) => !used[j] && ok(last, j)));
    for (const j of next) {
      used[j] = true;
      path.push(j);
      if (extend()) return true;
      path.pop();
      used[j] = false;
    }
    return false;
  };
  if (extend()) return { ok: true, order: path };
  return { ok: false, code: 'no_loop' };
}

/** The draw over people (objects with name_key) and kept-apart name pairs ([a, b] keys). */
export function drawPeople(people, pairs) {
  const keys = people.map((p) => p.name_key);
  const apart = (i, j) => pairs.some(([a, b]) => (keys[i] === a && keys[j] === b) || (keys[i] === b && keys[j] === a));
  return drawLoop(people.length, apart);
}

export function blockMessage(res, people) {
  if (res.code === 'too_few') return `Santa needs at least ${MIN_PEOPLE} people to draw names.`;
  if (res.code === 'no_one_left')
    return `The kept-apart pairs leave ${people[res.who]?.name ?? 'someone'} with no one to buy for. Remove a pair or wait for more people.`;
  return 'The kept-apart pairs leave no way to draw names. Remove a pair or wait for more people.';
}

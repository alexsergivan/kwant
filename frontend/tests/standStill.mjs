// Measuring a page right after its window or text size changed: a fixed number of frames is sometimes too few. With
// reduced motion look.css gives everything a 0.01ms transition, so a new size is drawn at the old one first, and one
// transition can start the next.

/** Runs `read` in the page on every frame until the window has the width it was asked for, no CSS transition runs and
 *  `read` gave the same `frames` more times in a row; then returns that. Fails after `limit` ms, saying what moved.
 *  `read` runs inside the page: it can't use anything from its own file. */
export function standStill(page, read, { frames = 1, limit = 10000 } = {}) {
  const asked = page.viewportSize().width;
  return page.evaluate(`(${inPage})(${read}, ${JSON.stringify({ asked, frames, limit })})`);
}

async function inPage(read, { asked, frames, limit }) {
  let before, last, running = [], same = 0;
  for (const until = performance.now() + limit; performance.now() < until; ) {
    await Promise.race([new Promise((r) => requestAnimationFrame(r)), new Promise((r) => setTimeout(r, limit))]);
    const now = read();
    [before, last] = [last, JSON.stringify(now)];
    running = document.getAnimations().filter((a) => a instanceof CSSTransition).map((a) => a.transitionProperty);
    same = last === before && innerWidth === asked && !running.length ? same + 1 : 0;
    if (same >= frames) return now;
  }
  throw new Error(`the page never stood still in ${limit} ms: asked for ${asked} px, the window has ${innerWidth} px; transitions running: ${[...new Set(running)].join(', ') || 'none'}; the last two reads:\n${before}\n${last}`);
}

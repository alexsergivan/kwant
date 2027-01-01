/** One finger on a page with touch. Every touch carries its own time, so a slow slide and a flick are the same on a slow
 *  computer. `slide(from, down, ms)` moves it in `steps` and leaves it on the glass. */
export async function finger(page) {
  const cdp = await page.context().newCDPSession(page);
  let now = Date.now() / 1000, x, y;
  const send = (type, points, ms = 0) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: points, timestamp: (now += ms / 1000) });
  /** On from where it is. */
  async function move(down, ms = 800, steps = 8) {
    const from = y;
    for (let i = 1; i <= steps; i++) await send('touchMove', [{ x, y: (y = from + (down * i) / steps), id: 1 }], ms / steps);
  }
  return {
    move,
    async slide(from, down, ms, steps) {
      [x, y] = from;
      await send('touchStart', [{ x, y, id: 1 }]);
      await move(down, ms, steps);
    },
    /** `held`: how long it stays where it is before it leaves. */
    lift: (held = 300) => send('touchEnd', [], held),
    second: () => send('touchStart', [{ x, y, id: 1 }, { x: 200, y: 600, id: 2 }], 20),
    taken: () => send('touchCancel', [], 20),
  };
}

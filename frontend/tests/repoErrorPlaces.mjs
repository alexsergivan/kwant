// The errors around "Repo to watch" and how to get to them on focusRingsPage's screens. Used by repoErrorReadsInLight.test.mjs.
const press = async (page, at) => { await page.locator(at).first().focus(); await page.keyboard.press('Enter'); };
const refuse = async (page) => { await press(page, '[aria-label="Stop watching ann/docs"]'); await page.locator('.kw-dv-repo-err').waitFor(); };

export const FORM = { name: 'the field, while the text is no repo', view: 'repo', at: '.kw-dv-repo-form-err', field: '[data-dv-link-form] input', says: /find that repo/,
  go: async (page) => { await press(page, 'button'); await page.locator('[data-dv-link-form] input').fill('no repo'); } };
export const LINE = { name: "one repo that couldn't be removed", view: 'repo-kept', at: '.kw-dv-repo-err', says: /remove the repo/, go: refuse };
export const LIST = { name: "a repo in the list that couldn't be removed", view: 'repos-kept', at: '.kw-dv-repos .kw-dv-repo-err', says: /remove the repo/, go: refuse };
export const NEW_SPACE = { view: 'space', field: '#space-name', go: async (page) => { await page.locator('#space-name').focus(); await page.keyboard.press('Tab'); } };
export const BOT_NAME = { view: 'rename', field: '[data-bot] input', go: async (page) => { await press(page, '[data-bot] button'); await page.locator('[data-bot] input').fill('no spaces!'); } };

export const setTheme = (page, theme) => page.evaluate((theme) => { document.documentElement.dataset.theme = theme; }, theme);

/** The words, their colour, the colour most of their box is painted in, and the contrast between the two. */
export async function errorText(page, at) {
  const e = page.locator(at).first();
  const png = (await e.screenshot()).toString('base64');
  return e.evaluate(async (e, png) => {
    const img = new Image(); img.src = `data:image/png;base64,${png}`; await img.decode();
    const c = Object.assign(document.createElement('canvas'), { width: img.width, height: img.height }).getContext('2d'); c.drawImage(img, 0, 0);
    const { data } = c.getImageData(0, 0, img.width, img.height), count = new Map();
    for (let i = 0; i < data.length; i += 4) { const k = `${data[i]} ${data[i + 1]} ${data[i + 2]}`; count.set(k, (count.get(k) ?? 0) + 1); }
    const behind = [...count].sort((a, b) => b[1] - a[1])[0][0], color = getComputedStyle(e).color;
    for (let p = e; p; p = p.parentElement) if (getComputedStyle(p).opacity !== '1') throw new Error('see-through: measure the pixels instead');
    if (!/^rgb\(/.test(color)) throw new Error(`see-through text: ${color}`);
    const lin = (v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
    const light = (s) => { const [r, g, b] = s.match(/\d+/g).map(Number); return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b) + 0.05; };
    const [x, y] = [light(color), light(behind)];
    return { words: e.textContent.trim(), color, behind, ratio: Math.max(x, y) / Math.min(x, y) };
  }, png);
}

// Every kind of field that shows kwant's ring while there is a mistake in it, on focusRingsPage's screens, and how to make
// the mistake. The field has the focus afterwards. Used by fieldsWithAMistake.test.mjs.
const type = (at, text) => async (page) => { await page.locator(at).first().focus(); await page.keyboard.press('ControlOrMeta+a'); if (text) await page.locator(at).first().fill(text); else await page.keyboard.press('Delete'); };
const press = async (page, at) => { await page.locator(at).first().focus(); await page.keyboard.press('Enter'); };
const back = (at) => async (page) => { await page.locator(at).first().focus(); };
const named = (name) => `button:text-is("${name}")`;

export const PLACES = [
  { place: "a space's name in its settings", view: 'space-settings', at: '#space-rename', go: type('#space-rename', '') },
  { place: 'the phone webhook', view: 'app-settings', at: '#notify-webhook', go: type('#notify-webhook', 'no address') },
  { place: 'a limit for bots on their own', view: 'app-settings', at: '#limit-max_turns_per_agent', go: type('#limit-max_turns_per_agent', '999999') },
  { place: 'your own token limit for hand-offs', view: 'app-settings', at: '[aria-label="Hand-offs per request, custom amount"]', go: type('[aria-label="Hand-offs per request, custom amount"]', 'many') },
  { place: 'the daily spending stop', view: 'app-settings', at: '#spend-stop-tokens', go: type('#spend-stop-tokens', 'many') },
  { place: 'the name of a coding agent', view: 'app-settings', at: '[data-agent-new] input', go: async (page) => { await page.locator('[data-for-developers] > summary').click(); await press(page, '[data-agent-add]'); await page.locator('[data-agent-new] input').first().focus(); await page.keyboard.press('Tab'); await back('[data-agent-new] input')(page); } },
  { place: "a goal's name", view: 'goal', at: '[data-goal-form] input', go: (page) => press(page, named('Create goal')) },
  { place: 'the sentence a goal starts from', view: 'describe', at: '[data-goal-describe] textarea', go: (page) => press(page, named('Draft checks')) },
  { place: 'a scenario to compare', view: 'parallel', at: 'form [aria-invalid="true"]', go: async (page) => { await press(page, named('New scenario')); await press(page, 'form [type="submit"]'); await back('form [aria-invalid="true"]')(page); } },
  { place: "Composio's key", view: 'connect', at: 'input[aria-invalid="true"]', go: back('input[aria-invalid="true"]') },
  { place: "a bot's monthly budget", view: 'budget', at: '#bot-budget-tokens', go: type('#bot-budget-tokens', 'many') },
  { place: 'instructions that are too long', view: 'instructions', at: 'textarea', go: type('textarea', 'a'.repeat(4001)) },
  { place: 'the link to a GitHub repo', view: 'import', at: '[role="dialog"] input', go: async (page) => { await press(page, 'button:has-text("GitHub link")'); await page.locator('[role="dialog"] input').fill('https://example.com/x'); await page.keyboard.press('Enter'); await back('[role="dialog"] input')(page); } },
  { place: "Telegram's bot token", view: 'telegram', at: '[data-tg-token]', go: back('[data-tg-token]') },
];

export const setTheme = (page, theme) => page.evaluate((theme) => { document.documentElement.dataset.theme = theme; }, theme);

/** In the page: which border in kwant's error colour a field or the nearest box around it has, and how solid it is. */
export function redBorder(at) {
  const bad = getComputedStyle(document.documentElement).getPropertyValue('--kw-bad-rgb').trim();
  for (let e = document.querySelector(at), i = 0; e && i < 3; e = e.parentElement, i++) {
    const s = getComputedStyle(e), [r, g, b, a = '1'] = s.borderTopColor.match(/[\d.]+/g);
    if (s.borderTopWidth !== '0px' && s.borderTopStyle !== 'none' && `${r} ${g} ${b}` === bad) return Number(a);
  }
  return null;
}

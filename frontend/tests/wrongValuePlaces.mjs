// The fields that say with their border too that what is typed or picked is wrong, on focusRingsPage's screens. `wrong`
// makes the mistake, `failed` a good value that couldn't be sent or saved: only the words then. The field has the focus
// afterwards. `box`: the box around the field has the border. `own`: the field has a ring of its own, as without a mistake.
// `offset`: how far kwant's ring is from the border.
const press = async (page, at) => { await page.locator(at).first().focus(); await page.keyboard.press('Enter'); };
const fill = async (page, at, text) => { await page.locator(at).first().fill(text); await page.locator(at).first().focus(); };
const send = async (page, at, text) => { await fill(page, at, text); await page.keyboard.press('Enter'); };
export const answer = (page, path, how) => page.route(path, (route) => (route.request().method() === 'GET' ? route.fallback() : how ? route.fulfill({ contentType: 'application/json', ...how, body: typeof how.body === 'string' ? how.body : JSON.stringify(how.body) }) : route.abort()));

const KEY = '[data-composio-key-field] input', LINK = '[data-composio-link-form] input[type="url"]', NAME = '[data-add] input', JAR = '[data-jar-quick-input]', FLOOR = '[data-floor-command] input', NOTE = '[data-note-editor] textarea', TOOL = '[data-note-editor] input';
const openLink = (page) => press(page, '[data-composio-link-toggle]');
const openTrip = (page) => press(page, 'button:text-is("People")');
const openJar = (page) => press(page, '[data-jar-add]');
const openFloor = (page) => press(page, '[data-floor-main]');
const openBranch = async (page) => { await press(page, '[data-wt-new]'); await press(page, '[data-wt-mode="existing"]'); };
const MOVE = '#move-link', CAL = '[data-life-row="calendar"] input', AMOUNT = '[aria-label="Amounts 2"]', NEWNAME = '[data-wt-branch-input]';
const openNew = async (page) => { await press(page, '[data-wt-new]'); await page.locator('[data-wt-for]').selectOption(''); await fill(page, NEWNAME, 'ann/prices'); };
/** Creating the worktree, with this answer. */
const create = async (page, code) => { await answer(page, '**/api/spaces/sp1/dev/worktrees', { status: 404, body: { error: 'no', code } }); await page.locator(NEWNAME).focus(); await page.keyboard.press('Enter'); };
const wrongBase = async (page) => { await create(page, 'unknown_base'); await page.locator('[data-wt-base][aria-invalid="true"]').waitFor(); await page.locator('[data-wt-base]').focus(); };
const openJira = (page) => press(page, 'button:text-is("Connect Jira")');
const wrongKey = async (page) => { await answer(page, '**/api/connections/composio', { status: 409, body: { error: 'Composio didn’t accept this key.' } }); await send(page, KEY, 'ck_bad'); };
const saveNote = async (page) => { await page.locator('[data-note-editor] button:text-is("Save")').click(); };

// a-failure-is-no-mistake: red only when the server says the value is wrong. Its real answers, from src/.
const SHEETKEY = '[data-sheet-step="1"] input', REPO = '[data-dv-link-form] input', CODE = '[data-claude-paste] input', OWN = '#pocket-telegram-bot', TGTOKEN = '[data-tg-token]', TGURL = 'input[type="url"]', REPLY = '[data-desk-reply]', TOOLKEY = 'form input[type="password"]';
const openRepo = (page) => press(page, '[data-dv-norepo-action]'), openOwn = (page) => page.locator('summary').click();
const openClaude = async (page) => { await page.evaluate(() => { window.open = () => null; }); await press(page, '[data-open-claude]'); await page.locator('[data-open-claude]:has-text("Open again")').waitFor(); };
const to = { key: '**/api/connections/composio', repo: '**/api/spaces/spc/dev_mode', code: '**/login/L1/code', own: '**/api/settings', tg: '**/api/connections/telegram/token', reply: '**/api/pockets/seaview/action', tool: '**/api/mcp/suggestions/s1/install' };
const ADDED = { status: 409, body: { error: 'Composio is already added. Replace its key on the Composio tile instead.', action: 'replace_key' } };
const openFind = async (page) => { await page.locator('[data-find-input]').focus(); await page.keyboard.press('Enter'); await page.locator(KEY).waitFor(); };
const sendKey = async (page) => { await fill(page, SHEETKEY, 'ck_abc'); await press(page, '[data-sheet-add-key]'); };
const sendTool = async (page) => { await fill(page, 'form input[type="text"]', 'ann'); await send(page, TOOLKEY, 'key'); };
/** Sends the value, gets this answer, and goes back into the field. */
const refuse = (path, at, how, go) => async (page) => { await answer(page, path, how); await go(page); await page.locator(`${at}[aria-invalid="true"]`).first().waitFor(); await page.locator(at).first().focus(); };
const sendToken = (page) => send(page, TGTOKEN, '123456:FAKE-token-for-tests-only');

/** The six ways sending can fail that say nothing about the value. */
export const WAYS = { 'no connection': null, 403: { status: 403, body: { error: 'forbidden', code: 'forbidden' } }, 429: { status: 429, body: { error: 'Slow down.' } }, 500: { status: 500, body: { error: 'boom' } }, '502 with a web page': { status: 502, contentType: 'text/html', body: '<html>bad gateway</html>' }, 503: { status: 503, body: { error: 'busy', code: 'busy' } } };
/** A good value in each of the seven, and how it's sent. `more`: the server's own answers about something else. `never`: words that would blame the value. */
export const SENT = [
  { place: "Composio's key when you connect an app", view: 'connect-key', at: SHEETKEY, path: to.key, go: sendKey, more: { 'already added': ADDED, 'Composio is down': { status: 502, body: { error: "Composio couldn't be reached; try again in a minute.", action: 'try_again' } } }, never: /accept this key/ },
  { place: 'the Composio key in its own place', view: 'composio-link', at: KEY, path: to.key, go: (page) => send(page, KEY, 'ck_abc'), more: { 'already added': ADDED }, never: /Open your API keys/ },
  { place: 'the Composio key in Find a tool', view: 'find-key', at: KEY, open: openFind, path: to.key, go: (page) => send(page, KEY, 'ck_abc'), more: { 'already added': ADDED }, never: /Open your API keys/ },
  { place: '"Repo to watch"', view: 'repo-team', at: REPO, open: openRepo, path: to.repo, go: (page) => send(page, REPO, 'ann/site'), more: { 'GitHub is down': { status: 502, body: { error: 'GitHub didn’t answer.', code: 'github' } }, 'too many repos': { status: 409, body: { error: 'Dev mode watches at most 10 repos in a space', code: 'too_many' } } }, never: /find that repo/ },
  { place: "Claude's sign-in code", view: 'claude-code', at: CODE, open: openClaude, path: to.code, go: (page) => send(page, CODE, 'good-code'), more: { 'already sent': { status: 400, body: { error: 'a code was already sent' } }, 'the sign-in is gone': { status: 404, body: { error: 'no such sign-in' } } }, never: /code didn’t work/ },
  { place: 'your own Telegram bot', view: 'own-bot', at: OWN, open: openOwn, path: to.own, go: (page) => send(page, OWN, 'yourshop_bot') },
  { place: "Telegram's bot token", view: 'telegram-check', at: TGTOKEN, path: to.tg, go: sendToken, more: { 'the vault is locked': { status: 423, body: { error: { code: 'vault_locked', message: 'Unlock your saved passwords first, then try again.' } } } }, never: /didn.t accept/ },
  { place: 'the reply to a guest', view: 'desk-reply', at: REPLY, path: to.reply, go: (page) => send(page, REPLY, 'On my way') },
  { place: "a suggested tool's fields", view: 'tool', at: 'form input', path: to.tool, go: sendTool, more: { "the tool's server is down": { status: 422, body: { error: "The server didn't start: timed out" } } }, never: /turned down the key/ },
];

/** The tool's own server said this: kwant passes it on after "The server didn't start: ". */
const started = (error) => ({ status: 422, body: { error: `The server didn't start: ${error}` } });
/** suggested-tool-says-what-failed: what went wrong, and the words after "It didn’t install.". */
export const TOOL_SAYS = [
  { what: 'no connection', how: null, says: 'Couldn’t reach the server. Check your connection and try again.' },
  { what: "the tool's server turned the key down", how: started('HTTP 401 Unauthorized'), says: 'The server turned down the key. Check it and try again.' },
  { what: "the tool didn't start", how: started('timed out'), says: "The server didn't start: timed out. Check what you typed and try again." },
  { what: 'kwant names a field', how: { status: 400, body: { error: 'X-Shop must be one line of at most 8192 characters' } }, says: 'X-Shop must be one line of at most 8192 characters. Check what you typed and try again.' },
  { what: 'anything else', how: { status: 500, body: { error: "The tool couldn't be saved." } }, says: "The tool couldn't be saved. You can try again." },
];
/** suggested-tool-reasons-in-kwants-words: the server says another try can't help. */
export const TOOL_FINAL = [
  { what: 'its saved steps have a fault', status: 400, error: "This tool can't be set up: invalid header name 'x y'." },
  { what: "its saved steps can't be read", status: 500, error: 'The saved steps for installing this tool can\'t be read. Press "Not now", then ask the bot to suggest it again.' },
];
export const NOTNOW = 'form button[type="button"]';
const TGERR = (code) => ({ status: 400, body: { error: { code, message: 'no' } } });
const readyTool = async (page) => { await fill(page, 'form input[type="text"]', 'ann'); await fill(page, TOOLKEY, 'key'); };
const readyToken = (page) => fill(page, TGTOKEN, '123456:FAKE-token-for-tests-only');
const CLOSE = 'button[aria-label="Close"]', TRY = 'form [type="submit"]';
/** Composio is added, then the bots' own tools can't be read. */
const readyGive = async (page) => { await answer(page, to.key, { status: 200, body: { connection_id: 'mcp:cmp1' } }); await fill(page, SHEETKEY, 'ck_abc'); };
/** Where the focus belongs after a failed send. `ready`: fills it in. `press`: what sends it. `away`: somewhere else to go meanwhile. */
export const BACK = [
  { place: "Composio's key, from \"Add key\"", view: 'connect-key', path: to.key, how: null, ready: (page) => fill(page, SHEETKEY, 'ck_abc'), press: '[data-sheet-add-key]', to: SHEETKEY, away: CLOSE },
  { place: "Composio's key, from the button at the bottom", view: 'connect-key', path: to.key, how: { status: 409, body: { error: "Composio didn't accept this key.", action: 'replace_key' } }, ready: (page) => fill(page, SHEETKEY, 'ck_abc'), press: '[data-sheet-submit]', to: SHEETKEY, away: CLOSE },
  { place: "Telegram's token", view: 'telegram-check', path: to.tg, how: TGERR('token_rejected'), ready: readyToken, press: '[data-tg-sheet] [type="submit"]', field: TGTOKEN, to: TGTOKEN, away: CLOSE },
  { place: "Telegram's web address without https", view: 'telegram-check', path: to.tg, how: TGERR('app_url_not_https'), ready: async (page) => { await fill(page, TGURL, 'http://kwant.example.com'); await readyToken(page); }, press: '[data-tg-sheet] [type="submit"]', field: TGTOKEN, to: TGURL, away: CLOSE },
  { place: 'giving Composio to the bots: the button at the bottom', view: 'connect-key', path: '**/api/kwants/k1/mcp-servers', how: { status: 500, body: { error: 'boom' } }, ready: readyGive, press: '[data-sheet-submit]', to: '[data-sheet-submit]', away: CLOSE },
  { place: '"Not now" for a suggested tool', view: 'tool', path: '**/api/mcp/suggestions/s1/dismiss', how: { status: 500, body: { error: 'boom' } }, ready: async () => {}, press: NOTNOW, to: NOTNOW },
  { place: 'a suggested tool with a refused key: the key', view: 'tool', path: to.tool, how: started('HTTP 401 Unauthorized'), ready: readyTool, press: TRY, field: 'form input[type="text"]', to: TOOLKEY },
  { place: 'a suggested tool without a connection: "Try again"', view: 'tool', path: to.tool, how: null, ready: readyTool, press: TRY, field: TOOLKEY, to: TRY },
];

export const WRONG = [
  { place: "Composio's link", view: 'composio-link', at: LINK, open: openLink, wrong: (page) => send(page, LINK, 'https://example.com/mcp'),
    failed: (page) => send(page, LINK, 'https://backend.composio.dev/v3/mcp/x'), says: 'Something went wrong.' },
  { place: 'the repo of Dev mode', view: 'dev-repo', at: '#dv-set-repo', wrong: (page) => fill(page, '#dv-set-repo', 'no repo') },
  { place: 'the repo of the Dev mode setup', view: 'dev-setup', at: '#dv-repo', box: true, wrong: (page) => fill(page, '#dv-repo', 'no repo') },
  { place: "a task's token limit", view: 'limit', at: '[data-limit-editor] input', open: (page) => press(page, '[data-limit-custom]'), wrong: (page) => fill(page, '[data-limit-editor] input', 'many') },
  { place: 'a name for the trip', view: 'trip', at: NAME, open: openTrip, wrong: (page) => press(page, NAME),
    refused: async (page) => { await answer(page, '**/action', { status: 409, body: { error: 'name_taken', message: 'Kai is already on the trip.' } }); await send(page, NAME, 'Kai'); await page.locator('[role="alert"]:has-text("already on the trip")').waitFor(); await page.locator(NAME).focus(); },
    failed: async (page) => { await answer(page, '**/action'); await send(page, NAME, 'Mia'); }, says: 'Your box didn’t answer. Check the connection and try again.' },
  { place: 'a branch from the list', view: 'branches', at: 'select[data-wt-pick]', own: true, open: openBranch, wrong: async (page) => { await page.locator('select[data-wt-pick]').selectOption('lin/worktree-routes'); await page.locator('select[data-wt-pick]').focus(); } },
  { place: "a branch's name", view: 'branch', at: 'input[data-wt-pick]', own: true, open: openBranch, wrong: (page) => fill(page, 'input[data-wt-pick]', 'no spaces') },
  { place: 'the access token', view: 'token', at: '#kwnt-token',
    wrong: async (page) => { await answer(page, '**/api/auth/session', { status: 401, body: {} }); await send(page, '#kwnt-token', 'nope'); },
    failed: async (page) => { await answer(page, '**/api/auth/session'); await send(page, '#kwnt-token', 'right'); }, says: 'Could not reach the server.' },
  { place: 'an idea in the sidebar', view: 'jar', at: JAR, box: true, open: openJar, wrong: (page) => fill(page, JAR, 'a'.repeat(2001)),
    failed: (page) => send(page, JAR, 'Tea'), says: 'Couldn’t drop it in the jar. Try again.' },
  { place: "a letter's deadline", view: 'letter-date', at: 'input', wrong: (page) => send(page, 'input', 'soon'), failed: (page) => send(page, 'input', '2026-11-14'), says: 'Couldn’t save it.' },
  { place: 'what a letter asks', view: 'letter-request', at: 'textarea', wrong: async (page) => { await press(page, 'button:has-text("Save")'); await page.locator('textarea').focus(); },
    failed: async (page) => { await fill(page, 'textarea', 'Pay'); await press(page, 'button:has-text("Save")'); }, says: 'Couldn’t save it.' },
  { place: 'a note about a tool', view: 'tool-note', at: NOTE, wrong: (page) => press(page, NOTE),
    failed: async (page) => { await fill(page, TOOL, 'bash'); await send(page, NOTE, 'Ask first.'); }, says: 'Couldn’t save the note. Try again.' },
  { place: "the tool's name of a note", view: 'tool-note', at: TOOL, wrong: async (page) => { await fill(page, NOTE, 'Ask first.'); await saveNote(page); await page.locator(TOOL).focus(); }, fine: NOTE },
  { place: 'the backup command', view: 'floor', at: FLOOR, open: openFloor, wrong: (page) => press(page, FLOOR), failed: (page) => send(page, FLOOR, './backup.sh'), says: 'Couldn’t save the command.' },
  // These had a red border that turned violet with the focus in the field. Jira and Home Assistant in their real dialogs.
  { place: 'what a bot is good for', view: 'tags', at: 'input', box: true, wrong: (page) => send(page, 'input', 'a'.repeat(200)) },
  { place: "Jira's address", view: 'jira', at: '[data-jira-address]', open: openJira, wrong: (page) => send(page, '[data-jira-address]', 'no address') },
  { place: "Jira's email", view: 'jira', at: '[data-jira-email]', open: openJira, wrong: async (page) => { await send(page, '[data-jira-address]', 'ann.atlassian.net'); await fill(page, '[data-jira-email]', 'ann'); await press(page, '[data-jira-check]'); await page.locator('[data-jira-email]').focus(); } },
  { place: "Jira's token", view: 'jira', at: '[data-jira-token]', open: openJira,
    failed: async (page) => { await answer(page, '**/jira/check'); await send(page, '[data-jira-address]', 'ann.atlassian.net'); await fill(page, '[data-jira-email]', 'ann@example.com'); await fill(page, '[data-jira-token]', 'right'); await press(page, '[data-jira-check]'); }, says: 'Couldn’t reach the server.',
    wrong: async (page) => { await send(page, '[data-jira-address]', 'ann.atlassian.net'); await fill(page, '[data-jira-email]', 'ann@example.com'); await press(page, '[data-jira-check]'); await page.locator('[data-jira-token]').focus(); } },
  { place: 'the address of Home Assistant', view: 'house', at: '[data-ha-address]', wrong: async (page) => { await fill(page, '[data-ha-address]', 'no address'); await page.keyboard.press('Tab'); await page.locator('[data-ha-address]').focus(); } },
  { place: 'the token of Home Assistant', view: 'house', at: '[data-ha-token]', wrong: async (page) => {
    await page.route('**/api/mcp/servers', (route) => route.fulfill({ contentType: 'application/json', body: route.request().method() === 'POST' ? '{"id":"ha"}' : '[]' }));
    await answer(page, '**/api/mcp/servers/ha/test', { status: 200, body: { ok: false, error: 'HTTP 401' } });
    await fill(page, '[data-ha-address]', 'homeassistant.local:8123'); await send(page, '[data-ha-token]', 'nope');
    await page.locator('[data-ha-sheet="bad_token"]').waitFor(); await page.locator('[data-ha-token]').focus(); } },
  { place: 'the Composio key', view: 'composio-link', at: KEY, wrong: wrongKey },
  { place: 'the Composio key in Find a tool', view: 'find-key', at: KEY, open: openFind, wrong: wrongKey },
  // more-wrong-values-are-red. The two links had a ring for an edge; the others were marked in the wrong place, or not at all.
  { place: 'the link in "Move"', view: 'move', at: MOVE, wrong: async (page) => { await answer(page, '**/api/move/servers', { status: 400, body: { error: 'no', code: 'bad_link' } }); await send(page, MOVE, 'no link'); await press(page, '[data-move-continue]'); await page.locator(`${MOVE}[aria-invalid="true"]`).waitFor(); await page.locator(MOVE).focus(); },
    failed: async (page) => { await answer(page, '**/api/move/servers', { status: 500, body: { error: 'The disk is full.', code: 'internal' } }); await fill(page, MOVE, 'https://box.example.org/#kwnt_token=x'); await press(page, '[data-move-continue]'); }, says: 'The disk is full.' },
  { place: 'the calendar link', view: 'calendar', at: CAL, wrong: (page) => send(page, CAL, 'no link'), refused: (page) => send(page, CAL, 'https://private.example.org/a.ics'),
    failed: (page) => send(page, CAL, 'https://example.org/a.ics'), says: 'already one of your Life sources' },
  { place: "an entry in a letter's list", view: 'letter-amounts', at: AMOUNT, wrong: (page) => press(page, AMOUNT), fine: '[aria-label="Amounts 1"]',
    failed: (page) => send(page, AMOUNT, 'GBP 99'), says: 'Couldn’t save it.' },
  { place: 'the base branch from the list', view: 'branches', at: 'select[data-wt-base]', own: true, open: openNew, wrong: wrongBase, fine: NEWNAME },
  { place: "the base branch's name", view: 'branch', at: 'input[data-wt-base]', own: true, open: openNew, wrong: wrongBase, fine: NEWNAME,
    failed: (page) => create(page, 'git_failed'), says: 'Git refused' },
  { place: 'an idea in the jar', view: 'idea', at: 'input', box: true, wrong: (page) => fill(page, 'input', 'a'.repeat(2001)) },
  // a-failure-is-no-mistake: what the server really refuses is red, as before. The address was never marked, the token was.
  { place: "Composio's key when you connect an app", view: 'connect-key', at: SHEETKEY, wrong: refuse(to.key, SHEETKEY, { status: 409, body: { error: "Composio didn't accept this key. Copy your key again from your Composio dashboard.", action: 'replace_key' } }, sendKey) },
  { place: '"Repo to watch"', view: 'repo-team', at: REPO, open: openRepo, wrong: refuse(to.repo, REPO, { status: 400, body: { error: "that isn't a GitHub repo URL or owner/name", code: 'bad_repo' } }, (page) => send(page, REPO, 'ann/site')) },
  { place: "Claude's sign-in code", view: 'claude-code', at: CODE, open: openClaude, wrong: refuse(to.code, CODE, { status: 400, body: { error: "that doesn't look like a sign-in code" } }, (page) => send(page, CODE, 'bad')),
    refused: refuse(to.code, CODE, { status: 200, body: { session_id: 'L1', engine: 'claude', kind: 'paste_code', state: 'failed', detail: "Claude didn't accept that code. Start sign-in again.", url: null, user_code: null, expires_at: null } }, (page) => send(page, CODE, 'wrong-code')) },
  { place: 'your own Telegram bot', view: 'own-bot', at: OWN, box: true, offset: '0px', open: openOwn, wrong: (page) => send(page, OWN, 'lisbon'), refused: refuse(to.own, OWN, { status: 400, body: { error: 'pocket_telegram_bot must be off or a Telegram bot username' } }, (page) => send(page, OWN, 'yourshop_bot')) },
  { place: "Telegram's bot token", view: 'telegram-check', at: TGTOKEN, wrong: refuse(to.tg, TGTOKEN, { status: 400, body: { error: { code: 'token_rejected', message: 'no' } } }, sendToken), refused: refuse(to.tg, TGTOKEN, { status: 400, body: { error: { code: 'token_shape', message: 'no' } } }, sendToken) },
  { place: "the app's web address for Telegram", view: 'telegram-check', at: TGURL, fine: TGTOKEN, wrong: refuse(to.tg, TGURL, { status: 400, body: { error: { code: 'app_url_not_https', message: 'The kwant address must start with https:// and have no path.' } } }, async (page) => { await fill(page, TGURL, 'http://kwant.example.com'); await sendToken(page); }) },
];

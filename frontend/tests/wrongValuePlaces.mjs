// The fields that say with their border too that what is typed or picked is wrong, on focusRingsPage's screens. `wrong`
// makes the mistake, `failed` a good value that couldn't be sent or saved: only the words then. The field has the focus
// afterwards. `box`: the box around the field has the border. `own`: the field has a ring of its own, as without a mistake.
const press = async (page, at) => { await page.locator(at).first().focus(); await page.keyboard.press('Enter'); };
const fill = async (page, at, text) => { await page.locator(at).first().fill(text); await page.locator(at).first().focus(); };
const send = async (page, at, text) => { await fill(page, at, text); await page.keyboard.press('Enter'); };
const answer = (page, path, how) => page.route(path, (route) => (how ? route.fulfill({ contentType: 'application/json', ...how, body: JSON.stringify(how.body) }) : route.abort()));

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
  { place: 'the Composio key in Find a tool', view: 'find-key', at: KEY, open: async (page) => { await page.locator('[data-find-input]').focus(); await page.keyboard.press('Enter'); await page.locator(KEY).waitFor(); }, wrong: wrongKey },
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
];

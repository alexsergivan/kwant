// Wording (Spaces IA §5): visible text says "kwant bots" in headings and "bot" in sentences,
// never a bare "kwant", "kwnt" or "agent". Scans string literals and JSX text in src/ with the
// TypeScript parser; comments, imports, ids, keys and other single lowercase words are skipped.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import * as ts from 'typescript/ast';
import { API } from 'typescript/sync';

const root = fileURLToPath(new URL('..', import.meta.url));
const src = join(root, 'src');

// TypeScript 7 parses in its own process, one for this whole file; api.close() at the end stops it.
const api = new API({ cwd: root });
test.after(() => api.close());
/** The syntax tree of one file. */
const parse = (file) => api.createSourceFile(file, readFileSync(file, 'utf8')).sourceFile;

const files = (dir) =>
  readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? files(join(dir, e.name)) : /\.tsx?$/.test(e.name) && !e.name.endsWith('.d.ts') ? [join(dir, e.name)] : [],
  );

const BAD = /\b(kwants?|kwnt|agents?)\b/i;
// The product term (headings, tagline), the CLI commands and token file shown on the sign-in screen, and
// Agent Maestro, the VS Code extension's own name (a Custom API preset), and "coding agent", what
// Claude Code, Codex and Cursor are called in Settings → Coding agents (0.7.4).
// 0.9.8 first screen (Mira, first-screen F): the product's own name in the welcome and the claude.ai step.
// Plain words (0.9.52 36h-a): Mira's plain-words/word-list.md rows 8, 14, 39-45 make "kwant" the product's name
// (it was "kwant bots") on the sign-in, update, install, phone and team screens, and kwant picks who answers.
const PRODUCT_PW_A = /^\s*kwant\s*$|\b(?:[Oo]pen|[Oo]pens|Install|[Uu]se|[Aa]dd|Run|Put|Star|Download|Downloading|Updated to|What’s new in|find|signed in to|control of|this|its own|the user that runs|machine running|server) kwant\b|\bkwant (?:again|at|then opens|opens|server|runs|picks|printed|address|folder|icon|browser|on|from|behind|that way|to)\b|\bkwant’s shared folder\b/;
const ALLOWED = new RegExp(/\bWelcome to kwant\b|\ballow kwant\.|\bkwant bots?\b|\bcoding agents?\b|\b(?:exec kwnt )?kwnt (?:token|signin-link)\b|~\/\.kwnt\/api-token/.source + '|' + PRODUCT_PW_A.source, 'gi');
// Kwant Deploy card (kd3a): Mira's kd1-design/design.md "Copy" and "Tier wording" name kwant, the program that uploads,
// switches, checks and asks, in these sentences; "project kwant-si" is a Cloudflare project name in sample data.
const RULED_DEPLOY = /\bkwant (?:uploads|swaps two folder names|asks|stopped before the switch|can’t keep the server’s copies|ships files only)\b|\band kwant checks the result\b|\bthe release kwant kept\b|\bso kwant didn’t connect\b|\bproject kwant-si\b/g;
const MAESTRO = /\bAgent Maestro\b|\bHermes Agent\b/g;
// T/D preview sheet (0.7.7): Mira's review-396-397 must-fix 7 and Ada's deviation-4 ruling keep "kwant"
// as the subject in these three sentences only.
// Run Claude inside the VM (0.7.7): Mira's ui-check-450 must-fix 2 names kwant, the program on the computer,
// in these settings and chat-notice sentences ("Restart kwant" is what a person on a phone has to do).
// Import from this computer, a folder or a GitHub link (0.8.0 A4): Mira's a4-import.md names kwant, the program
// that looks and fetches, in these sentences. A4 follow-ups: Mira's ui-check-459 Later 4 ("kwant can’t download it") and
// the https-only reason ("kwant only downloads from github.com").
// Worktrees tab (0.9.0 H1): Mira's h1-worktrees.md names kwant, the program that makes and cleans the folders, in its
// status and inline-error copy.
// Done-check card (0.9.8): Mira's done-check/design.md keeps kwant as the subject of the server's `how` 'kwant compared the reply with what you asked for'.
// Allowed without asking (0.9.22 25e): Mira's design-check-768 fix 4 says whose restart, in the docs' words ("also after kwant restarts").
// lean-bot-prompt-switch (#2055, Ada's brief copy): the Short prompt line keeps "kwant’s safety rules", the rules every bot gets.
// one-ask-one-reply (#1818): Mira's ux-polish-1818/design.md D1 heads a folded continuation "Continued after kwant’s check".
const RULED = /\bafter kwant restarts\b|\bkwant compared the reply with what you asked for\b|\bkwant (?:can remove it|won’t delete it|won’t write into it|suggests one from the task|cleans build output)\b|\bmade outside kwant\b|\bso kwant can read\b|\bmanifests kwant knows\b|\bnames kwant knows\b|\bkwant’s (?:browser|log|own data|tools|check|safety rules)\b|\bkwant (?:adds it|couldn’t|won’t share|keeps|is running as root|can’t pass|can’t fetch|can’t download|only downloads)\b|\b[Rr]estart kwant\b|\bStart kwant as\b|\bkwant (?:looked|never follows|downloads it|found nothing|doesn’t fetch)\b|\bNothing kwant can bring\b|\bwhere kwant looked\b|\bsent kwant somewhere\b|\bkwant check(?:s|ed) it like new code\b|\bkwant checks it again\b/g; // pa12 P3: style-guide.md 6, the Imported line (Mira's design check must-fix 2); prepush-no-history M1: \"and kwant checks it again\" (Mira's autonomy/prepush-no-history/copy.md)

// Plain words (0.9.52 36h-b): Mira's plain-words/word-list.md makes "kwant" the product's name in these Settings,
// AI and usage sentences (rows 3-5, 35, 37, 38): kwant picks the AI, and nothing is sent from kwant.
const RULED_PW = /\bkwant (?:picks|picked|moves to|didn’t say)\b|\b(?:not in|reach|Update|sent from) kwant\b/g;

// Connect Home Assistant (0.9.21 26e): Mira's connect-home-assistant/design.md (plain-words check) names kwant, the
// program that connects, in the sheet's helper, token, MCP Server off and can't-reach copy and the Tested sticker's title.
const RULED_HA = /\bkwant (?:will connect to|reached Home Assistant|can’t reach|runs on another computer)\b|\blets kwant (?:into|control)\b|\bapps like kwant\b/g;

// Pip, the kwant guide (kg4/kg5/kg6b, Mira's kwant-guide design A.2-A.4, A.7, A.8, copy-checked): kwant is the product
// Pip explains, so the nook label, the panel field, its source line, the guide's name, one starter question, the
// "kwant guide" tag, the routing line ("This is about kwant itself") and the manual's source and not-sure lines name it.
// new-look-phone-tabs: More › Help › "Ask {guide} about kwant" (screens-2 M4); the template's tail is " about kwant".
const RULED_GUIDE = /\bAsk (?:me|anything) about kwant\b|\byour kwant guide\b|\bAnswers come from the kwant\b|\bWhat can kwant do\b|\bkwant (?:guide|manual|itself)\b|\b(?:[Ff]rom|in) the kwant\b|^ about kwant$/g;

// Keep a space running on your own server (0.12 away-p1b-move-ui): Mira's p1-design/design.md names the server's kwant
// version in its server rows and the too-old line ("{server}, kwant {version}", "{server} runs kwant {version}").
const RULED_MOVE = /^, kwant\s*$|\bruns kwant\s*$/g;

// Connect email's reason line (packs-ask-for-mail-bots-can-read): Mira's words name kwant, the program that can't read the app list.
const RULED_MAIL = /\bso kwant can’t see which apps are connected\b/g;

// Review runs elsewhere (review-runs-elsewhere, Oleks Dec 7 "kwant tries another reviewer itself"; errors-said-once
// mockup 02): kwant, the program that picks the reviewer, is the subject of the moved-review line "so kwant moved it
// to …". The row itself says "Couldn't run here. Tried …" with no kwant. RAW_REVIEW_ERROR in src/dev/prepushFixtures.ts
// is the server's raw driver text from Oleks's screen, kept word for word as test input; only tests import that file,
// and prepushReviewElsewhere and errorsOnceIris prove the card never shows it. Ruled as that exact sample, nothing wider.
const RULED_RRE = /\bso kwant moved it to\b|\bgrok CLI offered tools … so kwnt st$/g;

/** Whether a literal reads like text a person sees (a sentence, or a capitalised word). */
const looksVisible = (text, node) => {
  const p = node.parent;
  if (ts.isJsxText(node)) return true;
  if (p && ts.isJsxAttribute(p)) return /^(placeholder|title|aria-label|alt|label|description|hint)$/.test(p.name.getText());
  if (p && (ts.isImportDeclaration(p) || ts.isExportDeclaration(p) || ts.isLiteralTypeNode(p))) return false;
  if (p && ts.isPropertyAssignment(p) && p.name === node) return false;
  if (p && ts.isElementAccessExpression(p)) return false;
  // console.* and test-only ids
  for (let a = p; a; a = a.parent) {
    if (ts.isCallExpression(a) && /^console\./.test(a.expression.getText())) return false;
    if (ts.isCallExpression(a) && /^(localStorage|sessionStorage)\./.test(a.expression.getText())) return false;
  }
  return /\s/.test(text.trim()) || /^[A-Z]/.test(text);
};

// errors-said-once (Dec 7 2026): the copy table in mockup-kit/MESSAGES.md names kwant as the thing that was busy or
// restarting, so the person knows it isn't their bot or their network. src/plainWords.ts is that table.
const RULED_MSG = /\bkwant’s database was busy\b|\bkwant is restarting\b|\bkwant hit an error\b|\bkwant didn’t answer\b|\bkwant needs your access token\b|\bthe disk kwant runs on\b|\bkwant hasn’t come back\b/g;
// browser-outage-self-heals (Mira's design.md, Copy table, Dec 7): kwant's browser self-heals, said in kwant's name.
const RULED_OUTAGE = /\bkwant is starting it again by itself\b|\bkwant restarted it\b/g;
// kwant Life Today (Mira's autonomy/kwant-life/design/design.md, Dec 14, calls 17 and 20): the composer and the empty
// state name kwant as the place things stay, true for self-hosted and kwant Cloud alike.
// kwant Life Settings (F3): Mira's 09-settings-life mockups and Lumi's kwant-cloud 06-calendar-help mockups name kwant as
// the program that looks, prepares and keeps the calendar link, in these headings and sentences.
const RULED_LIFE = /\bTell kwant what’s coming\b|^Tell kwant$|\bTell kwant instead\b|\bEverything stays in your kwant\b|\bRuns in your kwant\b|\bWhere kwant looks\b|\bWhat kwant prepares\b|\bWhat kwant may do alone\b|\bWhat you tell kwant\b|\bkwant looks ahead and prepares things\b|\bTell kwant the date\b|\blets kwant read it\b|\bpaste it (?:only )?into kwant\b|\bkwant keeps it locked away\b|\bkwant only reads it\b/g;
// kwant Cloud H2 (Mira's kwant-cloud/M0c design.md, calls 7, 11 and 12): on Cloud, kwant names the product the person
// pays for: the "kwant AI" page and Engine, "Managed by kwant Cloud", "self-hosted kwant", and Pip's "Your kwant is ready".
const RULED_CLOUD = /\bkwant AI\b|\bManaged by kwant Cloud\b|\bself-hosted kwant\b|\bYour kwant is ready\b/g;
// Plugins & MCPs (Lumi's autonomy/plugins-page/design/design.md, Words): a sign-in an app ended names kwant as the side
// that was signed out, and on Cloud a login is kept "on kwant Cloud", never "on this computer".
const RULED_PLUGINS = /\bsigned kwant out\b|\bon kwant Cloud\b/g;
// Work tab (Mira's work-transparency/design.md, Trust): a solid tick is kwant's own check, so kwant is the one who checked.
const RULED_WORK = /\bChecked by kwant\b|\bkwant checked it\b/g;
// The start screen when no answer comes (app-first-load-stops-waiting): kwant is the thing that isn't answering.
const RULED_START = /^kwant isn’t answering\./g;
// 15 seconds without an answer to a sign-in (Mira's autonomy/sign-in-link-says-no-answer/design-check.md, A, B and C): the same.
const RULED_UNANSWERED = /^kwant hasn’t answered (?:this sign-in link yet\. (?:It may be used up|Open it again),|yet\. Press Continue to send the access token again\.$)/g;
// A goal held by an earlier fix attempt (Mira's autonomy/held-goal-says-so/design-check.md, the two exact sentences):
// kwant, the program that reads the attempt and starts fixes, is the one that can't read it and keeps trying.
const RULED_HELD = /^No new fix for now: kwant can’t read an earlier fix attempt\b/g;
// Working files in Needs you (Mira's autonomy/a-big-temp-folder-says-so/words.md, sections 3 to 5): kwant is the program
// whose disk is full and that clears the files, so the person knows it isn't the bot that deletes them.
const RULED_WORK_FILES = /\bso kwant (?:clears them right after|deleted nothing)\.|^kwant (?:still )?has no disk space left\.$|^kwant has only $/g;

// A yes that holds for the next updates (Mira's yes-once-for-the-same-update/design-check-ui.md, must-fix 1): kwant is the
// one that can't check, so the card can't sound as if it had.
// Under the bot's question (Mira's update-line-shows-the-question/design-check.md, must-fix 1): kwant is the one that answered.
const RULED_STANDING = /\bkwant can’t check that, or the address\b|^\s*kwant answered:\s*$/g;

// A web page a bot shared, looked at in a window (Mira's a-bots-website-can-be-looked-at/design.md, sections 2 and 4): the
// page can look like an approval card, so the border and the frame's name say that it isn't the program the person trusts.
const RULED_PAGE = /^It isn’t part of kwant, even if it looks like it\.$|^, not part of kwant$|^That needs an https address, or the computer kwant runs on\. You can still download the page and open it in a browser\.$/g;

export function findBareWording() {
  const hits = [];
  for (const file of files(src)) {
    const sf = parse(file);
    const visit = (node) => {
      let s = null;
      if (ts.isJsxText(node)) s = node.text;
      else if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) s = node.text;
      else if (ts.isTemplateHead(node) || ts.isTemplateMiddle(node) || ts.isTemplateTail(node)) s = node.text;
      if (s !== null) {
        const stripped = s.replace(MAESTRO, '').replace(RULED, '').replace(RULED_HA, '').replace(RULED_PW, '').replace(RULED_GUIDE, '').replace(RULED_RRE, '').replace(RULED_MAIL, '').replace(RULED_DEPLOY, '').replace(RULED_MOVE, '').replace(RULED_MSG, '').replace(RULED_OUTAGE, '').replace(RULED_LIFE, '').replace(RULED_CLOUD, '').replace(RULED_PLUGINS, '').replace(RULED_WORK, '').replace(RULED_START, '').replace(RULED_UNANSWERED, '').replace(RULED_HELD, '').replace(RULED_WORK_FILES, '').replace(ALLOWED, '').replace(RULED_STANDING, '').replace(RULED_PAGE, '');
        // URLs, paths, event names and storage keys (kwnt:..., kwant.x) are not prose.
        // Example paths a person reads (~/dev/x) stay in.
        const prose = stripped.replace(/(?<!\S)(?!~)\S*(?:[:./_#=]\w)\S*/g, (w) => (/^[A-Za-z]+[.,;:!?)]?$/.test(w) ? w : ''));
        const at = ts.isTemplateLiteralToken(node) ? node.parent.parent ?? node : node;
        if (BAD.test(prose) && looksVisible(s, at)) {
          const { line } = sf.getLineAndCharacterOfPosition(node.getStart());
          hits.push(`${relative(root, file)}:${line + 1}: ${s.trim().replace(/\s+/g, ' ').slice(0, 120)}`);
        }
      }
      node.forEachChild(visit);
    };
    visit(sf);
  }
  return hits;
}

test('no visible text says a bare "kwant", "kwnt" or "agent"', () => {
  assert.deepEqual(findBareWording(), []);
});

test('Work tab: the only "kwant" in the path and the strip is the ruled "Checked by kwant"', () => {
  assert.deepEqual(findBareWording().filter((h) => /components\/work\/|WorkingStrip\.tsx/.test(h)), []);
  assert.ok('Checked by kwant'.replace(RULED_WORK, '') === '', 'RULED_WORK allows the solid-tick label');
  assert.ok(BAD.test('kwant did it'.replace(RULED_WORK, '')), 'RULED_WORK allows nothing else');
});

test('the page title and Home Screen name say "kwant" (plain words, row 45)', () => {
  const html = readFileSync(join(root, 'index.html'), 'utf8');
  const title = html.match(/<title>([^<]*)<\/title>/)?.[1] ?? '';
  assert.equal(title, 'kwant: your team of AI bots');
  assert.doesNotMatch(title.replace(/^kwant:/, ''), BAD);
  assert.match(html, /<meta name="apple-mobile-web-app-title" content="kwant" \/>/);
  assert.doesNotMatch(html, /kwant bots/);
});

// Plain words (0.9.52 36h-b-2): Mira's plain-words/word-list.md row "engine" says "AI" outside Dev mode and Details.
// The New bot form's More options line and account fold, and the steps list's info button, were the last ones.
const enginesIn = (rel) => {
  const sf = parse(join(src, rel));
  const out = [];
  const visit = (node) => {
    let s = null;
    if (ts.isJsxText(node) || ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) s = node.text;
    else if (ts.isTemplateHead(node) || ts.isTemplateMiddle(node) || ts.isTemplateTail(node)) s = node.text;
    const at = s !== null && ts.isTemplateLiteralToken(node) ? node.parent.parent ?? node : node;
    if (s !== null && /\bengines?\b/i.test(s) && looksVisible(s, at)) out.push(s.trim());
    node.forEachChild(visit);
  };
  visit(sf);
  return out;
};

test('the New bot form, the steps list and Apps & accounts say "AI", not "engine" (plain words, 36h-b-2)', () => {
  const modal = readFileSync(join(src, 'components/NewAgentModal.tsx'), 'utf8');
  for (const s of ['title, avatar, AI and more', 'persona, avatar, AI and more', 'From another AI (cleared on save)', 'Switch to this AI’s next account when this one runs out of usage or is signed out']) {
    assert.ok(modal.includes(s), s);
  }
  assert.match(readFileSync(join(src, 'components/ActivityList.tsx'), 'utf8'), /aria-label="About this AI’s steps"/);
  assert.deepEqual(enginesIn('components/NewAgentModal.tsx'), []);
  assert.deepEqual(enginesIn('components/ActivityList.tsx'), []);
  // Apps & accounts heading. Only the heading here: the rest of EnginesPanel's "engine" words are #1196's.
  assert.match(readFileSync(join(src, 'components/EnginesPanel.tsx'), 'utf8'), /id="engines-title"[^>]*>AIs &amp; accounts</);
});

if (process.argv.includes('--list')) console.log(findBareWording().join('\n'));

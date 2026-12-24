// new-look-layers 5: Sheet titles (build-list row 5). One PageHeader (display 28 title, one subtitle, actions on the
// right, --kw-sheet-pad) on Mission board, Needs you, Routines, Idea jar and Dev desk. Show sidebar goes first in its
// lead slot whenever the sidebar is folded, and 1b's 40 px page strip goes on those pages. Chat header unchanged.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {}, removeItem: () => {} };

const read = (p) => readFileSync(new URL(`../${p}`, import.meta.url), 'utf8');
const app = read('src/App.tsx');
const look = read('src/styles/generated/look.css');
const ui = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { PageHeader, SideToggleContext } from './src/components/PageHeader';
  import { RoutinesPage } from './src/components/RoutinesPage';
  export const header = (props, toggle) =>
    renderToStaticMarkup(
      React.createElement(SideToggleContext.Provider, { value: toggle ? React.createElement('button', { 'data-show-sidebar': '', 'aria-label': 'Show sidebar' }) : null },
        React.createElement(PageHeader, props)),
    );
  export const routines = (props) => renderToStaticMarkup(React.createElement(RoutinesPage, props));
  export const el = React.createElement;
`);

test('token: --kw-sheet-pad is 32 / 40 on a computer and 20 / 20 on a phone', () => {
  assert.match(look, /--kw-sheet-pad:32px 40px 0;/);
  assert.match(look, /@media \(max-width:767\.98px\)\{:root\{[^}]*--kw-sheet-pad:20px 20px 0\}/);
});

test('PageHeader: display title, one muted subtitle, actions on the right, sheet padding', () => {
  const html = ui.header({ title: 'Mission board', subtitle: 'Your team’s work.', actions: ui.el('button', null, 'Refresh') });
  assert.match(html, /<header data-page-header=""[^>]*p-\[var\(--kw-sheet-pad\)\]/);
  assert.match(html, /<h1 class="[^"]*text-display font-semibold tracking-\[-0\.02em\][^"]*">Mission board<\/h1>/);
  assert.match(html, /<p class="mt-1 text-ui text-zinc-400" data-page-subtitle="">Your team’s work\.<\/p>/);
  assert.match(html, /<div data-page-actions="" class="ml-auto[^"]*"><button>Refresh<\/button><\/div>/);
  assert.doesNotMatch(html, /data-page-lead/, 'no lead slot when there is nothing to put in it');
  assert.doesNotMatch(ui.header({ title: 'Usage', inset: true }), /kw-sheet-pad/, 'inset drops the padding');
});

test('PageHeader lead: Show sidebar first (when the sidebar is folded), then the page’s own Back', () => {
  const html = ui.header({ title: 'Routines', lead: ui.el('button', { 'aria-label': 'Back to Pinned' }) }, true);
  const lead = html.match(/<div data-page-lead=""[^>]*>(.*?)<\/div>/)[1];
  assert.ok(lead.indexOf('Show sidebar') >= 0 && lead.indexOf('Show sidebar') < lead.indexOf('Back to Pinned'));
  assert.ok(html.indexOf('data-page-lead') < html.indexOf('<h1'), 'the lead sits before the title');
  assert.doesNotMatch(ui.header({ title: 'Routines' }, false), /Show sidebar/, 'docked sidebar: no Show sidebar');
});

test('App: Show sidebar goes into the titled pages’ PageHeader; the 40 px strip stays only for pages without one', () => {
  assert.match(app, /const titledPage = mainPane === routinesPage \|\| mainPane === pluginsPage \|\| mainPane === missionsPage \|\| mainPane === devDeskPage \|\| mainPane === jarPage \|\| mainPane === inbox;/);
  assert.match(app, /\{sideToggle && !titledPage && !\(bizSpace && page === 'business'\) && <div className="shrink-0 w-10 flex justify-end pt-3">\{sideToggle\}<\/div>\}/);
  assert.match(app, /<SideToggleContext\.Provider value=\{titledPage \? sideToggle : null\}>\{mainPane\}<\/SideToggleContext\.Provider>/);
  assert.match(app, /<InboxNew\n\s+titled\n/, 'Needs you: the page owns the title and Refresh');
});

test('every page in row 5 uses the one PageHeader (UsagePanel is a section of Edit bot, not a page)', () => {
  for (const [file, title] of [
    ['src/components/MissionBoardView.tsx', 'title="Mission board"'],
    ['src/components/InboxPage.tsx', 'title="Needs you"'],
    ['src/components/RoutinesPage.tsx', 'title="Routines"'],
    ['src/components/ideas/IdeaJarView.tsx', 'title="Idea jar"'],
    ['src/components/DevDesk.tsx', 'title="Dev desk"'],
  ]) {
    const src = read(file);
    assert.match(src, /import \{ PageHeader \} from '\.\.?\/(?:\.\.\/)?(?:components\/)?PageHeader';/, file);
    assert.ok(src.includes('<PageHeader') && src.includes(title), file);
  }
  const inbox = read('src/components/InboxPage.tsx');
  assert.match(inbox, /onClick=\{\(\) => void refreshInbox\(\)\}[^>]*aria-label="Refresh"/, 'Needs you: Refresh in the header');
  assert.match(read('src/components/ChatView.tsx'), /new-look-layers 1b: Show sidebar, the header's first button/, 'chat header unchanged');
});

test('Routines page: the title is the PageHeader, labelled for the page; Back to Pinned is its phone lead', () => {
  const base = { kwants: [], channels: [] };
  const wide = ui.routines(base);
  assert.match(wide, /<main[^>]*aria-labelledby="routines-page-title"/);
  assert.match(wide, /<h1 id="routines-page-title" class="[^"]*text-display[^"]*">Routines<\/h1>/);
  assert.match(wide, /in this space\. Also in Settings, under Routines\./);
  const phone = ui.routines({ ...base, phone: true, onBack: () => {} });
  assert.match(phone, /data-page-lead=""[^>]*><button[^>]*aria-label="Back to Pinned"/);
  assert.match(phone, />Bots doing things for you on a schedule\.</);
});

test('design-5 fixes: phone Back on its own row, Needs you line on the sheet edge, matching header buttons', () => {
  const ph = read('src/components/PageHeader.tsx');
  assert.match(ph, /flex-wrap md:flex-nowrap[^"`]*gap-x-3 gap-y-1/, 'header wraps below 768');
  assert.match(ph, /data-page-lead=""[^>]*max-md:basis-full/, 'lead takes its own row on a phone');
  const line = read('src/components/InboxNew.tsx').match(/<p className="([^"]*)" data-inbox-line>/)[1];
  assert.ok(line.includes('px-5 md:px-10') && !line.includes('border-b'), line);
  for (const f of ['src/components/ideas/IdeaJarView.tsx', 'src/components/DevDesk.tsx', 'src/components/MissionBoardView.tsx', 'src/components/InboxPage.tsx']) {
    assert.match(read(f), /max-sm:!px-0 \$\{buttonClass\(\{ variant: 'quiet', edge: true \}\)\}/, f);
  }
});

test('design-5 R2-1: phone Dev desk status line keeps words and wraps on the 20 px edge, dot in the gutter', () => {
  const css = read('src/styles/devStatus.css');
  const phone = css.slice(css.indexOf('@media (max-width: 639px)'));
  assert.match(phone, /\.kw-dv-statusline \{ padding-left: 20px; padding-right: 12px; \}/);
  assert.match(phone, /\.kw-dv-statusline \.txt > \.dv-led \{ margin-left: -16px; \}/);
});

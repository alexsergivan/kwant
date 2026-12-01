// kg6b guide-answer-pieces: Pip's replies with their kwant_help step, in the server's shapes
// (src/server/kwant_help.rs on main, the routing meta of #1507), for the tests and the shots.
// The answers use the real manual's paths and pages (kwant_help.rs tests: pocket apps, Teams).
import type { ChatMessage } from '../components/ChatView';

export const GUIDE_ID = 'pip';
export const GUIDE_NAME = 'Pip';
export const MANUAL_VERSION = '0.10.1';

const live = { pocket_apps_on: false, kits_on: [], accounts: [{ engine: 'claude', name: 'Work' }] };

export const kwantHelpFound = () => ({
  found: true,
  answer_md: 'A Quiz pocket app does that: questions on a big screen, everyone answers on their phone with a QR code.',
  path: ['Settings', 'All spaces', 'Bots on their own', 'Pocket apps'],
  source: { title: 'Pocket apps', url: 'https://kwant.si/pocket-apps#off', version: MANUAL_VERSION },
  show_me: { screen_id: 'settings/app/bots', control_id: 'pocket-apps' },
  live,
});

export const kwantHelpTeams = () => ({
  found: true,
  answer_md: 'In the sidebar, under BOTS, tap + Add member below the team, then pick Writer.',
  path: ['Sidebar', 'Teams', 'Add member'],
  source: { title: 'Teams', url: 'https://kwant.si/docs/teams', version: MANUAL_VERSION },
  show_me: { screen_id: 'sidebar', control_id: 'team-add-member' },
  live,
});

/** A manual entry with a screen but no control (13 of 39 today): Take me there, not Show me (A.5 screen only). */
export const kwantHelpScreenOnly = () => ({
  found: true,
  answer_md: 'A routine runs a bot on a schedule: pick the bot, write what it should do, and choose when.',
  path: ['Settings', 'This space', 'Routines', 'New routine'],
  source: { title: 'Schedule work with a routine', url: 'https://kwant.si/docs/routines#routines', version: MANUAL_VERSION },
  show_me: { screen_id: 'settings/routines', control_id: null },
  live,
});

export const kwantHelpNotFound = () => ({
  found: false,
  say: `I couldn’t find “export a chat as a PDF” in the kwant ${MANUAL_VERSION} manual, so I won’t guess.`,
  live,
  closest: { title: 'Import & export', path: ['Settings', 'This space', 'Import & export'], url: 'https://kwant.si/docs/import-export' },
});

/** A recorded tool call as the message's `tool_calls` keeps it (src/mcp/session.rs: name, status, result). */
export const helpCall = (result: unknown, name = 'mcp__kwnt_tools__kwant_help', status = 'ok') => ({
  id: 'tc-' + name,
  name,
  arguments: { question: 'how do I…' },
  status,
  result: JSON.stringify(result),
  duration_ms: 12,
});

const routing = { kwant_id: GUIDE_ID, kwant_name: GUIDE_NAME, reason: 'This is about kwant itself, so Pip answers it', basis: 'guide', candidate_count: 5 };

const at = (s: string) => `2026-12-01T10:${s}Z`;

export const guideMessages = {
  found: (): ChatMessage[] => [
    { id: 'u1', sender_role: 'user', sender_id: 'user', text: 'How do I make a quiz for Friday?', created_at: at('40:00') },
    {
      id: 'g1',
      sender_role: 'kwant',
      sender_id: GUIDE_NAME,
      text: 'A Quiz pocket app does that: questions on a big screen, everyone answers on their phone with a QR code.\n\nPocket apps are off on this computer.',
      tool_calls: JSON.stringify([helpCall(kwantHelpFound())]),
      created_at: at('40:04'),
    },
  ],
  screenOnly: (): ChatMessage[] => [
    { id: 'u5', sender_role: 'user', sender_id: 'user', text: 'Can a bot check my inbox every morning?', created_at: at('42:00') },
    {
      id: 'g5',
      sender_role: 'kwant',
      sender_id: GUIDE_NAME,
      text: 'Yes, with a routine. It runs a bot on a schedule: pick the bot, write what it should do, and choose when.',
      tool_calls: JSON.stringify([helpCall(kwantHelpScreenOnly())]),
      created_at: at('42:04'),
    },
  ],
  notFound: (): ChatMessage[] => [
    { id: 'u2', sender_role: 'user', sender_id: 'user', text: 'Can I export a chat as a PDF?', created_at: at('41:00') },
    {
      id: 'g2',
      sender_role: 'kwant',
      sender_id: GUIDE_NAME,
      text: `I couldn’t find “export a chat as a PDF” in the kwant ${MANUAL_VERSION} manual, so I won’t guess.\n\nThe closest page is **Import & export**. It lists everything you can save out today.`,
      tool_calls: JSON.stringify([helpCall(kwantHelpNotFound())]),
      created_at: at('41:03'),
    },
  ],
  general: (): ChatMessage[] => [
    { id: 'u3', sender_role: 'user', sender_id: 'user', text: 'how do I add Writer to the research team?', channel_id: 'general', created_at: at('42:00') },
    {
      id: 'g3',
      sender_role: 'kwant',
      sender_id: GUIDE_NAME,
      channel_id: 'general',
      text: 'In the sidebar, under **BOTS**, tap **+ Add member** below the team, then pick Writer.',
      tool_calls: JSON.stringify([helpCall(kwantHelpTeams())]),
      meta: JSON.stringify({ routing }),
      created_at: at('42:05'),
    },
  ],
  /** Another bot used kwant_help too (continuity.rs lets any bot): its reply stays a plain bot reply. */
  otherBot: (): ChatMessage[] => [
    {
      id: 'o1',
      sender_role: 'kwant',
      sender_id: 'Writer',
      text: 'Pocket apps are in Settings.',
      tool_calls: JSON.stringify([helpCall(kwantHelpFound())]),
      created_at: at('43:00'),
    },
  ],
};

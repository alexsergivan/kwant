// df6b: sample changes for the Building tab's tests and its 390/1280 shots (Mira's 03-desk-building and
// 08-states). Names, branches, paths and numbers are made up; the shape is Juno's df3a ChangeView
// (GET /api/teams/:id/changes). kwant default is the real pack (Plan → Build); the BMad Method entry
// mirrors design.md §1's seven steps for the long strip.

import type { Framework } from '../frameworks';
import type { DevTeamRef } from '../devMode';
import frameworksJson from './buildingFixtures.frameworks.json';

export const NOW = Date.parse('2026-12-02T15:20:00Z');

export const BOTS = [
  { id: 'k-otto', name: 'Otto', avatar: 'tech_lead' },
  { id: 'k-pip', name: 'Pip', avatar: 'frontend' },
  { id: 'k-bea', name: 'Bea', avatar: 'backend' },
  { id: 'k-rex', name: 'Rex', avatar: 'qa' },
];
const [otto, pip, bea, rex] = BOTS;

export const TEAM: DevTeamRef = {
  id: 't-web',
  name: 'Web team',
  lead: otto,
  members: BOTS,
  coding: true,
  repo_url: 'https://github.com/acme/web',
  hats: [
    { bot_id: 'k-otto', role_ids: ['lead', 'analyst', 'pm', 'architect', 'sm'] },
    { bot_id: 'k-pip', role_ids: ['dev', 'ux'] },
    { bot_id: 'k-bea', role_ids: ['dev'] },
    { bot_id: 'k-rex', role_ids: ['qa'] },
  ],
};
/** A team that isn't a coding team: never read. */
export const SALES: DevTeamRef = { id: 't-sales', name: 'Sales', lead: bea, members: [bea], coding: false };

/** GET /api/frameworks as the server answers it (JSON, so the names stay the server's words). */
export const FRAMEWORKS = frameworksJson as Framework[];

const file = (p: string) => ({ file_path: p, file_url: `https://github.com/acme/web/blob/kwant/csv-export/${p}` });

/** kwant default, building: Plan approved, Pip on Build. */
export const BUILDING = {
  change_id: 'ch-csv',
  title: 'Add CSV export to the reports page',
  team_id: 't-web',
  lead_bot_id: 'k-otto',
  branch: 'kwant/csv-export',
  framework_id: 'kwant',
  stop_mode: 'before_build',
  path: 'all',
  created_at: '2026-12-02T14:41:00Z',
  pr_number: null,
  tests_passed: null,
  steps: [
    { id: 'plan', label: 'Plan', status: 'done', ...file('docs/kwant/csv-export/plan.md'), gate_id: null },
    { id: 'build', label: 'Build', status: 'now', file_path: null, file_url: null, gate_id: null },
  ],
  gate: null,
  gate_note: null,
  fallback_reason: null,
  closed_at: null,
};

/** BMad Method, all steps: the PRD waits for the person. */
export const WAITING = {
  change_id: 'ch-invoices',
  title: 'Monthly invoices with a PDF download',
  team_id: 't-web',
  lead_bot_id: 'k-otto',
  branch: 'kwant/monthly-invoices',
  framework_id: 'bmad',
  stop_mode: 'every',
  path: 'all',
  created_at: '2026-12-02T09:41:00Z',
  pr_number: null,
  tests_passed: null,
  steps: [
    { id: 'brief', label: 'Brief', status: 'done', file_path: 'docs/kwant/invoices/brief.md', file_url: 'https://github.com/acme/web/blob/kwant/monthly-invoices/docs/kwant/invoices/brief.md', gate_id: null },
    { id: 'prd', label: 'PRD', status: 'waiting', file_path: 'docs/kwant/invoices/prd.md', file_url: 'https://github.com/acme/web/blob/kwant/monthly-invoices/docs/kwant/invoices/prd.md', gate_id: 'q-gate-prd' },
    { id: 'ux', label: 'UX', status: 'upcoming', file_path: null, file_url: null, gate_id: null },
    { id: 'architecture', label: 'Architecture', status: 'upcoming', file_path: null, file_url: null, gate_id: null },
    { id: 'stories', label: 'Stories', status: 'upcoming', file_path: null, file_url: null, gate_id: null },
    { id: 'build', label: 'Build', status: 'upcoming', file_path: null, file_url: null, gate_id: null },
    { id: 'review', label: 'Review', status: 'upcoming', file_path: null, file_url: null, gate_id: null },
  ],
  gate: { gate_id: 'q-gate-prd', change_id: 'ch-invoices', step_id: 'prd', kind: 'file', file_path: 'docs/kwant/invoices/prd.md', file_url: null, next_step_label: 'UX', asked_at: '2026-12-02T10:02:00Z', actions: [], heading: 'The PRD is ready', kind_line: '', line: '', hint: '' },
  gate_note: null,
  fallback_reason: null,
  closed_at: null,
};

/** BMad Method, done with a pull request; UX skipped; the review step's tests passed. */
export const DONE = {
  change_id: 'ch-search',
  title: 'Search the help articles',
  team_id: 't-web',
  lead_bot_id: 'k-otto',
  branch: 'kwant/help-search',
  framework_id: 'bmad',
  stop_mode: 'before_build',
  path: 'all',
  created_at: '2026-11-30T16:05:00Z',
  pr_number: 214,
  tests_passed: true,
  steps: [
    { id: 'brief', label: 'Brief', status: 'done', file_path: 'docs/kwant/help-search/brief.md', file_url: 'https://github.com/acme/web/blob/kwant/help-search/docs/kwant/help-search/brief.md', gate_id: null },
    { id: 'prd', label: 'PRD', status: 'done', file_path: 'docs/kwant/help-search/prd.md', file_url: 'https://github.com/acme/web/blob/kwant/help-search/docs/kwant/help-search/prd.md', gate_id: null },
    { id: 'ux', label: 'UX', status: 'skipped', file_path: null, file_url: null, gate_id: null },
    { id: 'architecture', label: 'Architecture', status: 'done', file_path: 'docs/kwant/help-search/architecture.md', file_url: 'https://github.com/acme/web/blob/kwant/help-search/docs/kwant/help-search/architecture.md', gate_id: null },
    { id: 'stories', label: 'Stories', status: 'done', file_path: 'docs/kwant/help-search/stories.md', file_url: 'https://github.com/acme/web/blob/kwant/help-search/docs/kwant/help-search/stories.md', gate_id: null },
    { id: 'build', label: 'Build', status: 'done', file_path: null, file_url: null, gate_id: null },
    { id: 'review', label: 'Review', status: 'done', file_path: 'docs/kwant/help-search/review.md', file_url: 'https://github.com/acme/web/blob/kwant/help-search/docs/kwant/help-search/review.md', gate_id: null },
  ],
  gate: null,
  gate_note: null,
  fallback_reason: null,
  closed_at: '2026-12-01T11:30:00Z',
};

/** The same done change whose tests did not pass (or weren't run): no sticker. */
export const DONE_UNTESTED = { ...DONE, change_id: 'ch-search-2', tests_passed: false };

/** Closed with a step left waiting: the lead said Done but the Build's tests failed, so the server's end() turned
 * it `waiting`, dropped the gate and set closed_at (stage_engine.rs:301-312). Nothing to answer: it shows as ended. */
export const CLOSED_FAILED = {
  ...BUILDING,
  change_id: 'ch-pdf',
  title: 'Add PDF export to the reports page',
  branch: 'kwant/pdf-export',
  created_at: '2026-12-02T12:05:00Z',
  tests_passed: false,
  steps: [
    { id: 'plan', label: 'Plan', status: 'done', ...file('docs/kwant/pdf-export/plan.md'), gate_id: null },
    { id: 'build', label: 'Build', status: 'waiting', file_path: null, file_url: null, gate_id: null },
  ],
  closed_at: '2026-12-02T13:10:00Z',
};

/** BMad Method, ended at Build: the server's end() left the Build `waiting` and marked the Review `skipped`
 * (QA N1: the phone line must name the Build, not the last skipped step). */
export const BMAD_ENDED = {
  ...DONE,
  change_id: 'ch-help-ended',
  title: 'Search the help articles by tag',
  branch: 'kwant/help-tags',
  pr_number: null,
  tests_passed: false,
  steps: DONE.steps.map((s) =>
    s.id === 'build' ? { ...s, status: 'waiting' } : s.id === 'review' ? { ...s, status: 'skipped', file_path: null, file_url: null } : s,
  ),
};

export const ALL = [BUILDING, WAITING, DONE];
export { otto, pip, bea, rex };

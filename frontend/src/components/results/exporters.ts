// Copy data (Markdown, CSV, JSON) for any block. Comparison and steps have their own shapes; every other
// type exports its item list (or points, or checks) with one column per plain field. A renderer can
// override this with `markdown` / `csv` in its registry entry.

import type { SmartBlock } from '../../smartResults';
import { joinLine, recipeMarkdown } from '../../recipe';
import { comparisonCsv, csvCell, plainText, previewNote, stepsMarkdown } from '../../smartResults';
import { checkWords, formatWhen } from './Verification';
import { endedWinner, placesOf, pointWord } from '../../winVerb';

type Row = Record<string, unknown>;

/** The block's rows as flat records: the thing Copy data copies. */
export function blockRows(block: SmartBlock): Row[] {
  switch (block.type) {
    case 'comparison':
      return block.rows.map((r) => Object.fromEntries(block.columns.map((c, j) => [plainText(c.label), plainText(r.cells[j])])));
    case 'chart':
      return block.points.map((p) => ({
        [plainText(block.x.label)]: plainText(p.x),
        ...Object.fromEntries(block.series.map((s, k) => [plainText(s.label), plainText(p.cells[k] ?? '')])),
      }));
    case 'verification':
      // The same words as the card: "out.txt" and "File exists", not "file_exists out.txt" and "file_exists".
      return block.checks.map(({ label, kind, status, excerpt, checked_at }) => {
        const words = checkWords({ label, kind });
        return { check: words.label, kind: words.kind ?? '', status, excerpt, checked_at };
      });
    case 'findings':
      return block.items.map(({ severity_text, title, detail, refs }) => ({
        severity: severity_text,
        title,
        detail,
        refs: refs.map((r) => (r.line == null ? r.path : `${r.path}:${r.line}`)).join(' '),
      }));
    case 'cards':
      return block.items.map(({ title, url, description, meta }) => ({ title, url, description, meta: meta.join(' · ') }));
    case 'files':
      // A cut preview says so in its own row, so pasted data never passes a partial preview off as the file.
      return block.items.map(({ name, mime, size_bytes, preview }) => {
        const note = previewNote(preview);
        return { name, type: mime, bytes: size_bytes, ...(note ? { preview: `${note}; Copy data copies the preview only` } : {}) };
      });
    case 'steps':
      return block.items.map(({ text, done, when, owner }) => ({ ...(when != null ? { when } : {}), step: text, ...(owner != null ? { owner } : {}), ...(done != null ? { done } : {}) }));
    case 'pocket':
      // A live thing, not a data set: Show as text and the render-error fallback get its facts in words.
      return pocketRows(block);
    case 'recipe':
      return block.ingredients.map((i) => ({ ...(i.group ? { group: i.group } : {}), ingredient: i.qty ? joinLine(i.qty, i.text) : i.text }));
    default:
      return block.items.map(({ id: _id, ...rest }) => rest as Row);
  }
}

const POCKET_STATE_TEXT = { writing: 'Writing', checking: 'Checking', dry_run_stopped: 'Dry run stopped', ready: 'Ready', live: 'Live', ended: 'Ended' } as const;

function pocketRows(block: Extract<SmartBlock, { type: 'pocket' }>): Row[] {
  const rows: Row[] = [{ what: 'Pocket app', value: block.name }, { what: 'State', value: `${POCKET_STATE_TEXT[block.state]}${block.paused ? ' (paused)' : ''}` }];
  if (block.when) rows.push({ what: 'When', value: block.when });
  if (block.progress) rows.push({ what: 'Progress', value: `${block.progress.done} of ${block.progress.total}` });
  if (block.checks) rows.push({ what: 'Answers checked', value: `${block.checks.matched} of ${block.checks.total}` });
  if (block.live) rows.push({ what: 'Players', value: `${block.live.players} in ${block.live.teams} teams` });
  // The join link is shown only once a dry run passed, the same rule as the QR code.
  const passed = block.state === 'live' || (block.state === 'ready' && block.dry_run?.passed === true);
  const link = passed && block.join ? (block.join.mode === 'wifi' ? block.join.wifi_url : block.join.anywhere_url) : null;
  if (link) rows.push({ what: 'Join link', value: link });
  const teams = block.results?.teams ?? [];
  const places = placesOf(teams);
  teams.forEach((t, i) => rows.push({ what: `${places[i]}. ${t.name}`, value: `${t.points} ${pointWord(t.points)}` }));
  const winner = teams.length ? null : endedWinner(block);
  if (winner) rows.push({ what: 'Winners', value: `${winner.name}, ${winner.points} ${pointWord(winner.points)}` });
  return rows;
}

// Columns that hold data (a name, path, command or link), not the reply's prose: copied as the card shows them.
const DATA_COLUMNS: Partial<Record<SmartBlock['type'], string[]>> = { verification: ['check', 'excerpt'], findings: ['refs'], cards: ['url'], files: ['name'] };
const isData = (block: SmartBlock, row: Row, key: string) =>
  DATA_COLUMNS[block.type]?.includes(key) || (block.type === 'pocket' && key === 'value' && row.what === 'Join link');

// Prose loses its Markdown marks. Data keeps its characters, on one line: a spreadsheet starts a new row at a pasted line
// break, and csvCell only guards the start of a cell, so a later line with a leading "=" would become a formula.
const cell = (v: unknown, data = false) => (v == null ? '' : typeof v === 'string' ? (data ? v.trim().replace(/[\t\r\n]+/g, ' ') : plainText(v)) : String(v));

export function blockCsv(block: SmartBlock): string {
  if (block.type === 'comparison') return comparisonCsv(block);
  const rows = blockRows(block);
  const keys = [...new Set(rows.flatMap((r) => Object.keys(r)))];
  return [keys, ...rows.map((r) => keys.map((k) => cell(r[k], isData(block, r, k))))].map((r) => r.map(csvCell).join(',')).join('\n');
}

const mdCell = (v: unknown) => cell(v).replace(/\|/g, '\\|').replace(/\n/g, ' ');

// A data value whose marks are escaped, so it reads back as written. Left alone: "_" between letters or digits, which is
// never a mark. A link goes in <...>, since an escape inside a bare one would become part of its address ("|" can't be
// escaped there, so it is percent-encoded); "www." is escaped so it isn't taken for a bare link either.
const MD_MARKS = /^https?:\/\/[^\s<>]+$|https?:\/\/[^\s<>|'"`]*[^\s<>|'"`.,;:!?)]|www(?=\.)|[a-z\d]_+(?=[a-z\d])|[\\`*_~[<$|]|&(?=#?\w+;)/gi;
const mdMark = (m: string) => {
  if (m.length === 1) return `\\${m}`;
  if (m.endsWith('_') && !m.includes(':')) return m;
  return /^www$/i.test(m) ? `${m}\\` : `<${m.replace(/\|/g, '%7C')}>`;
};
const mdData = (v: unknown) => cell(v, true).replace(MD_MARKS, mdMark);

// A check's time reads as on the card here; CSV and JSON keep the ISO time.
const mdValue = (block: SmartBlock, row: Row, key: string) =>
  isData(block, row, key) ? mdData(row[key]) : mdCell(key === 'checked_at' ? formatWhen(row[key] as string | null) : row[key]);

export function blockMarkdown(block: SmartBlock, done?: Set<string>): string {
  if (block.type === 'steps') return stepsMarkdown(block, done);
  // As the reply wrote it, at its own servings.
  if (block.type === 'recipe') return recipeMarkdown(block, block.serves ?? 1);
  const rows = blockRows(block);
  const keys = [...new Set(rows.flatMap((r) => Object.keys(r)))];
  const table = [
    `| ${keys.map(mdCell).join(' | ')} |`,
    `| ${keys.map(() => '---').join(' | ')} |`,
    ...rows.map((r) => `| ${keys.map((k) => mdValue(block, r, k)).join(' | ')} |`),
  ].join('\n');
  const head = block.title ? `**${plainText(block.title)}**\n\n` : '';
  const tail = block.type === 'verification' || block.type === 'chart' ? (block.summary ? `\n\n${block.summary}` : '') : '';
  return head + table + tail;
}

/** The block as checked, without internal ids, for pasting into other tools. */
export const blockJson = (block: SmartBlock) => JSON.stringify(block, null, 2);

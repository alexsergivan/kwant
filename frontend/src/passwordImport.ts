// Import from a browser: the CSV file Chrome, Edge, Brave, Opera, Vivaldi, Firefox or Safari
// exports of its saved passwords, read in the page only. The file is never uploaded or stored: its
// text is parsed here, the preview carries only sites and usernames, and the passwords leave the
// page once, in the person-only import call (passwordsApi.importLogins). Nothing here logs, and
// nothing here touches localStorage or sessionStorage. Callers drop the plan after import or cancel.

import { originFromInput, originLabel } from './savedPasswords';

/** Which browser family wrote the file, by its header row. */
export type ImportFormat = 'chrome' | 'firefox' | 'safari';

export const FORMAT_LABEL: Record<ImportFormat, string> = {
  chrome: 'Chrome, Edge or Brave',
  firefox: 'Firefox',
  safari: 'Safari',
};

/** One login to send to the server. The only shape that carries a password. */
export interface ImportLogin {
  origin: string;
  username: string;
  password: string;
}

/** A row the preview may show: never a password. */
export interface ImportRowView {
  origin: string;
  site: string;
  username: string;
}

export type UnusableReason = 'no-password' | 'app' | 'not-web' | 'no-address';

export const UNUSABLE_TEXT: Record<UnusableReason, string> = {
  'no-password': 'No password',
  app: 'An app login, not a web address',
  'not-web': 'An app login, not a web address',
  'no-address': 'No web address',
};

export interface UnusableRow {
  site: string;
  username: string;
  reason: UnusableReason;
}

export interface DuplicateRow extends ImportRowView {
  /** `saved`: already in saved passwords (never overwritten). `file`: an earlier row of the file. */
  where: 'saved' | 'file';
}

export interface ImportPlan {
  format: ImportFormat;
  /** Rows after the header, blank lines not counted. */
  rows: number;
  toAdd: ImportLogin[];
  duplicates: DuplicateRow[];
  unusable: UnusableRow[];
  /** Safari rows with a one-time code (OTPAuth): the code is never imported, the login is. */
  otpIgnored: number;
}

export type ImportProblem = 'empty' | 'unknown-format' | 'too-big' | 'unreadable';

/** Bold lead + the rest, as the design shows them. */
export const IMPORT_PROBLEM_TEXT: Record<ImportProblem, [string, string]> = {
  empty: ['This export has no logins in it.', 'If your browser shows saved passwords, export them again and choose the new file.'],
  'unknown-format': [
    'This isn’t a browser password export.',
    'It doesn’t look like an export from Chrome, Edge, Brave, Opera, Vivaldi, Firefox or Safari. Export again from one of them, then choose the new file.',
  ],
  'too-big': ['Couldn’t read this file.', 'Choose the CSV file your browser exported. A password export is a small text file, usually under 1 MB.'],
  unreadable: ['Couldn’t read this file.', 'Choose the CSV file your browser exported. A password export is a small text file, usually under 1 MB.'],
};

export class ImportFileError extends Error {
  constructor(public problem: ImportProblem) {
    super(IMPORT_PROBLEM_TEXT[problem].join(' '));
  }
}

/** Larger than any real export; a guard against picking the wrong file. */
export const MAX_FILE_BYTES = 5 * 1024 * 1024;
/** The most logins one import takes (the server's cap). A bigger export is imported again for the rest. */
export const IMPORT_MAX = 2000;
/**
 * Logins per import call. Small, so each call is short (Bitwarden saves and syncs one login at a
 * time), the card can show progress, and a failure loses at most one batch's worth of certainty.
 */
export const IMPORT_BATCH = 100;

/**
 * RFC 4180 CSV: quoted fields, commas and doubled quotes and newlines inside quotes, CRLF or LF,
 * a UTF-8 BOM. Fully blank lines are dropped. A quote opens a quoted field only at the field's start;
 * anywhere else it is a plain character, so a stray quote can't swallow the rows after it. A quoted
 * field still open at the end of the file is an unreadable file, never a silently merged login.
 */
export function parseCsv(text: string): string[][] {
  const src = text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
  const rows: string[][] = [];
  let row: string[] = [];
  let field = '';
  let quoted = false;
  let fieldHadQuotes = false;
  let i = 0;
  const endRow = () => {
    row.push(field);
    fieldHadQuotes = false;
    if (!(row.length === 1 && row[0] === '')) rows.push(row);
    row = [];
    field = '';
  };
  while (i < src.length) {
    const c = src[i];
    if (quoted) {
      if (c === '"') {
        if (src[i + 1] === '"') {
          field += '"';
          i += 2;
          continue;
        }
        quoted = false;
        i += 1;
        continue;
      }
      field += c;
      i += 1;
      continue;
    }
    if (c === '"' && field === '' && !fieldHadQuotes) {
      quoted = true;
      fieldHadQuotes = true;
    } else if (c === ',') {
      row.push(field);
      field = '';
      fieldHadQuotes = false;
    } else if (c === '\r') {
      if (src[i + 1] === '\n') i += 1;
      endRow();
    } else if (c === '\n') {
      endRow();
    } else {
      field += c;
    }
    i += 1;
  }
  if (quoted) throw new ImportFileError('unreadable');
  if (field !== '' || row.length > 0 || fieldHadQuotes) endRow();
  return rows;
}

interface Columns {
  format: ImportFormat;
  url: number;
  username: number;
  password: number;
  otp: number;
}

/** The format and its columns, by the header row's names; null for any other file. */
export function detectFormat(header: string[]): Columns | null {
  const names = header.map((h) => h.trim().toLowerCase());
  const at = (n: string) => names.indexOf(n);
  const url = at('url');
  const username = at('username');
  const password = at('password');
  if (url < 0 || username < 0 || password < 0) return null;
  if (at('httprealm') >= 0 && at('guid') >= 0) return { format: 'firefox', url, username, password, otp: -1 };
  if (at('title') >= 0 && at('otpauth') >= 0) return { format: 'safari', url, username, password, otp: at('otpauth') };
  if (at('name') >= 0) return { format: 'chrome', url, username, password, otp: -1 };
  return null;
}

/** Why a row's address can't be used, or its origin. */
function originOf(raw: string): { origin: string } | { reason: UnusableReason } {
  const v = raw.trim();
  if (!v) return { reason: 'no-address' };
  const scheme = /^([a-z][a-z0-9+.-]*):/i.exec(v)?.[1]?.toLowerCase();
  if (scheme === 'android' || scheme === 'ios-app') return { reason: 'app' };
  if (scheme && scheme !== 'http' && scheme !== 'https' && /^[a-z][a-z0-9+.-]*:\/\//i.test(v)) return { reason: 'not-web' };
  const origin = originFromInput(v);
  return origin ? { origin } : { reason: 'not-web' };
}

/** A short label for a row that can't be used: its address, or what the person can recognise. */
function siteOf(raw: string): string {
  const v = raw.trim();
  if (!v) return '';
  const label = originFromInput(v);
  if (label) return originLabel(label);
  return v.length > 60 ? `${v.slice(0, 59)}…` : v;
}

const key = (origin: string, username: string) => `${origin}\n${username}`;

/**
 * The export's text → what an import would do. `saved` is what's already saved here (origin and
 * username); a match is skipped, never overwritten. Within the file the first row wins.
 */
export function planImport(text: string, saved: ReadonlyArray<{ origin: string; username: string }>): ImportPlan {
  if (!text.replace(/^﻿/, '').trim()) throw new ImportFileError('empty');
  const rows = parseCsv(text);
  const cols = rows.length ? detectFormat(rows[0]) : null;
  if (!cols) throw new ImportFileError('unknown-format');
  if (rows.slice(1).every((r) => r.every((f) => f.trim() === ''))) throw new ImportFileError('empty');
  const seen = new Set(saved.map((s) => key(originFromInput(s.origin) ?? s.origin, s.username.trim())));
  const inFile = new Set<string>();
  const plan: ImportPlan = { format: cols.format, rows: 0, toAdd: [], duplicates: [], unusable: [], otpIgnored: 0 };
  for (const r of rows.slice(1)) {
    if (r.every((f) => f.trim() === '')) continue;
    plan.rows += 1;
    const rawUrl = r[cols.url] ?? '';
    const username = (r[cols.username] ?? '').trim();
    const password = r[cols.password] ?? '';
    if (cols.otp >= 0 && (r[cols.otp] ?? '').trim()) plan.otpIgnored += 1;
    const o = originOf(rawUrl);
    if ('reason' in o) {
      plan.unusable.push({ site: siteOf(rawUrl), username, reason: o.reason });
      continue;
    }
    if (!password) {
      plan.unusable.push({ site: originLabel(o.origin), username, reason: 'no-password' });
      continue;
    }
    const k = key(o.origin, username);
    const view = { origin: o.origin, site: originLabel(o.origin), username };
    if (seen.has(k)) {
      plan.duplicates.push({ ...view, where: 'saved' });
      continue;
    }
    if (inFile.has(k)) {
      plan.duplicates.push({ ...view, where: 'file' });
      continue;
    }
    inFile.add(k);
    plan.toAdd.push({ origin: o.origin, username, password });
  }
  return plan;
}

/** The rows the preview lists: sites and usernames only. */
export function previewRows(plan: Pick<ImportPlan, 'toAdd'>): ImportRowView[] {
  return plan.toAdd.map((l) => ({ origin: l.origin, site: originLabel(l.origin), username: l.username }));
}

/** The picked file's text, read in the page. Never sent anywhere as a file. */
export function readExportFile(file: Blob): Promise<string> {
  if (file.size > MAX_FILE_BYTES) return Promise.reject(new ImportFileError('too-big'));
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => (typeof reader.result === 'string' ? resolve(reader.result) : reject(new ImportFileError('unreadable')));
    reader.onerror = () => reject(new ImportFileError('unreadable'));
    reader.readAsText(file, 'utf-8');
  });
}

/** The server's answer to one import call, summed over the batches. */
export interface ImportResult {
  added: number;
  skipped_duplicates: number;
  failed: { origin: string; username: string; why: string }[];
}

export function parseImportResult(raw: unknown): ImportResult {
  const o = raw && typeof raw === 'object' ? (raw as Record<string, unknown>) : {};
  const n = (v: unknown) => (typeof v === 'number' && Number.isFinite(v) ? v : 0);
  const s = (v: unknown) => (typeof v === 'string' ? v : '');
  const failed = Array.isArray(o.failed) ? o.failed : [];
  return {
    added: n(o.added),
    skipped_duplicates: n(o.skipped_duplicates),
    failed: failed
      .filter((f): f is Record<string, unknown> => !!f && typeof f === 'object')
      .map((f) => ({ origin: s(f.origin), username: s(f.username), why: s(f.why) })),
  };
}

export function batches<T>(list: readonly T[], size = IMPORT_BATCH): T[][] {
  const out: T[][] = [];
  for (let i = 0; i < list.length; i += size) out.push(list.slice(i, i + size));
  return out;
}

/** What an import ended with. `error` is set when a batch failed; `notSent` logins were not tried. */
export interface ImportOutcome extends ImportResult {
  error: string | null;
  /** What the failing call threw, for the panel to tell a locked vault from a server error. */
  cause?: unknown;
  notSent: number;
}

/**
 * Sends the plan's logins in batches and sums the answers. Stops at the first batch that fails,
 * so a locked vault or a lost token doesn't repeat the same error for every batch.
 */
export async function importLogins(
  sandboxId: string,
  logins: readonly ImportLogin[],
  send: (sandboxId: string, batch: ImportLogin[]) => Promise<unknown>,
  onProgress?: (done: number, total: number) => void,
  size = IMPORT_BATCH,
): Promise<ImportOutcome> {
  const out: ImportOutcome = { added: 0, skipped_duplicates: 0, failed: [], error: null, notSent: 0 };
  let done = 0;
  for (const batch of batches(logins, size)) {
    if (out.error) {
      out.notSent += batch.length;
      continue;
    }
    try {
      const r = parseImportResult(await send(sandboxId, batch));
      out.added += r.added;
      out.skipped_duplicates += r.skipped_duplicates;
      out.failed.push(...r.failed);
    } catch (e) {
      out.error = e instanceof Error && e.message ? e.message : 'Couldn’t import those passwords.';
      out.cause = e;
      out.notSent += batch.length;
    }
    done += batch.length;
    onProgress?.(Math.min(done, logins.length), logins.length);
  }
  return out;
}

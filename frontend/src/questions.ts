// Ask-user: an agent's one-tap question in a chat (batch 2 / C).
import { request } from './threads';
import { StandingOffer, StandingYes, parseOffer, parseStanding } from './standingYes';

export type QuestionStatus = 'open' | 'answered' | 'cancelled';

export interface Question {
  id: string;
  kwant_id: string;
  channel_id: string | null;
  direct_kwant_id: string | null;
  thread_id: string | null;
  /** The turn that asked; it may have ended since (then an answer starts a new turn). */
  turn_id: string | null;
  question: string;
  choices: string[];
  status: QuestionStatus;
  answer: string | null;
  message_id: string | null;
  created_at: string;
  answered_at: string | null;
  /** Where it was answered when not in kwant ("telegram"); null or absent when answered here. */
  answered_via?: string | null;
  /** Why kwant closed it ("channel_archived"); null when the person did, absent from an older server. */
  closed_reason?: string | null;
}

/** `meta` of the card message. */
export interface QuestionMeta {
  kind: 'ask_user';
  question_id: string;
  question: string;
  choices: string[];
  status: QuestionStatus;
  answer: string | null;
  /** Why only the person can answer (decide-first); null on older cards. */
  why_you?: string | null;
  /** What the bot already tried; null on older cards. */
  checked?: string | null;
  /** Not from the server's meta: the text of the answer message the chat folded into this card. `answer` keeps only its first ANSWER_MAX characters. */
  saved_answer?: string;
  /** Where it was answered when not in kwant ("telegram"). */
  answered_via?: string | null;
  /** Why kwant closed it ("channel_archived"). */
  closed_reason?: string | null;
  /** yes-once-for-the-same-update, all three null from an older server. `offer`: kwant's own extra choice, for an open card only. */
  offer?: StandingOffer | null;
  /** The standing yes this card's answer gave. */
  standing?: StandingYes | null;
  /** Why it asks although a standing yes covers it, ready to show. */
  asks_anyway?: string | null;
}

/** What the person answers with. `always`: also "don't ask again", only with the choice an {@link StandingOffer} names. */
export type Answer = { choice: number; always?: true } | { text: string };

export const ANSWER_MAX = 2000;

/** How an answer went: an error message, or `stillOpen` when it picked neither choice of a review's card (a question, "wait"). */
export type AnswerOutcome = string | { stillOpen: boolean } | void;

/** Message `meta` comes as a JSON string (or, from some paths, already parsed). */
export function parseMetaObject(raw: unknown): Record<string, unknown> | null {
  if (!raw) return null;
  if (typeof raw === 'object') return raw as Record<string, unknown>;
  if (typeof raw !== 'string') return null;
  try {
    const v = JSON.parse(raw);
    return v && typeof v === 'object' && !Array.isArray(v) ? v : null;
  } catch {
    return null;
  }
}

export function parseQuestionMeta(raw: unknown): QuestionMeta | null {
  const m = parseMetaObject(raw);
  if (!m || m.kind !== 'ask_user' || typeof m.question_id !== 'string' || typeof m.question !== 'string') return null;
  const choices = Array.isArray(m.choices) ? m.choices.filter((c): c is string => typeof c === 'string') : [];
  const status: QuestionStatus = m.status === 'answered' || m.status === 'cancelled' ? m.status : 'open';
  return {
    kind: 'ask_user',
    question_id: m.question_id,
    question: m.question,
    choices,
    status,
    answer: typeof m.answer === 'string' ? m.answer : null,
    why_you: typeof m.why_you === 'string' ? m.why_you : null,
    checked: typeof m.checked === 'string' && m.checked.trim() ? m.checked.trim() : null,
    answered_via: typeof m.answered_via === 'string' ? m.answered_via : null,
    closed_reason: typeof m.closed_reason === 'string' ? m.closed_reason : null,
    offer: parseOffer(m.offer, choices.length),
    standing: parseStanding(m.standing),
    asks_anyway: asksAnyway(m.asks_anyway),
  };
}

const asksAnyway = (raw: unknown): string | null => {
  const text = parseMetaObject(raw)?.text;
  return typeof text === 'string' && text.trim() ? text.trim() : null;
};

/**
 * What the card says when kwant can't save "don't ask again" (any more), else null. It comes as a 409 like a question
 * answered elsewhere, but it answered nothing: unless the question was closed meanwhile, its card stays open.
 */
export const standingYesRefused = (err: unknown): string | null =>
  err instanceof Error && (err as { code?: unknown }).code === 'standing_yes_refused' ? err.message : null;

/**
 * 14c: an answer shows once. Answering on a card saves the answer as the person's message with
 * `meta = {kind: "question_answer", question_id}` (kept for the bots' history). When that question's
 * card is among `messages`, the card already says "You answered: …", so the message isn't drawn as
 * its own bubble. When the card isn't loaded (an older page), the bubble stays; a message typed in
 * the composer carries no such meta and always stays.
 */
export function foldedAnswerIds(messages: ReadonlyArray<{ id: string; meta?: unknown }>): Set<string> {
  const cards = new Set<string>();
  const answers: Array<[string, string]> = [];
  for (const m of messages) {
    const meta = m.meta ? parseMetaObject(m.meta) : null;
    if (!meta || typeof meta.question_id !== 'string') continue;
    if (meta.kind === 'ask_user') cards.add(meta.question_id);
    else if (meta.kind === 'question_answer') answers.push([m.id, meta.question_id]);
  }
  return new Set(answers.filter(([, q]) => cards.has(q)).map(([id]) => id));
}

/**
 * search-lands-on-the-answer-card: the message to scroll to for `id`. A folded answer ({@link foldedAnswerIds}) has no
 * row of its own, so it is its question's card; any other message is itself.
 */
export function answerCardId(messages: ReadonlyArray<{ id: string; meta?: unknown }>, id: string): string {
  const meta = parseMetaObject(messages.find((m) => m.id === id)?.meta);
  if (meta?.kind !== 'question_answer' || typeof meta.question_id !== 'string') return id;
  const card = messages.find((m) => {
    const q = m.meta ? parseMetaObject(m.meta) : null;
    return q?.kind === 'ask_user' && q.question_id === meta.question_id;
  });
  return card?.id ?? id;
}

/** The saved text of each folded answer (`folded`: {@link foldedAnswerIds}) by question id, for its card to show. */
export function foldedAnswerTexts(messages: ReadonlyArray<{ id: string; text: string; meta?: unknown }>, folded: ReadonlySet<string>): Map<string, string> {
  const texts = new Map<string, string>();
  for (const m of messages) {
    const q = folded.has(m.id) ? parseMetaObject(m.meta)?.question_id : null;
    if (typeof q === 'string') texts.set(q, m.text);
  }
  return texts;
}

/** The whole typed answer when the question kept only its beginning (an answer from Telegram or email can be longer), else null. */
export const longerAnswer = (kept: string | null, saved: string | null | undefined): string | null =>
  kept && saved && saved.length > kept.length && saved.startsWith(kept) ? saved : null;

/** The closed card's line: "You picked <choice>" for a choice, "You answered:" before typed words. */
export function answeredLine(answer: string | null | undefined, choices: readonly string[]): { lead: string; text: string | null } {
  if (!answer) return { lead: 'Answered', text: null };
  if (choices.includes(answer)) return { lead: `You picked ${answer}`, text: null };
  return { lead: 'You answered:', text: answer };
}

/** The chat a question lives in: the thread, else the channel, else the agent's direct chat. */
export const questionContextId = (q: Pick<Question, 'thread_id' | 'channel_id' | 'direct_kwant_id'>) =>
  q.thread_id || q.channel_id || q.direct_kwant_id || null;

/** Card state: the live record from `question_updated` wins over the (possibly stale) message meta. */
export function questionView(meta: QuestionMeta, live?: Question | null): QuestionMeta {
  if (!live || live.id !== meta.question_id) return meta;
  return {
    ...meta,
    status: live.status,
    answer: live.answer,
    choices: live.choices.length ? live.choices : meta.choices,
    answered_via: live.answered_via ?? meta.answered_via ?? null,
    closed_reason: live.closed_reason ?? meta.closed_reason ?? null,
  };
}

/** Keeps the latest known record per question. */
export function applyQuestion(map: Record<string, Question>, q: Question): Record<string, Question> {
  const prev = map[q.id];
  // The same state again changes nothing, unless it brings the reason it was closed for.
  if (prev && prev.status === q.status && prev.answer === q.answer && (!q.closed_reason || prev.closed_reason === q.closed_reason)) return map;
  // A closed question never reopens (a late, out-of-order "open" event loses).
  if (prev && prev.status !== 'open' && q.status === 'open') return map;
  return { ...map, [q.id]: q };
}

export function hydrateQuestions(list: Question[]): Record<string, Question> {
  const out: Record<string, Question> = {};
  for (const q of list) out[q.id] = q;
  return out;
}

/** Open questions per chat, newest last. */
export function openQuestionsByContext(map: Record<string, Question>): Record<string, Question[]> {
  const out: Record<string, Question[]> = {};
  const open = Object.values(map)
    .filter((q) => q.status === 'open')
    .sort((a, b) => a.created_at.localeCompare(b.created_at));
  for (const q of open) {
    const ctx = questionContextId(q);
    if (ctx) (out[ctx] ??= []).push(q);
  }
  return out;
}

/** The newest open question an agent asked, e.g. to open from a notification. */
export function latestOpenQuestion(map: Record<string, Question>, kwantId: string): Question | null {
  let best: Question | null = null;
  for (const q of Object.values(map)) if (q.kwant_id === kwantId && q.status === 'open' && (!best || q.created_at > best.created_at)) best = q;
  return best;
}

/** Turn ids that are paused on a question (not working, just waiting for the person). */
export function turnsAwaitingAnswer(map: Record<string, Question>): Set<string> {
  const out = new Set<string>();
  for (const q of Object.values(map)) if (q.status === 'open' && q.turn_id) out.add(q.turn_id);
  return out;
}

/** A typed answer's length as the server counts it: trimmed, whole characters (an emoji is one, not two). */
export const answerLength = (text: string) => Array.from(text.trim()).length;

/** Problem with a typed answer, or null. */
export function answerTextError(text: string): string | null {
  if (!text.trim()) return 'Type an answer or tap a choice.';
  if (answerLength(text) > ANSWER_MAX) return `Answers are at most ${ANSWER_MAX} characters.`;
  return null;
}

const enc = encodeURIComponent;

export const questionsApi = {
  listOpen: () => request<Question[]>('GET', '/api/questions?status=open'),
  /** archived-channel-quiet D1: a chat's cancelled questions, to tell the archive's close from a skip after a reload. */
  listCancelledIn: (contextId: string) => request<Question[]>('GET', `/api/questions?status=cancelled&context_id=${enc(contextId)}`),
  get: (id: string) => request<{ question: Question; waiting: boolean }>('GET', `/api/questions/${enc(id)}`),
  answer: (id: string, a: Answer) =>
    request<{ question: Question; resumed: 'turn' | 'new_turn' }>('POST', `/api/questions/${enc(id)}/answer`, a),
  cancel: (id: string) => request<Question>('POST', `/api/questions/${enc(id)}/cancel`),
};

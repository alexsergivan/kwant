// santa-public v2: the Secret Santa host view (Lin, src/kits/santa host_view): `{api, version, viewer: "host", pocket,
// me: null, view}`. Names and counts only: never a match or a wish list. Every number shown comes from here.
import type { Parse } from '../api';

export interface HostPerson {
  id: string;
  name: string;
  avatar: string;
  looked: boolean;
  gift_ready: boolean;
  locked: boolean;
}

export interface SantaHostView {
  title: string;
  phase: string;
  gift_on?: string;
  budget?: string;
  host_name?: string;
  expected?: number;
  /** "scheduled" | "never" | "skipped" | "shown" */
  reveal: string;
  reveal_at?: string;
  people: HostPerson[];
  waiting_for: string[];
  keep_apart: [string, string][];
  drawn_at?: string;
  revealed_at?: string;
  draw: { can_draw: boolean; blocked: { code: string; message: string } | null; overdue: boolean };
  needs_you: boolean;
  counts: { joined: number; looked: number; gifts_ready: number };
  ended: boolean;
}

type O = Record<string, unknown>;
const obj = (v: unknown): O | undefined => (v && typeof v === 'object' && !Array.isArray(v) ? (v as O) : undefined);
const str = (v: unknown): string | undefined => (typeof v === 'string' ? v : undefined);
const num = (v: unknown): number | undefined => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : undefined);

export const santaHostFrom: Parse<SantaHostView> = (json) => {
  const j = obj(json);
  const p = obj(j?.pocket);
  const v = obj(j?.view);
  if (!j || !p || !v || (j.viewer !== undefined && j.viewer !== 'host')) return undefined;
  const f = obj(v.facts) ?? v;
  const people = (Array.isArray(v.people) ? v.people : [])
    .map(obj)
    .filter((x): x is O => !!x && typeof x.id === 'string' && typeof x.name === 'string')
    .map((x) => ({ id: x.id as string, name: x.name as string, avatar: str(x.avatar) ?? '', looked: x.looked === true, gift_ready: x.gift_ready === true, locked: x.locked === true }));
  const pair = (x: unknown): [string, string] | undefined => {
    if (Array.isArray(x) && x.length === 2 && typeof x[0] === 'string' && typeof x[1] === 'string') return [x[0], x[1]];
    const o = obj(x);
    return typeof o?.a === 'string' && typeof o.b === 'string' ? [o.a, o.b] : undefined;
  };
  const d = obj(v.draw);
  const b = obj(d?.blocked);
  const c = obj(v.counts);
  const state = str(p.state) ?? '';
  return {
    version: num(j.version),
    view: {
      title: str(p.title) ?? '',
      phase: str(f.phase) ?? 'collecting',
      gift_on: str(f.gift_on),
      budget: str(f.budget)?.trim() || undefined,
      host_name: str(f.host_name),
      expected: num(f.expected),
      reveal: str(f.reveal) ?? 'scheduled',
      reveal_at: str(f.reveal_at),
      people,
      waiting_for: (Array.isArray(v.waiting_for) ? v.waiting_for : []).filter((x): x is string => typeof x === 'string'),
      keep_apart: (Array.isArray(v.keep_apart) ? v.keep_apart : []).map(pair).filter((x): x is [string, string] => !!x),
      drawn_at: str(v.drawn_at),
      revealed_at: str(v.revealed_at),
      draw: { can_draw: d?.can_draw === true, blocked: b && typeof b.message === 'string' ? { code: str(b.code) ?? '', message: b.message } : null, overdue: d?.overdue === true },
      needs_you: v.needs_you === true,
      counts: { joined: num(c?.joined) ?? people.length, looked: num(c?.looked) ?? 0, gifts_ready: num(c?.gifts_ready) ?? 0 },
      ended: state === 'ended',
    },
  };
};

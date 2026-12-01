// santa-public: the organizer's side of the kwant-santa Worker (Lin's contract, guest-impl.md "Organizer side").
// The organizer key travels only as `Authorization: Bearer <key>` on /api/santa/<code>/host/*: never in a query, a
// cookie or a body. Same origin, no credentials sent with these calls (the guest seat cookie is not needed here).

export type HostFetch = (input: string, init?: RequestInit) => Promise<Response>;

export interface HostPerson {
  id: string;
  name: string;
  avatar: string;
}

export interface HostView {
  facts: {
    phase: 'collecting' | 'drawn' | 'revealed' | string;
    gift_on?: string;
    budget?: string;
    host_name?: string;
    reveal?: string;
    reveal_at?: string;
    joined: number;
    expected?: number;
  };
  people: HostPerson[];
  keep_apart: [string, string][];
  drawn_at?: string;
  revealed_at?: string;
  draw: { can_draw: boolean; blocked: { code: string; message: string } | null };
  counts: { joined: number; gifts_ready: number };
}

export interface HostState {
  version?: number;
  title: string;
  state: string;
  expires_at?: string;
  max_players?: number;
  view: HostView;
}

export type HostReply<T> = { ok: true; value?: T } | { ok: false; status: number; error?: string; message?: string; retry_at?: string };

export interface Created {
  code: string;
  host_key: string;
}

export interface NewGroup {
  title: string;
  host_name: string;
  budget?: string;
  gift_on: string;
  reveal: boolean;
}

const obj = (v: unknown): Record<string, unknown> | undefined => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : undefined);
const str = (v: unknown): string | undefined => (typeof v === 'string' ? v : undefined);
const num = (v: unknown): number | undefined => (typeof v === 'number' && Number.isFinite(v) ? v : undefined);

/** Reads the Worker's host envelope `{api, version, pocket, me: null, view}`. Anything else is not a state. */
export function hostFrom(json: unknown): HostState | undefined {
  const j = obj(json);
  const p = obj(j?.pocket);
  const v = obj(j?.view);
  const f = obj(v?.facts) ?? v;
  if (!p || !v || !f) return undefined;
  const people = (Array.isArray(v.people) ? v.people : [])
    .map(obj)
    .filter((x): x is Record<string, unknown> => !!x && typeof x.id === 'string' && typeof x.name === 'string')
    .map((x) => ({ id: x.id as string, name: x.name as string, avatar: str(x.avatar) ?? '' }));
  const pairs = (Array.isArray(v.keep_apart) ? v.keep_apart : []).filter(
    (x): x is [string, string] => Array.isArray(x) && x.length === 2 && typeof x[0] === 'string' && typeof x[1] === 'string',
  );
  const d = obj(v.draw);
  const b = obj(d?.blocked);
  const c = obj(v.counts);
  return {
    version: num(j?.version),
    title: str(p.title) ?? '',
    state: str(p.state) ?? '',
    expires_at: str(p.expires_at),
    max_players: num(p.max_players),
    view: {
      facts: {
        phase: str(f.phase) ?? 'collecting',
        gift_on: str(f.gift_on),
        budget: str(f.budget),
        host_name: str(f.host_name),
        reveal: str(f.reveal),
        reveal_at: str(f.reveal_at),
        joined: num(f.joined) ?? people.length,
        expected: num(f.expected),
      },
      people,
      keep_apart: pairs,
      drawn_at: str(v.drawn_at),
      revealed_at: str(v.revealed_at),
      draw: { can_draw: d?.can_draw === true, blocked: b && typeof b.message === 'string' ? { code: str(b.code) ?? '', message: b.message } : null },
      counts: { joined: num(c?.joined) ?? people.length, gifts_ready: num(c?.gifts_ready) ?? 0 },
    },
  };
}

/** `#host=<code>.<key>`: the organizer link's fragment. Never sent to a server, never in a Referer. */
export function hostLinkFrom(hash: string): { code: string; key: string } | undefined {
  const m = /^#host=([A-Za-z0-9_-]{4,64})\.([A-Za-z0-9_-]{16,128})$/.exec(hash.trim());
  return m ? { code: m[1], key: m[2] } : undefined;
}

export const hostHash = (code: string, key: string): string => `#host=${code}.${key}`;

export class HostApi {
  /** The last state version, for `host/state?since=`. */
  version: number | undefined;

  constructor(
    private fetch: HostFetch,
    readonly code: string,
    private key: string,
  ) {}

  private get base(): string {
    return `/api/santa/${encodeURIComponent(this.code)}/host`;
  }

  private async req<T>(path: string, body: unknown, read: (json: unknown) => T | undefined): Promise<HostReply<T>> {
    let res: Response;
    try {
      res = await this.fetch(`${this.base}/${path}`, {
        method: body === undefined ? 'GET' : 'POST',
        credentials: 'omit',
        cache: 'no-store',
        referrerPolicy: 'no-referrer',
        headers: body === undefined ? { Authorization: `Bearer ${this.key}` } : { Authorization: `Bearer ${this.key}`, 'Content-Type': 'application/json' },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
    } catch {
      return { ok: false, status: 0 };
    }
    if (res.status === 204) return { ok: true };
    let json: unknown = {};
    try {
      json = await res.json();
    } catch {
      /* empty */
    }
    if (!res.ok) {
      const e = obj(json);
      return { ok: false, status: res.status, error: str(e?.error), message: str(e?.message), retry_at: str(e?.retry_at) };
    }
    return { ok: true, value: read(json) };
  }

  private takeState = (json: unknown): HostState | undefined => {
    const s = hostFrom(json);
    if (s?.version !== undefined && this.version !== undefined && s.version < this.version) return undefined;
    if (s?.version !== undefined) this.version = s.version;
    return s;
  };

  state = (changed = false) => this.req('state' + (changed && this.version !== undefined ? `?since=${this.version}` : ''), undefined, this.takeState);
  action = (name: string, body?: Record<string, unknown>) => this.req('action', body ? { name, body } : { name }, this.takeState);
  remove = (playerId: string) => this.req('remove', { player_id: playerId }, this.takeState);
  resetPin = (playerId: string) =>
    this.req('reset-pin', { player_id: playerId }, (j) => {
      const o = obj(j);
      return typeof o?.reset_code === 'string' ? { reset_code: o.reset_code, expires_at: str(o.expires_at) } : undefined;
    });
}

/** O1: makes the group. 201 `{code, host_key}`; 400 bad_input; 429 slow_down. */
export async function createGroup(fetch: HostFetch, g: NewGroup): Promise<HostReply<Created>> {
  let res: Response;
  try {
    res = await fetch('/api/santa', {
      method: 'POST',
      credentials: 'omit',
      cache: 'no-store',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(g),
    });
  } catch {
    return { ok: false, status: 0 };
  }
  let json: unknown = {};
  try {
    json = await res.json();
  } catch {
    /* empty */
  }
  const o = obj(json);
  if (!res.ok) return { ok: false, status: res.status, error: str(o?.error), message: str(o?.message), retry_at: str(o?.retry_at) };
  if (typeof o?.code !== 'string' || typeof o.host_key !== 'string') return { ok: false, status: 502, message: 'kwant.si sent back something unexpected. Try again.' };
  return { ok: true, value: { code: o.code, host_key: o.host_key } };
}

/** The organizer's groups on this device: `kw-santa-hosting` = [{code, key, title}]. */
export interface Hosting {
  code: string;
  key: string;
  title: string;
}
export const HOSTING_KEY = 'kw-santa-hosting';

export interface Store {
  getItem(k: string): string | null;
  setItem(k: string, v: string): void;
}

export function readHosting(store: Store | null): Hosting[] {
  try {
    const a = JSON.parse(store?.getItem(HOSTING_KEY) ?? '[]');
    return Array.isArray(a) ? a.filter((x) => x && typeof x.code === 'string' && typeof x.key === 'string').map((x) => ({ code: x.code, key: x.key, title: typeof x.title === 'string' ? x.title : '' })) : [];
  } catch {
    return [];
  }
}

export function saveHosting(store: Store | null, h: Hosting): void {
  try {
    const rest = readHosting(store).filter((x) => x.code !== h.code);
    store?.setItem(HOSTING_KEY, JSON.stringify([h, ...rest].slice(0, 20)));
  } catch {
    /* private mode: the organizer link is the only way back */
  }
}

export function dropHosting(store: Store | null, code: string): void {
  try {
    store?.setItem(HOSTING_KEY, JSON.stringify(readHosting(store).filter((x) => x.code !== code)));
  } catch {
    /* nothing kept */
  }
}

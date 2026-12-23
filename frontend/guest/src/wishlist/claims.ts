// This phone's claims on one wishlist: a claim token (32 lowercase hex, made here and never shown) and the ids it
// claimed. The box keys a claim by sha256(token) and never says whose a claim is, so only this phone can mark "you're
// getting this" and only this token can undo it. Kept in localStorage under kp-wish:<code>; without storage it lasts
// for this visit only.

export type Store = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;

const TOKEN = /^[0-9a-f]{32}$/;
const ID = /^[A-Za-z0-9_-]{1,40}$/;

export function newToken(random: (b: Uint8Array<ArrayBuffer>) => Uint8Array): string {
  const b = random(new Uint8Array(16));
  return Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
}

export class Claims {
  readonly token: string;
  private ids: Set<string>;
  private key: string;

  constructor(code: string, private store: Store | null | undefined, random: (b: Uint8Array<ArrayBuffer>) => Uint8Array) {
    this.key = `kp-wish:${code}`;
    let kept: { t?: unknown; ids?: unknown } = {};
    try {
      kept = JSON.parse(this.store?.getItem(this.key) ?? '{}') ?? {};
    } catch {
      kept = {};
    }
    this.token = typeof kept.t === 'string' && TOKEN.test(kept.t) ? kept.t : newToken(random);
    this.ids = new Set(Array.isArray(kept.ids) ? kept.ids.filter((x): x is string => typeof x === 'string' && ID.test(x)) : []);
    this.save();
  }

  mine(id: string): boolean {
    return this.ids.has(id);
  }

  add(id: string): void {
    this.ids.add(id);
    this.save();
  }

  drop(id: string): void {
    if (this.ids.delete(id)) this.save();
  }

  private save(): void {
    try {
      this.store?.setItem(this.key, JSON.stringify({ t: this.token, ids: [...this.ids] }));
    } catch {
      /* private mode or full: this visit still works */
    }
  }
}

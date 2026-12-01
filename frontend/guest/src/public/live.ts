// santa-public: the kwant.si transport. The public Secret Santa runs on a free Cloudflare Worker (100k requests a
// day for everyone), so the page never opens a WebSocket and never polls every 2 s. It asks for state when it opens,
// when the phone comes back to the page (focus, visibility, online, pageshow: main.ts calls `now`), after its own
// actions (their replies carry the state), and at most every 60 s while the page is visible and `waiting()` says a
// change can come from someone else (before the draw). Once the match is shown nothing runs on a timer.
// Same shape as ../api.ts Live, so SantaApp drives either one.
import type { Api, Env } from '../api';

export const PUBLIC_POLL_MS = 60_000;

export type PublicEnv = Env & { visible?: () => boolean };

export class PublicLive<V> {
  isAway = false;
  private timer = 0;
  private stopped = true;
  private busy = false;
  private tries = 0;

  constructor(
    private env: PublicEnv,
    private api: Api<V>,
    private on: {
      view: (v: V) => void;
      away: (nextSecs: number, tries: number) => void;
      back: () => void;
      gone: (status: number, error?: string) => void;
    },
    /** True while something worth a timed look can change: before the draw, or while kwant.si is unreachable. */
    private waiting: () => boolean,
    readonly pollMs = PUBLIC_POLL_MS,
  ) {}

  /** The caller already holds a fresh state (join, rejoin, the first `state`): only the timer starts. */
  start(): void {
    this.stopped = false;
    this.schedule();
  }

  stop(): void {
    this.stopped = true;
    this.env.clearTimeout(this.timer);
  }

  /** Focus, visibility, online, "Try now": one `state` right away. */
  now(): void {
    if (this.stopped) return;
    this.env.clearTimeout(this.timer);
    void this.ask(!this.isAway);
  }

  /** Called after the page drew a new view, so the timer follows the screen (off once the match shows). */
  reschedule(): void {
    if (!this.stopped && !this.busy) this.schedule();
  }

  private visible(): boolean {
    return this.env.visible ? this.env.visible() : true;
  }

  private schedule(): void {
    this.env.clearTimeout(this.timer);
    if (this.stopped || !(this.isAway || this.waiting())) return;
    this.timer = this.env.setTimeout(() => {
      // A hidden page asks nothing; coming back calls `now`.
      if (this.visible()) void this.ask(!this.isAway);
    }, this.pollMs);
  }

  private async ask(changed: boolean): Promise<void> {
    if (this.busy || this.stopped) return;
    this.busy = true;
    const r = await this.api.state(changed);
    this.busy = false;
    if (this.stopped) return;
    if (r.ok) {
      this.tries = 0;
      if (this.isAway) {
        this.isAway = false;
        this.on.back();
      }
      if (r.view) this.on.view(r.view);
      this.schedule();
    } else if (r.status === 0 || r.status >= 500 || r.status === 429) {
      this.tries++;
      this.isAway = true;
      this.on.away(this.pollMs / 1000, this.tries);
      this.schedule();
    } else this.on.gone(r.status, r.error);
  }
}

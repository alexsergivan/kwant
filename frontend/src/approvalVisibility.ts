// Keeps a waiting approval card's Deny / Allow buttons on screen above the composer.

/** How close to the bottom (px) still counts as "following the chat". */
export const STICK_THRESHOLD = 80;

/** `leaving`: room (px) at the end of the chat that goes as soon as it follows its bottom (the "needs you" strip's). */
export const isNearBottom = (el: { scrollHeight: number; scrollTop: number; clientHeight: number }, leaving = 0) =>
  el.scrollHeight - el.scrollTop - el.clientHeight - leaving < STICK_THRESHOLD;

/**
 * Whether the chat keeps following its bottom after a scroll event.
 * - Following, it stays following unless the view moved up. Content that grows under a pinned view (a card's
 *   details arriving) can fire a scroll event that measures the taller page before it is re-pinned: no move, so it
 *   still follows. A move up while still exactly at the bottom is content shrinking under it (a clamp), not reading.
 * - chat-scroll-holds-place: any other move up stops following, also within STICK_THRESHOLD of the bottom (a 20 px
 *   wheel step used to count as following, so the next streamed word pulled the reader back down).
 * - Reading, it follows again only at the very bottom, or when the person's own scroll (`user`) moves down into
 *   STICK_THRESHOLD. A move made by the page (the chat holding the reader's place, the browser's scroll anchoring)
 *   never starts following.
 * - `resized`: the chat's box changed size since the last scroll event (a phone turned, a window resized). Its text wraps
 *   anew and the browser moves the view up to hold a row in place: not reading. The person's own scroll still stops it.
 * `user` defaults to true (a scroll with no known source counts as the person's); `atBottom` to `gap <= 2`.
 */
export const nextFollowing = (
  wasFollowing: boolean,
  s: { nearBottom: boolean; scrollTop: number; lastScrollTop: number; user?: boolean; atBottom?: boolean; resized?: boolean },
): boolean => {
  const user = s.user ?? true;
  const atBottom = s.atBottom ?? false;
  if (s.scrollTop < s.lastScrollTop - 1) return wasFollowing && (atBottom || !!s.resized) && !user;
  if (wasFollowing || atBottom) return true;
  return user && s.nearBottom && s.scrollTop > s.lastScrollTop + 1;
};

/**
 * a-press-in-the-chat-is-never-lost: whether a change of the chat's box (`saw`: its size, each time it is looked at) is
 * still settling. A turned phone also changes between the narrow and the wide rows. Those are drawn a frame after the
 * new box, and the browser then moves the view up once more to hold a row in place: that is the turn's too, not someone
 * scrolling up. So a change counts for two more frames (a frame's scroll events come before its callbacks). Frames, not
 * milliseconds: a slow phone needs as many.
 */
export const boxSettling = (nextFrame: (then: () => void) => unknown = (then) => requestAnimationFrame(then)) => {
  let last = '';
  let open = 0;
  return {
    saw(box: string) {
      if (last && box !== last) {
        open += 1;
        nextFrame(() => nextFrame(() => (open -= 1)));
      }
      last = box;
    },
    settling: () => open > 0,
  };
};

/** Distance (px) from the bottom that still counts as being at it (sub-pixel scroll positions, rounding). */
export const AT_BOTTOM = 2;

export const isAtBottom = (el: { scrollHeight: number; scrollTop: number; clientHeight: number }) =>
  el.scrollHeight - el.scrollTop - el.clientHeight <= AT_BOTTOM;

/**
 * strip-holds-still: whether the view moved up only because the chat got shorter: a row settling below its estimate (the
 * browser's scroll anchoring moves the view along), or the "needs you" strip leaving (the end of the chat comes up). The
 * view then moves up by no more than the chat lost. Someone scrolling up moves it further, or loses nothing.
 * strip-follows-its-last-room: `grown` is what rows gained in the same move (px). A row drawn at its estimate for a frame
 * hides that much of what the chat lost: 177 px gone and a row 54 px too tall look like 123.
 */
export const movedByShrinking = (was: { scrollTop: number; scrollHeight: number }, now: { scrollTop: number; scrollHeight: number }, grown = 0): boolean => {
  const up = was.scrollTop - now.scrollTop;
  return up > 1 && up <= was.scrollHeight - now.scrollHeight + grown + 1;
};

/** Keys that scroll the chat when focus is in it or on the page, and which way: 1 up (towards older), -1 down. */
const SCROLL_KEYS: Record<string, 1 | -1> = { PageUp: 1, ArrowUp: 1, Home: 1, PageDown: -1, ArrowDown: -1, End: -1, ' ': -1 };

/**
 * chat-scroll-holds-place: which way the person's own input scrolls the chat, before the scroll happens (a pin in
 * the same frame would otherwise undo it): 'up' to read older messages, 'down', or null (not a scroll).
 * - wheel/trackpad: the sign of deltaY;
 * - touch: the finger moving down the screen scrolls up (dy is this touchmove's clientY minus the last one's);
 * - keys: PageUp/ArrowUp/Home (and Shift+Space) up; PageDown/ArrowDown/End/Space down. Not while typing.
 */
/** chat-scroll-holds-place F1: the person's up-input stops following only when the chat can move up. One that
 *  scrolls nothing (a chat shorter than the screen, or already at the top) makes no scroll event, so nothing would
 *  turn following back on and the next reply would stream out of view. */
export function inputStopsFollowing(dir: 'up' | 'down' | null, scrollTop: number): boolean {
  return dir === 'up' && scrollTop > 0;
}

export function scrollIntent(
  e: { kind: 'wheel'; deltaY: number } | { kind: 'touch'; dy: number } | { kind: 'key'; key: string; shiftKey?: boolean; editable?: boolean },
): 'up' | 'down' | null {
  if (e.kind === 'wheel') return e.deltaY < 0 ? 'up' : e.deltaY > 0 ? 'down' : null;
  if (e.kind === 'touch') return e.dy > 0 ? 'up' : e.dy < 0 ? 'down' : null;
  if (e.editable || e.key.length === 0) return null;
  const k = SCROLL_KEYS[e.key];
  if (!k) return null;
  if (e.key === ' ' && e.shiftKey) return 'up';
  return k === 1 ? 'up' : 'down';
}

/**
 * chat-scroll-holds-place: how far (px) to scroll so the message the reader is looking at stays where it was on
 * screen. `top` is its offset from the scroller's top when the place was taken, at scrollTop `atScrollTop`; `now`
 * is its offset now. 0 when the scroller itself moved since (a scroll the person made, or the browser's own
 * anchoring already did it: that scroll's event takes the place again), or when it moved less than half a pixel.
 */
export function holdPlaceBy(place: { top: number; atScrollTop: number }, now: { top: number; scrollTop: number }): number {
  if (Math.abs(now.scrollTop - place.atScrollTop) > 0.5) return 0;
  const d = now.top - place.top;
  return Math.abs(d) > 0.5 ? d : 0;
}

/**
 * chat-scroll-holds-place: whether 33q's lazy rows (content-visibility: auto) hold still in this engine. Not in WebKit
 * (Safari, the Mac app's WKWebView, iPhone and iPad browsers, WebKitGTK), even where it has scroll anchoring: a row
 * coming on screen is drawn a frame at its 160 px estimate before its real height, and the rows below jump by the
 * difference. Chromium (Chrome, Edge, the Windows app) and Firefox draw it at its real height.
 */
export const lazyRowsHold = (ua: string): boolean => !/AppleWebKit\//.test(ua) || /(Chrome|Chromium|Edg)\//.test(ua);

/** Ids of cards that weren't waiting before. */
export const newApprovalIds = (seen: ReadonlySet<string>, ids: readonly string[]): string[] =>
  ids.filter((id) => !seen.has(id));

/** Whether a box (e.g. the card's button row) lies fully inside the scroll area's visible part. */
/**
 * The part of the stream the person can see: the floating composer (new-look-composer C1) covers its last
 * `composerRoom` px, so a row in that band is not on screen (Rigel F1).
 */
export const streamView = (box: { top: number; bottom: number }, composerRoom: number) => ({
  top: box.top,
  bottom: box.bottom - Math.max(0, composerRoom),
});

export const fullyVisible = (box: { top: number; bottom: number }, view: { top: number; bottom: number }) =>
  box.top >= view.top - 1 && box.bottom <= view.bottom + 1;

/**
 * What to do when the chat's content or size changes while cards wait:
 * - `follow`: the person is following the chat, so keep the bottom (and the newest card's
 *   buttons) in view, also when a card grows after its details arrive or the composer grows;
 * - `notify`: they scrolled up to read, so leave the scroll alone and offer "Approval waiting";
 * - `none`: nothing waits, or its buttons are already on screen.
 */
export function approvalScrollAction(s: { waiting: number; following: boolean; buttonsVisible: boolean }): 'follow' | 'notify' | 'none' {
  if (s.following) return 'follow';
  if (s.waiting === 0 || s.buttonsVisible) return 'none';
  return 'notify';
}

/**
 * isolation-notice-once: which cards stand in for the "needs you" strip, and the room (px) the composer keeps under the
 * chat. The strip comes and goes with a card's Retry while the person scrolls, so the room must not follow the strip:
 * the chat would jump, and the card would move back out of (or into) view. The room is always the one the composer needs
 * at the very bottom of the chat, wherever the reader is: without the strip when the card shows in full down there, with
 * it when newer messages push the card off the top. Pure: the answer depends on the place in the chat alone.
 * Tops and bottoms are from the top of the scroller; `composer` is its height without the strip.
 */
export function roomForCards(s: {
  scroll: { scrollTop: number; scrollHeight: number; clientHeight: number };
  /** The bottom padding the chat has now, and what of it stays clear above the composer. */
  padding: number;
  clear: number;
  composer: number;
  /** The strip's height at the bottom of the chat, when it has something to show there. */
  strip: number;
  /** Every ask in the strip is on one of `cards`, so without them there is no strip. */
  onlyCards: boolean;
  cards: Array<{ id: string; top: number; bottom: number }>;
  following: boolean;
}): { room: number; atBottom: string[]; onScreen: string[] } {
  const { scrollTop, scrollHeight, clientHeight } = s.scroll;
  const fit = (room: number, up: number) =>
    s.cards.filter((c) => fullyVisible({ top: c.top - up, bottom: c.bottom - up }, { top: 0, bottom: clientHeight - room })).map((c) => c.id);
  const fitAtBottom = (room: number) => fit(room, Math.max(0, scrollHeight - s.padding + room + s.clear - clientHeight) - scrollTop);
  let room = s.composer + (s.onlyCards ? 0 : s.strip);
  let atBottom = fitAtBottom(room);
  if (s.onlyCards && atBottom.length < s.cards.length) {
    room = s.composer + s.strip;
    atBottom = fitAtBottom(room);
  }
  // Following the chat, the reader is at the bottom or on the way there.
  const onScreen = fit(room, 0);
  return { room, atBottom, onScreen: s.following ? s.cards.map((c) => c.id).filter((id) => atBottom.includes(id) || onScreen.includes(id)) : onScreen };
}

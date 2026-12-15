// The wishlist's pixel art: the pocket's bot (the Quizmaster ModernAvatar, with its mood) holding a pixel heart, the
// gift tile every wish gets (items have no picture of their own), and the kit icons. Decorative: words beside each say
// the same.
import { ICONS } from '../art';
import { h, quizmaster, svg } from '../dom';
import type { Rects } from '../art';

/** A 7x6 pixel heart: the art palette's yellow (4) with its shade (5) on the lower edge. */
const HEART: Rects = [[1,0,2,1,4],[4,0,2,1,4],[0,1,7,1,4],[0,2,7,1,4],[1,3,5,1,4],[2,4,3,1,5],[3,5,1,1,5]];

export type Mood = 'thinking' | 'finished' | undefined;

/** The bot with a heart over its shoulder (Mira's 08-guest header). */
export function wishBot(size: 48 | 64, mood?: Mood): HTMLElement {
  return h('div', { class: `wb wb${size}`, 'aria-hidden': 'true' }, quizmaster(size, mood), svg('0 0 7 6', HEART, 'px wb-heart'));
}

/** The kit's gift glyph (the same pixels as santa-art's gift; copied so this chunk doesn't load Santa's art). */
const GIFT: Rects = [[2,0,2,1,-1],[5,0,2,1,-1],[3,1,1,1,-1],[5,1,1,1,-1],[0,2,9,1,-1],[0,3,9,1,-1],[1,4,3,1,-1],[5,4,3,1,-1],[1,5,3,1,-1],[5,5,3,1,-1],[1,6,3,1,-1],[5,6,3,1,-1],[1,7,7,1,-1]];

export const gift = (cls = 'pi'): SVGSVGElement => svg('0 0 9 8', GIFT, cls);
export const wIcon = (name: 'lock' | 'check' | 'plus' | 'info', cls = 'pi'): SVGSVGElement => svg(ICONS[name][0], ICONS[name][1], cls);

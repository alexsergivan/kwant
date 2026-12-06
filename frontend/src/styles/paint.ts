// new-look-calm-pass (A2): colours for the few places that paint outside CSS (a canvas favicon, the tab badge),
// where a var() can't reach. Read from look.json, so there is still one source and no hex in a component.
import look from './look.json';

const dark = look.color.dark;
export const PAINT = {
  /** the dark canvas: rings around a favicon dot */
  canvas: dark.canvas,
  /** the accent dot on the favicon */
  accent: dark.accent,
  /** needs you (warn) */
  warn: dark.warn,
  /** a creature's face ink */
  faceInk: look.color.bot.faceInk,
} as const;

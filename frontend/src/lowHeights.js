/**
 * The heights (px) under which what a person can see counts as low. tailwind.config.js makes its low windows from them,
 * and trackAppHeight (pwa.ts) marks <html> with the ones the visible part is under while a keyboard covers the page.
 * Plain JavaScript, so the Tailwind config can read it too.
 */
export const LOW_HEIGHTS = {
  /** an approval's buttons and its command fill the chat's room: the chat itself asks this one (useLowView) */
  chat: 400,
  /** a phone on its side; a phone with its keyboard open and no row to spare */
  short: 460,
  /** a phone with its keyboard open */
  phone: 600,
  /** the box of a long command is cut to what there is room for, and says there is more */
  box: 761,
};

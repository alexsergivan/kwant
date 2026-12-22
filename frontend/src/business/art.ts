/** Business app tiles: one colour pair each, so the tools tell apart at a glance. Art, like the idea jar's palette
 *  (tests/lookBudget.test.mjs PALETTE_FILES), not UI colour. */
export const APP_TINTS: Record<string, string> = {
  site: 'linear-gradient(135deg,#6c58e0,#9d8fff)',
  brand: 'linear-gradient(135deg,#ec4899,#f9a8d4)',
  ads: 'linear-gradient(135deg,#d9822b,#f5c06a)',
  outreach: 'linear-gradient(135deg,#3a8fd6,#7cc4ff)',
  leads: 'linear-gradient(135deg,#2f9e74,#86dcb5)',
  pipeline: 'linear-gradient(135deg,#14b8a6,#5eead4)',
  social: 'linear-gradient(135deg,#d946ef,#f0abfc)',
  research: 'linear-gradient(135deg,#6366f1,#a5b4fc)',
  idea: 'linear-gradient(135deg,#eab308,#fde047)',
  docs: 'linear-gradient(135deg,color-mix(in srgb,var(--kw-accent) 60%,black),var(--kw-accent))',
  connectors: 'linear-gradient(135deg,#64748b,#cbd5e1)',
  inbox: 'linear-gradient(135deg,#d9485f,#f4a3b1)',
  routines: 'linear-gradient(135deg,#5845bd,#b8adff)',
};

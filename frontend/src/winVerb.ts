/** "Maya wins", "Quizzly Bears win", "Maya and Ben win": only one player takes the s. A team keeps "win", also a
 * team of one. The one rule for the big screen, the remote, the results card and the Inbox. */
export const winVerb = (names: number, teams: boolean): 'win' | 'wins' => (names === 1 && !teams ? 'wins' : 'win');

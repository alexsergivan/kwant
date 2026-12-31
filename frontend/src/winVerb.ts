/** "Maya wins", "Quizzly Bears win", "Maya and Ben win": only one player takes the s. A team keeps "win", also a
 * team of one. The one rule for the big screen, the remote, the results card and the Inbox. */
export const winVerb = (names: number, teams: boolean): 'win' | 'wins' => (names === 1 && !teams ? 'wins' : 'win');

/** Somebody won only if the best score is above 0: the big screen's rule, for the remote, the cards and Show as text. */
export const somebodyWon = (best: number): boolean => best > 0;

/** The winner an ended pocket names, or null when nobody scored: the server sends its first row, also at 0. A vote
 * (kit "gather") was decided, so it keeps its winner: an option can win with no votes left in the last round
 * (inbox_pockets.rs winner_of). */
export const endedWinner = <W extends { points: number }>(b: { kit: string; ended: { winner: W | null } | null }): W | null => {
  const w = b.ended?.winner ?? null;
  return w && (b.kit === 'gather' || somebodyWon(w.points)) ? w : null;
};

/** The place of each row: equal points share one and the next skips, 1, 1, 3, as the quiz engine ranks
 * (engine.rs). Only a quiz has such a list: a block with a vote's part and results is refused (validPocket). */
export const placesOf = (rows: { points: number }[]): number[] => rows.map((r) => 1 + rows.filter((o) => o.points > r.points).length);

/** "1 point", "0 points", "3 points": the word after the number. */
export const pointWord = (n: number): 'point' | 'points' => (n === 1 ? 'point' : 'points');

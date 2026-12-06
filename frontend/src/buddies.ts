// Lantern buddies (new-look PR D, autonomy/new-look/tokens.json > avatar): every kwant creature redrawn on a 12-cell grid,
// so each cell is 2 px at 24 px and 8 px at 96 px. Same palette, same accessory, same moods as the 26-grid art
// (decision D11: no creature changes); the face, blink and twitch frames are ported cell for cell.
// Cells are [x, y, w, h, fill]. A fill is a colour role resolved per creature or a fixed art colour.
// Pure data: ModernAvatar draws it, tests read it. The 26-grid art (renderCreature) stays for the scenes.
import type { Creature } from './components/ModernAvatar';
import type { Eyes, Mouth, MoodName } from './avatarFaces';

export type BuddyRole = 'ink' | 'white' | 'body' | 'shade' | 'light' | 'blush' | 'accent';
export type BuddyCell = [number, number, number, number, BuddyRole | string];

/** Face ink and the fixed art colours (the same hexes the 26-grid art draws). */
export const FACE_INK = '#1b1033';
const WHITE = '#f5f2ff';
const BLUSH = '#ff6b81';
const LEAF = '#3ccf6e';
const LEAF_DARK = '#1f8f4c';

/**
 * Bodies the face ink can't reach 6.48:1 on (tokens.json > avatar.faceInk). Only berry (#e0607e, 5.26:1) misses, so the
 * buddy draws it one step lighter, same hue (#e57c95, 6.55:1). The palette itself stays, so tints and scenes match.
 */
const BODY_FOR_INK: Record<string, string> = { '#e0607e': '#e57c95' };
export const buddyBody = (c: Creature): string => BODY_FOR_INK[c.body.toLowerCase()] ?? c.body;

export const fillOf = (c: Creature, f: BuddyRole | string): string => {
  switch (f) {
    case 'ink': return FACE_INK;
    case 'white': return WHITE;
    case 'body': return buddyBody(c);
    case 'shade': return c.shade;
    case 'light': return c.light;
    case 'blush': return BLUSH;
    case 'accent': return c.accent;
    default: return f;
  }
};

/** The round body (rows 3-10) and its feet; House draws its own. */
export const BODY: BuddyCell[] = [
  [3, 3, 6, 1, 'body'], [2, 4, 8, 1, 'body'], [1, 5, 10, 5, 'body'], [2, 10, 8, 1, 'shade'],
  [10, 5, 1, 5, 'shade'], [3, 4, 2, 1, 'light'], [2, 5, 1, 1, 'light'],
];
export const FEET: BuddyCell[] = [[3, 11, 2, 1, 'shade'], [7, 11, 2, 1, 'shade']];
export const CHEEKS: BuddyCell[] = [[2, 8, 1, 1, 'blush'], [9, 8, 1, 1, 'blush']];

export const BUDDY_EYES: Record<Eyes, BuddyCell[]> = {
  open: [[3, 6, 2, 2, 'ink'], [3, 6, 1, 1, 'white'], [7, 6, 2, 2, 'ink'], [7, 6, 1, 1, 'white']],
  closed: [[3, 7, 2, 1, 'shade'], [7, 7, 2, 1, 'shade']],
  glanceL: [[2, 6, 2, 2, 'ink'], [2, 6, 1, 1, 'white'], [6, 6, 2, 2, 'ink'], [6, 6, 1, 1, 'white']],
  glanceR: [[4, 6, 2, 2, 'ink'], [5, 6, 1, 1, 'white'], [8, 6, 2, 2, 'ink'], [9, 6, 1, 1, 'white']],
  up: [[3, 5, 2, 2, 'ink'], [3, 5, 1, 1, 'white'], [7, 5, 2, 2, 'ink'], [7, 5, 1, 1, 'white']],
  focus: [[3, 5, 2, 1, 'shade'], [3, 6, 2, 2, 'ink'], [7, 5, 2, 1, 'shade'], [7, 6, 2, 2, 'ink']],
  happy: [[2, 7, 1, 1, 'ink'], [3, 6, 1, 1, 'ink'], [4, 7, 1, 1, 'ink'], [7, 7, 1, 1, 'ink'], [8, 6, 1, 1, 'ink'], [9, 7, 1, 1, 'ink']],
  half: [[3, 6, 2, 1, 'shade'], [3, 7, 2, 1, 'ink'], [7, 6, 2, 1, 'shade'], [7, 7, 2, 1, 'ink']],
  sad: [[3, 7, 2, 1, 'ink'], [4, 5, 1, 1, 'shade'], [3, 6, 1, 1, 'shade'], [7, 7, 2, 1, 'ink'], [7, 5, 1, 1, 'shade'], [8, 6, 1, 1, 'shade']],
  wide: [[3, 5, 2, 3, 'ink'], [3, 5, 1, 2, 'white'], [7, 5, 2, 3, 'ink'], [7, 5, 1, 2, 'white']],
};

/**
 * Glasses (rims on x2/x9 and row 5), goggles and the headband (row 5) sit on cells some eye frames use: these frames
 * stay inside x3-4 / x7-8, rows 6-7.
 */
export const BUDDY_LENS_SAFE: Partial<Record<Eyes, BuddyCell[]>> = {
  glanceL: BUDDY_EYES.open,
  glanceR: [[3, 6, 2, 2, 'ink'], [4, 6, 1, 1, 'white'], [7, 6, 2, 2, 'ink'], [8, 6, 1, 1, 'white']],
  up: [[3, 6, 2, 1, 'ink'], [7, 6, 2, 1, 'ink']],
  focus: [[3, 6, 2, 1, 'shade'], [3, 7, 2, 1, 'ink'], [7, 6, 2, 1, 'shade'], [7, 7, 2, 1, 'ink']],
  happy: [[3, 7, 1, 1, 'ink'], [4, 6, 1, 1, 'ink'], [7, 6, 1, 1, 'ink'], [8, 7, 1, 1, 'ink']],
  sad: [[3, 7, 2, 1, 'ink'], [4, 6, 1, 1, 'shade'], [7, 7, 2, 1, 'ink'], [7, 6, 1, 1, 'shade']],
  wide: [[3, 6, 2, 2, 'ink'], [3, 6, 1, 2, 'white'], [7, 6, 2, 2, 'ink'], [7, 6, 1, 2, 'white']],
};
const ROW5_ONLY = new Set<Eyes>(['up', 'focus', 'sad', 'wide']);
const lensSafe = (c: Creature, e: Eyes): BuddyCell[] | undefined => {
  if (c.accessory === 'glasses') return BUDDY_LENS_SAFE[e];
  if ((c.accessory === 'headband' || c.accessory === 'goggles') && ROW5_ONLY.has(e)) return BUDDY_LENS_SAFE[e];
  return undefined;
};

export const BUDDY_MOUTHS: Record<Mouth, BuddyCell[]> = {
  smile: [[4, 8, 1, 1, 'ink'], [7, 8, 1, 1, 'ink'], [5, 9, 2, 1, 'ink']],
  grin: [[4, 8, 4, 1, 'ink'], [5, 9, 2, 1, 'blush']],
  flat: [[5, 8, 2, 1, 'ink']],
  focus: [[5, 8, 2, 1, 'ink'], [7, 8, 1, 1, 'blush']],
  frown: [[5, 8, 2, 1, 'ink'], [4, 9, 1, 1, 'ink'], [7, 9, 1, 1, 'ink']],
  o: [[5, 8, 2, 2, 'ink']],
  none: [],
};

export const buddyEyeCells = (c: Creature, e: Eyes): BuddyCell[] => lensSafe(c, e) ?? BUDDY_EYES[e];
export const buddyMouthCells = (c: Creature, m: Mouth): BuddyCell[] => (c.accessory === 'house' ? [] : BUDDY_MOUTHS[m]);

// Fixed accessory colours, as on the 26-grid art.
const C = {
  hatShade: '#c9b8f7', knitRed: '#e5484d', knitShade: '#a8323a', knitShine: '#ff8f8f', cuffShade: '#d2cbec',
  camBody: '#f5f2ff', camSide: '#d2cbec', camShutter: '#e5484d', camGlint: '#5ce1ff',
  eraser: '#ff8fa3', pencil: '#ffd23f', pencilShine: '#fff1b8', wood: '#ffe2b8',
  board: '#9a5a2e', boardShade: '#6e3d1c', clip: '#d2cbec', clipShade: '#8f86b8', tick: '#3ccf6e',
  bellDark: '#5a3d0c', bellGold: '#f7c948', bellShine: '#fff1b8', bellShade: '#c28a14',
  flagPole: '#e1d6ff', flagGold: '#ffd23f', flagShade: '#d98a1f', flagShine: '#fff0a0',
  quill: '#f5f2ff', quillEdge: '#c9c2e8', quillVane: '#8f86b8', bulbBase: '#8a8aa8', tassel: '#ffd23f',
  straw: '#f3d27a', strawEdge: '#c99a3c', strawShine: '#fff1b8', toque: '#ffffff', toqueBand: '#e3def5', toqueFold: '#d2cbec',
  confetti: '#ffe066', hatRidge: '#d99a00', hatShine: '#fff1b8', petal: '#ffffff', pollen: '#ffd23f',
  beretShine: '#9a7cff', knot: '#a8323a', hostKnot: '#c9771a', hostShine: '#fff0a0',
  roofShade: '#a8323a', roofShine: '#ff8f8f', door: '#8f5b4a', knob: '#ffe066',
};

/** Accessory cells behind the body (hats, ears, antennae: rows 0-4) and in front of it (brims, glasses, held things). */
export const ACCESSORIES: Record<Creature['accessory'], { back: BuddyCell[]; front: BuddyCell[] }> = {
  antenna: { back: [[6, 0, 1, 1, 'accent'], [6, 1, 1, 2, 'ink']], front: [] },
  spikes: { back: [[3, 2, 1, 1, 'body'], [5, 1, 2, 2, 'body'], [8, 2, 1, 1, 'body'], [5, 1, 1, 1, 'light']], front: [] },
  ears: { back: [[2, 1, 2, 3, 'body'], [8, 1, 2, 3, 'shade'], [3, 2, 1, 1, 'blush'], [8, 2, 1, 1, 'blush']], front: [] },
  horns: { back: [[2, 1, 1, 3, 'accent'], [3, 2, 1, 1, 'accent'], [9, 1, 1, 3, 'accent'], [8, 2, 1, 1, 'accent']], front: [] },
  sprout: { back: [[6, 1, 1, 2, LEAF], [7, 0, 2, 1, LEAF], [4, 1, 2, 1, LEAF_DARK]], front: [] },
  crown: {
    back: [[3, 2, 6, 1, 'accent'], [3, 1, 1, 1, 'accent'], [5, 0, 2, 2, 'accent'], [8, 1, 1, 1, 'accent'], [5, 2, 2, 1, 'blush']],
    front: [],
  },
  // Headphones (the style id is "visor" for history).
  visor: {
    back: [[3, 1, 6, 1, 'accent'], [2, 2, 1, 2, 'accent'], [9, 2, 1, 2, 'accent'], [1, 4, 1, 1, 'accent'], [10, 4, 1, 1, 'accent'], [0, 5, 1, 3, 'accent'], [11, 5, 1, 3, 'accent']],
    front: [],
  },
  beret: { back: [[6, 1, 1, 1, 'accent']], front: [[3, 2, 6, 1, 'accent'], [2, 3, 8, 1, 'accent'], [4, 2, 2, 1, C.beretShine]] },
  glasses: {
    back: [],
    front: [[2, 5, 3, 1, 'accent'], [7, 5, 3, 1, 'accent'], [2, 6, 1, 2, 'accent'], [9, 6, 1, 2, 'accent'], [5, 6, 2, 1, 'accent']],
  },
  goggles: { back: [], front: [[1, 5, 10, 1, 'ink'], [3, 5, 2, 1, 'accent'], [7, 5, 2, 1, 'accent'], [3, 5, 1, 1, 'white'], [7, 5, 1, 1, 'white']] },
  tie: { back: [], front: [[5, 10, 2, 1, 'accent'], [5, 11, 2, 1, C.knot]] },
  quill: {
    back: [[10, 0, 1, 1, C.quill], [11, 0, 1, 1, C.quillEdge], [9, 1, 2, 1, C.quill], [9, 1, 1, 1, C.quillVane], [8, 2, 2, 1, C.quill], [8, 2, 1, 1, C.quillVane], [9, 3, 1, 1, 'ink']],
    front: [],
  },
  bulb: { back: [[5, 0, 2, 2, 'accent'], [5, 0, 1, 1, '#ffffff'], [5, 2, 2, 1, C.bulbBase]], front: [] },
  mortarboard: { back: [[5, 0, 2, 1, 'accent'], [1, 1, 10, 1, 'accent'], [3, 2, 6, 1, 'accent']], front: [[10, 2, 1, 3, C.tassel]] },
  star: { back: [[5, 0, 2, 1, 'accent'], [3, 1, 6, 1, 'accent'], [4, 2, 4, 1, 'accent'], [5, 1, 1, 1, '#ffffff']], front: [] },
  bowtie: { back: [], front: [[3, 10, 2, 1, 'accent'], [7, 10, 2, 1, 'accent'], [5, 10, 2, 1, C.knot]] },
  cap: { back: [[4, 1, 4, 1, 'accent'], [3, 2, 6, 1, 'accent'], [1, 3, 2, 1, 'accent'], [5, 1, 2, 1, '#ffffff']], front: [] },
  sunhat: {
    back: [[4, 1, 4, 1, C.straw], [4, 1, 1, 1, C.strawShine], [3, 2, 6, 1, 'accent']],
    front: [[1, 3, 10, 1, C.straw], [1, 3, 1, 1, C.strawEdge], [10, 3, 1, 1, C.strawEdge]],
  },
  toque: {
    back: [[4, 0, 4, 1, C.toque], [3, 1, 6, 1, C.toque], [3, 2, 6, 1, C.toqueBand], [5, 0, 1, 1, C.toqueFold], [7, 1, 1, 1, C.toqueFold]],
    front: [],
  },
  headband: { back: [], front: [[1, 5, 10, 1, 'accent'], [4, 5, 2, 1, '#ffffff'], [11, 5, 1, 1, 'accent'], [11, 6, 1, 2, 'accent']] },
  partyhat: {
    back: [[5, 0, 2, 1, C.confetti], [5, 1, 2, 1, 'accent'], [4, 2, 4, 1, 'blush'], [1, 1, 1, 1, C.confetti], [10, 0, 1, 1, 'accent'], [11, 2, 1, 1, 'blush'], [0, 4, 1, 1, LEAF]],
    front: [],
  },
  hardhat: {
    back: [[4, 1, 4, 1, 'accent'], [3, 2, 6, 1, 'accent'], [6, 1, 1, 2, C.hatRidge], [4, 1, 1, 1, C.hatShine]],
    front: [[2, 3, 8, 1, C.hatRidge]],
  },
  flower: {
    back: [[9, 0, 1, 1, C.petal], [8, 1, 1, 1, C.petal], [10, 1, 1, 1, C.petal], [9, 2, 1, 1, C.petal], [9, 1, 1, 1, C.pollen], [7, 2, 1, 1, LEAF]],
    front: [],
  },
  house: { back: [], front: [] },
  host: {
    back: [[4, 0, 4, 1, 'light'], [7, 0, 1, 1, C.hatShade], [5, 0, 1, 1, '#ffffff'], [4, 1, 4, 1, 'accent'], [2, 2, 8, 1, 'light'], [9, 2, 1, 1, C.hatShade]],
    front: [[3, 10, 2, 1, 'accent'], [7, 10, 2, 1, 'accent'], [5, 10, 2, 1, C.hostKnot], [3, 10, 1, 1, C.hostShine]],
  },
  knithat: {
    back: [[4, 0, 4, 1, C.knitRed], [3, 1, 6, 1, C.knitRed], [2, 2, 8, 1, C.knitRed], [5, 1, 1, 1, C.knitShine], [8, 1, 1, 1, C.knitShade], [1, 1, 2, 1, C.knitShade], [0, 1, 1, 2, '#ffffff'], [0, 2, 1, 1, C.cuffShade]],
    front: [
      [2, 3, 8, 1, '#ffffff'], [8, 3, 2, 1, C.cuffShade],
      [2, 10, 8, 1, C.knitRed], [3, 10, 1, 1, '#ffffff'], [5, 10, 1, 1, '#ffffff'], [7, 10, 1, 1, '#ffffff'], [5, 11, 2, 1, C.knitShade],
    ],
  },
  camera: {
    back: [],
    front: [[1, 7, 1, 1, C.camShutter], [0, 8, 4, 3, C.camBody], [3, 8, 1, 3, C.camSide], [1, 8, 2, 2, 'ink'], [2, 9, 1, 1, C.camGlint]],
  },
  clipboard: {
    back: [[2, 2, 1, 1, C.eraser], [3, 2, 6, 1, C.pencil], [4, 2, 2, 1, C.pencilShine], [9, 2, 1, 1, C.wood], [10, 2, 1, 1, 'ink']],
    front: [
      [8, 8, 4, 4, C.board], [11, 8, 1, 4, C.boardShade], [8, 9, 3, 2, '#ffffff'], [9, 8, 2, 1, C.clip],
      [8, 9, 1, 1, C.tick], [9, 9, 2, 1, C.clipShade], [8, 10, 1, 1, C.tick], [9, 10, 1, 1, C.clipShade],
    ],
  },
  bell: {
    back: [],
    front: [[9, 8, 1, 1, C.bellDark], [8, 9, 3, 1, C.bellGold], [8, 9, 1, 1, C.bellShine], [10, 9, 1, 1, C.bellShade], [7, 10, 5, 1, C.bellDark]],
  },
  flag: {
    back: [[0, 0, 1, 11, C.flagPole], [1, 0, 4, 1, C.flagGold], [1, 1, 3, 1, C.flagGold], [1, 2, 2, 1, C.flagShade], [2, 0, 2, 1, C.flagShine]],
    front: [[0, 6, 2, 1, 'body'], [0, 7, 2, 1, 'shade']],
  },
  none: { back: [], front: [] },
};

/** House: the body IS a little house; the eyes are its windows on the same cells as every buddy. */
export const HOUSE: BuddyCell[] = [
  [2, 0, 1, 3, 'shade'], [2, 0, 1, 1, 'body'],
  [5, 0, 2, 1, 'accent'], [4, 1, 4, 1, 'accent'], [3, 2, 6, 1, 'accent'], [2, 3, 8, 1, 'accent'], [1, 4, 10, 1, 'accent'],
  [6, 0, 1, 1, C.roofShade], [7, 1, 1, 1, C.roofShade], [8, 2, 1, 1, C.roofShade], [9, 3, 1, 1, C.roofShade], [10, 4, 1, 1, C.roofShade],
  [5, 0, 1, 1, C.roofShine], [4, 1, 1, 1, C.roofShine],
  [2, 5, 8, 6, 'body'], [9, 5, 1, 6, 'shade'], [2, 10, 7, 1, 'shade'], [2, 5, 1, 1, 'light'],
];
export const HOUSE_FRONT: BuddyCell[] = [[5, 8, 2, 3, C.door], [6, 9, 1, 1, C.knob]];

/** Accessory twitches on the 12-grid: the rest cells to hide and the cells drawn instead, for one twitch frame. */
export function buddyTwitch(c: Creature): { hide: Array<[number, number, number, number]>; add: BuddyCell[] } | null {
  switch (c.accessory) {
    case 'antenna': return { hide: [[6, 0, 1, 1], [6, 1, 1, 2]], add: [[7, 0, 1, 1, 'accent'], [7, 1, 1, 1, 'ink'], [6, 2, 1, 1, 'ink']] };
    case 'ears': return { hide: [[2, 1, 2, 3], [3, 2, 1, 1]], add: [[1, 2, 2, 2, 'body'], [2, 2, 1, 1, 'blush']] };
    case 'sprout': return { hide: [[7, 0, 2, 1], [4, 1, 2, 1]], add: [[7, 1, 2, 1, LEAF], [4, 0, 2, 1, LEAF_DARK]] };
    case 'bulb': return { hide: [], add: [[5, 0, 2, 2, '#fff8d6'], [5, 0, 1, 1, '#ffffff'], [4, 0, 1, 1, 'accent'], [7, 0, 1, 1, 'accent']] };
    case 'knithat': return { hide: [[1, 1, 2, 1], [0, 1, 1, 2], [0, 2, 1, 1]], add: [[1, 0, 3, 1, C.knitShade], [0, 0, 1, 2, '#ffffff']] };
    case 'host': return { hide: [[5, 0, 1, 1]], add: [[6, 0, 1, 1, '#ffffff']] };
    case 'camera': return { hide: [[1, 7, 1, 1]], add: [[1, 7, 1, 1, '#ffffff'], [0, 7, 1, 1, C.pencilShine], [0, 6, 1, 1, C.pencilShine]] };
    case 'bell': return { hide: [[9, 8, 1, 1]], add: [[9, 9, 1, 1, C.bellDark], [11, 7, 1, 1, C.bellShine], [11, 9, 1, 1, C.bellShine]] };
    default: return null;
  }
}

export interface BuddyLayers {
  /** Accessory cells behind the body, the body (or house), the cheeks and feet. Keys are "x-y-w-h-i" so a twitch can hide them. */
  base: BuddyCell[];
  /** Accessory cells in front of the face. */
  front: BuddyCell[];
}

/** The buddy's cells without a face, in draw order: the face goes between `base` and `front`. */
export function buddyLayers(c: Creature): BuddyLayers {
  if (c.accessory === 'house') return { base: [...HOUSE, ...CHEEKS], front: HOUSE_FRONT };
  const a = ACCESSORIES[c.accessory] ?? ACCESSORIES.none;
  return { base: [...a.back, ...BODY, ...CHEEKS, ...FEET], front: a.front };
}

/** The face of a mood on the 12-grid (the same eyes and mouth names as avatarFaces.ts MOOD_FACE). */
export function buddyFace(c: Creature, mood: { eyes: Eyes; mouth: Mouth }): BuddyCell[] {
  return [...buddyEyeCells(c, mood.eyes), ...buddyMouthCells(c, mood.mouth)];
}

export type { MoodName };

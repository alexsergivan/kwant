// cb4 diagrams-and-math-in-chat: ```mermaid blocks draw as diagrams and $..$ / $$..$$ as math in a finished reply.
// This file is in the main chunk and stays small: the regex checks, the loaders and the caches. Mermaid and KaTeX are
// separate lazy chunks fetched the first time a reply has them (richMath.ts, and mermaid's own chunks), from this
// server only. A reply that streams shows the plain text and code block, as before; the swap happens when it lands.
import { useEffect, useState } from 'react';
import type { Options } from 'react-markdown';

export interface MathPlugins {
  remark: NonNullable<Options['remarkPlugins']>;
  rehype: NonNullable<Options['rehypePlugins']>;
}

/** The slice of mermaid's API kwant uses. */
export interface MermaidApi {
  initialize(config: Record<string, unknown>): void;
  render(id: string, text: string): Promise<{ svg: string }>;
}

/** Where the lazy code comes from. Tests replace these; the app never does. */
export const richLoaders = {
  math: (): Promise<MathPlugins> => import('./richMath').then((m) => m.mathPlugins),
  mermaid: (): Promise<MermaidApi> => import('mermaid').then((m) => m.default as unknown as MermaidApi),
};

// $$..$$ anywhere, or $..$ that opens before a non-space, closes after a non-space and isn't followed by a digit
// (so "$5 and $10" and "$5-$10" stay prices). The same rule richMath's guard applies to what remark-math finds.
// Linear on a stray unclosed "$$": the $$ branch has one way to match each character (QA F1).
const MATH = /\$\$\s*[^\s$][^$]*\$\$|(?:^|[^\\$])\$(?=[^\s$])[^$\n]*[^\s$\\]\$(?![\d$])|(?:^|[^\\$])\$[^\s$\d\\]\$(?![\d$])/;
export const hasMath = (md: string): boolean => md.includes('$') && MATH.test(md);

let mathReady: MathPlugins | null = null;
let mathLoading: Promise<MathPlugins | null> | null = null;
let mathFailedAt = -Infinity;
/** After a failed load, no new attempt for this long, so a dead network isn't asked again on every mount. */
const MATH_RETRY_MS = 30_000;

/** Loads the math plugins once. A failed load (offline, or an old tab after a deploy) leaves this reply's formulas
 * as text; a later mount, 30 s or more after the failure, tries again. */
export function loadMath(): Promise<MathPlugins | null> {
  if (mathReady) return Promise.resolve(mathReady);
  if (!mathLoading && Date.now() - mathFailedAt < MATH_RETRY_MS) return Promise.resolve(null);
  return (mathLoading ??= richLoaders.math().then(
    (p) => (mathReady = p),
    () => {
      mathFailedAt = Date.now();
      mathLoading = null;
      return null;
    },
  ));
}

/** The math plugins for this text: null while it has no math, while streaming, or until the chunk has loaded. */
export function useMath(content: string, on: boolean): MathPlugins | null {
  const wanted = on && hasMath(content);
  const [, loaded] = useState(0);
  useEffect(() => {
    if (!wanted || mathReady) return;
    let live = true;
    void loadMath().then((p) => live && p && loaded((n) => n + 1));
    return () => {
      live = false;
    };
  }, [wanted]);
  return wanted ? mathReady : null;
}

export type Theme = 'light' | 'dark';
const themeNow = (): Theme => (typeof document !== 'undefined' && document.documentElement.dataset.theme === 'light' ? 'light' : 'dark');

/** kwant's resolved theme (<html data-theme>), following every change: Appearance, System, ?theme=. */
export function useTheme(): Theme {
  const [theme, setTheme] = useState(themeNow);
  useEffect(() => {
    if (typeof MutationObserver === 'undefined') return;
    const o = new MutationObserver(() => setTheme(themeNow()));
    o.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
    setTheme(themeNow());
    return () => o.disconnect();
  }, []);
  return theme;
}

export interface Diagram {
  /** The drawn SVG as a data: URL, shown in an <img>: nothing in it can run or restyle the page. */
  src: string;
  width: number;
  height: number;
}

// The live token as mermaid wants it: "rgb(r, g, b)". Tokens are channel triples ("27 22 54") per theme.
const token = (name: string) => {
  const v = getComputedStyle(document.documentElement).getPropertyValue(`--kw-${name}`).trim();
  return /^\d+ \d+ \d+$/.test(v) ? `rgb(${v.split(' ').join(', ')})` : undefined;
};
// The diagram is an image, so it can't use the page's webfont: measure and draw with the system font.
const DIAGRAM_FONT = 'ui-sans-serif, system-ui, -apple-system, "Segoe UI", Roboto, sans-serif';

function mermaidConfig(theme: Theme): Record<string, unknown> {
  // Mira's design note: neutral zinc-500 outlines (sky-400 is the focus ring), zinc surfaces, 13 px text.
  const v = {
    darkMode: theme === 'dark',
    background: token('zinc-950'),
    mainBkg: token('zinc-900'),
    primaryColor: token('zinc-900'),
    primaryTextColor: token('zinc-100'),
    primaryBorderColor: token('zinc-500'),
    nodeBorder: token('zinc-500'),
    secondaryColor: token('zinc-800'),
    tertiaryColor: token('zinc-950'),
    lineColor: token('zinc-400'),
    textColor: token('zinc-100'),
    titleColor: token('zinc-100'),
    edgeLabelBackground: token('zinc-950'),
    clusterBkg: token('zinc-950'),
    clusterBorder: token('zinc-700'),
    noteBkgColor: token('zinc-800'),
    noteTextColor: token('zinc-100'),
    noteBorderColor: token('zinc-700'),
    actorBkg: token('zinc-900'),
    actorBorder: token('zinc-500'),
    actorTextColor: token('zinc-100'),
    actorLineColor: token('zinc-500'),
    activationBkgColor: token('zinc-800'),
    activationBorderColor: token('zinc-500'),
    signalColor: token('zinc-400'),
    signalTextColor: token('zinc-100'),
    labelBoxBkgColor: token('zinc-900'),
    labelBoxBorderColor: token('zinc-500'),
    labelTextColor: token('zinc-100'),
    fontFamily: DIAGRAM_FONT,
    fontSize: '13px',
    // mermaid 13 (Mira, katex-mermaid-latest M1/M3): the pie's legend is its only key, so slices are solid token colours
    // (sky-500, zinc-200, zinc-500, repeating) split by gaps in the card colour.
    ...Object.fromEntries(Array.from({ length: 12 }, (_, i) => [`pie${i + 1}`, token(['sky-500', 'zinc-200', 'zinc-500'][i % 3])])),
    pieOpacity: 1,
    pieSectionTextColor: token('zinc-950'),
    pieTitleTextColor: token('zinc-100'),
    pieLegendTextColor: token('zinc-100'),
    pieStrokeColor: token('zinc-950'),
    pieOuterStrokeColor: token('zinc-500'),
    // M2: timeline and mindmap boxes use mermaid's colour scale, black when unset; the underline (cScaleInv) blends in.
    ...Object.fromEntries(Array.from({ length: 12 }, (_, i) => [
      [`cScale${i}`, token('zinc-600')],
      [`cScaleLabel${i}`, token('zinc-100')],
      [`cScaleInv${i}`, token('zinc-600')],
    ]).flat()),
    // M4: the mindmap root's text and the gitgraph branch names read gitBranchLabel0..7, black when unset.
    ...Object.fromEntries(Array.from({ length: 8 }, (_, i) => [`gitBranchLabel${i}`, token('zinc-100')])),
  };
  return {
    startOnLoad: false,
    securityLevel: 'strict',
    theme: 'base',
    themeVariables: Object.fromEntries(Object.entries(v).filter(([, x]) => x !== undefined)),
    fontFamily: DIAGRAM_FONT,
    // The sequence renderer copies this top-level size over its own actor/message/note sizes (mermaid's setConf,
    // default 16), so the three sequence keys below only hold with it set too.
    fontSize: 13,
    htmlLabels: false,
    flowchart: { htmlLabels: false },
    // Sequence text ignores themeVariables.fontSize, so its sizes are pinned to the flowchart's 13 px here.
    sequence: {
      actorFontFamily: DIAGRAM_FONT, noteFontFamily: DIAGRAM_FONT, messageFontFamily: DIAGRAM_FONT,
      actorFontSize: 13, messageFontSize: 13, noteFontSize: 13,
    },
    suppressErrorRendering: true,
  };
}

const PAD = 8;

/** mermaid's own viewBox can be off (seen: shifted up-left by a node's width, cutting the right and bottom), so
 * the drawn content is measured once in a hidden, off-screen copy and the viewBox is set from that. */
function fitViewBox(root: Element): void {
  const host = document.createElement('div');
  host.setAttribute('aria-hidden', 'true');
  host.style.cssText = 'position:absolute;left:-10000px;top:0;visibility:hidden;pointer-events:none';
  const live = document.importNode(root, true) as SVGSVGElement;
  host.appendChild(live);
  document.body.appendChild(host);
  try {
    let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
    for (const g of Array.from(live.children)) {
      if (typeof (g as SVGGraphicsElement).getBBox !== 'function' || g.nodeName === 'style' || g.nodeName === 'defs') continue;
      const b = (g as SVGGraphicsElement).getBBox();
      if (!(b.width > 0 && b.height > 0)) continue;
      x0 = Math.min(x0, b.x); y0 = Math.min(y0, b.y); x1 = Math.max(x1, b.x + b.width); y1 = Math.max(y1, b.y + b.height);
    }
    if (x1 > x0 && y1 > y0) root.setAttribute('viewBox', `${x0 - PAD} ${y0 - PAD} ${x1 - x0 + 2 * PAD} ${y1 - y0 + 2 * PAD}`);
  } catch {
    // keep mermaid's viewBox
  } finally {
    host.remove();
  }
}

/** The SVG with its own size set from its viewBox, as an image URL; null when it isn't one SVG. */
export function svgImage(svg: string, fit = false): Diagram | null {
  const doc = new DOMParser().parseFromString(svg, 'image/svg+xml');
  const root = doc.documentElement;
  if (root.nodeName !== 'svg' || doc.getElementsByTagName('parsererror').length) return null;
  if (fit) fitViewBox(root);
  const vb = (root.getAttribute('viewBox') ?? '').trim().split(/[\s,]+/).map(Number);
  const width = Math.ceil(vb[2]);
  const height = Math.ceil(vb[3]);
  if (vb.length !== 4 || !(width > 0) || !(height > 0)) return null;
  root.setAttribute('width', String(width));
  root.setAttribute('height', String(height));
  // mermaid 13 keeps the theme colours on the root's style as CSS variables: keep those, drop only its max-width.
  const style = (root.getAttribute('style') ?? '').split(';').filter((d) => d.trim() && !/^\s*max-width\s*:/i.test(d));
  if (style.length) root.setAttribute('style', style.join(';'));
  else root.removeAttribute('style');
  return { src: `data:image/svg+xml;charset=utf-8,${encodeURIComponent(new XMLSerializer().serializeToString(root))}`, width, height };
}

const drawn = new Map<string, Diagram | null>();
const CACHE = 64;
let queue: Promise<unknown> = Promise.resolve();
let seq = 0;

export const diagramDrawn = (source: string, theme: Theme): Diagram | null | undefined => drawn.get(`${theme}\n${source}`);

/** Draws one diagram (mermaid renders one at a time). null: it couldn't be drawn; the source is shown instead. */
export function drawDiagram(source: string, theme: Theme): Promise<Diagram | null> {
  const key = `${theme}\n${source}`;
  if (drawn.has(key)) return Promise.resolve(drawn.get(key) ?? null);
  const job = queue.then(async (): Promise<Diagram | null> => {
    if (drawn.has(key)) return drawn.get(key) ?? null;
    const id = `kw-diagram-${++seq}`;
    let out: Diagram | null = null;
    let m: MermaidApi;
    try {
      m = await richLoaders.mermaid();
    } catch {
      // mermaid's code didn't load (offline, or an old tab after a deploy): not remembered, the next mount tries again
      return null;
    }
    try {
      m.initialize(mermaidConfig(theme));
      out = svgImage((await m.render(id, source)).svg, true);
    } catch {
      out = null;
    } finally {
      // mermaid measures in a scratch element it may leave behind when the source doesn't parse
      document.getElementById(`d${id}`)?.remove();
      document.getElementById(id)?.remove();
    }
    if (drawn.size >= CACHE) drawn.delete(drawn.keys().next().value as string);
    drawn.set(key, out);
    return out;
  });
  queue = job.catch(() => undefined);
  return job;
}

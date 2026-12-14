// cb4: the math plugins, a lazy chunk (richReply.ts loads it only for a reply with $ math). KaTeX's CSS and fonts are
// bundled by our own build and served by this server: nothing comes from the web.
import remarkMath from 'remark-math';
import rehypeKatex from 'rehype-katex';
import 'katex/dist/katex.min.css';
import './richMath.css';
import type { MathPlugins } from './richReply';

interface MdNode {
  type: string;
  value?: string;
  children?: MdNode[];
  position?: { start: { offset?: number }; end: { offset?: number } };
}

/**
 * remark-math takes any $..$ pair, so "$5 and $10" would become math. Inline math that opens or closes on a space,
 * or whose closing $ is followed by a digit, goes back to the text it was ($5 and $10, $5-$10 stay prices).
 */
export const remarkMathGuard = () => (tree: MdNode, file: { value?: unknown }) => {
  const src = String(file.value ?? '');
  const walk = (n: MdNode) => {
    if (!n.children) return;
    n.children = n.children.map((c) => {
      if (c.type !== 'inlineMath') {
        walk(c);
        return c;
      }
      const a = c.position?.start.offset;
      const b = c.position?.end.offset;
      if (a === undefined || b === undefined) return c;
      const raw = src.slice(a, b);
      const fence = /^\$+/.exec(raw)?.[0].length ?? 1;
      const inner = raw.slice(fence, raw.length - fence);
      const price = fence === 1 && (/^\s|\s$/.test(inner) || /^\d/.test(src.slice(b)));
      return price ? { type: 'text', value: raw } : c;
    });
  };
  walk(tree);
};

interface HastNode {
  type: string;
  properties?: Record<string, unknown>;
  children?: HastNode[];
}

/**
 * display-math-has-a-name: a formula on its own line scrolls sideways when it is wider than the reply, so the browser
 * makes it a Tab stop. Name it like a code block does (tabIndex 0, role region, "Formula"); always, no scroll measuring.
 * Inline math (.katex outside .katex-display) is left alone. The focus ring is in richMath.css.
 */
export const rehypeMathRegion = () => (tree: HastNode) => {
  const walk = (n: HastNode) => {
    const cls = n.properties?.className;
    if (n.type === 'element' && Array.isArray(cls) && cls.includes('katex-display')) {
      Object.assign(n.properties!, { tabIndex: 0, role: 'region', ariaLabel: 'Formula' });
    }
    n.children?.forEach(walk);
  };
  walk(tree);
};

export const mathPlugins: MathPlugins = {
  remark: [remarkMath, remarkMathGuard],
  // A formula KaTeX can't read stays as its own text, in the text colour (no red, no error box).
  rehype: [[rehypeKatex, { throwOnError: false, errorColor: 'inherit', strict: 'ignore', trust: false, output: 'htmlAndMathml' }], rehypeMathRegion],
};

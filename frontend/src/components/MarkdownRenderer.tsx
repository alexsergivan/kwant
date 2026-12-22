import React from 'react';
import ReactMarkdown, { defaultUrlTransform } from 'react-markdown';
import remarkGfm from 'remark-gfm';
import { HastNode, blockAt, hastText, rehypeSmartIndex, rehypeSmartSection, resultBlocks, sectionBlock } from '../smartResults';
import type { ReplyPart, ReplySource } from './results/registry';
import { SmartResult } from './results/SmartResult';
import { ReplyText } from './results/ReplyText';
import { inlineCodeClass, linkClass } from './markdownInline';
import { DOC_SCHEME } from '../spaceDocs';
import { DocQuoteChip } from './DocQuoteChip';
import { CodeBlock } from './CodeBlock';
import { DiagramBlock } from './DiagramBlock';
import { useMath } from '../richReply';
import { ScrollTable } from './ScrollTable';
import { GuessChip } from './ContinuedPart';
import { splitGuess } from '../workingGroup';
import { PlainText } from './PlainText';

/** react-markdown drops unknown schemes; a space document's address is kept for its quote chip. */
const urlTransform = (url: string) => (url.startsWith(DOC_SCHEME) ? url : defaultUrlTransform(url));

// one-ask-one-reply F3 (#1809): a "[check]" mark becomes a "Guess · check this" chip; the words it marks (since the
// last stop or comma) are wrapped so the chip can select them. Mentions are formatted inside each piece as before.
const formatTextMentions = (content: React.ReactNode): React.ReactNode => {
  if (typeof content !== 'string') return content;
  const parts = splitGuess(content);
  if (parts.length === 1) return formatMentions(content);
  return parts.map((part, i) => {
    if (part === null) {
      // The stop or comma right after the chip stays on its line ("check this," never wraps to ", and").
      const next = parts[i + 1];
      const glue = typeof next === 'string' ? (next.match(/^[.,;:!?)\]”’"']+/)?.[0] ?? '') : '';
      if (!glue) return <GuessChip key={i} />;
      parts[i + 1] = (next as string).slice(glue.length);
      return (
        <span key={i} className="whitespace-nowrap">
          <GuessChip />
          {glue}
        </span>
      );
    }
    if (parts[i + 1] !== null) return <React.Fragment key={i}>{formatMentions(part)}</React.Fragment>;
    const cut = Math.max(0, ...[...part.matchAll(/[.!?;:,]\s+/g)].map((m) => (m.index ?? 0) + m[0].length));
    return (
      <React.Fragment key={i}>
        {cut > 0 && formatMentions(part.slice(0, cut))}
        <span data-guess="">{formatMentions(part.slice(cut))}</span>
      </React.Fragment>
    );
  });
};

// Formats mentions inside string text nodes
const formatMentions = (content: string): React.ReactNode => {
  const parts = content.split(/(@[a-zA-Z0-9_-]+)/g);
  if (parts.length === 1) {
    return content;
  }
  return parts.map((part, idx) => {
    if (part.startsWith('@') && /^@[a-zA-Z0-9_-]+$/.test(part)) {
      return (
        <span
          key={idx}
          className="inline-flex items-center px-1.5 py-0.5 mx-0.5 rounded text-sky-400 bg-sky-500/10 font-medium font-mono text-meta border border-sky-500/20"
        >
          {part}
        </span>
      );
    }
    return part;
  });
};

interface MarkdownRendererProps {
  content: string;
  className?: string;
  isStreaming?: boolean;
  /** The typing cursor after the text; while streaming by default. A finished streaming block has none (15a). */
  cursor?: boolean;
  /** The message's `results` (Smart Results). Only for a final bot reply. */
  results?: unknown;
  messageId?: string;
  /** #1811: what a person typed. Only code fences, `code`, links and @mentions; the rest stays as typed. No
   *  diagrams, math or Smart Results. */
  plain?: boolean;
}

// Smart Results: hand the reply's own rendered cells or items to the block, which checks them against
// its data (results/registry.ts). Any mismatch and the table or list renders as plain markdown.
type MdElement = React.ReactElement<{ node?: HastNode; children?: React.ReactNode }>;
const elementsOf = (children: React.ReactNode) => React.Children.toArray(children).filter(React.isValidElement) as MdElement[];
const tagOf = (el: MdElement) => el.props.node?.tagName ?? (typeof el.type === 'string' ? el.type : '');
const shown = (el: MdElement) => React.Children.map(el.props.children, formatTextMentions);
const part = (el: MdElement, node: React.ReactNode = shown(el)): ReplyPart => ({ node, text: hastText(el.props.node) });
const hasClass = (n: HastNode | undefined, c: string) => {
  const cls = n?.properties?.className;
  return Array.isArray(cls) ? cls.includes(c) : cls === c;
};
const isTaskItem = (n: HastNode | undefined) => hasClass(n, 'task-list-item');

// #1811: each paragraph, item, heading and cell takes its direction from its own words (unicode-bidi: plaintext,
// what dir="auto" does per block; text-align start follows it), so an Arabic or Hebrew line in an English reply
// reads right to left and aligns right. Not dir="auto" on the whole reply: a reply opening in Arabic would flip its
// English paragraphs and its table's column order. Code blocks stay left to right (CodeBlock).
const BIDI = '[&_:is(p,li,h1,h2,h3,h4,th,td,blockquote)]:[unicode-bidi:plaintext]';

// rtl-list-markers: BIDI turns an item's words, but the bullet or number follows the list's own direction. With
// dir="auto" that is the list's first strong letter, so an Arabic or Hebrew list has its markers on the right. What
// sits inside still reads left to right: a formula would come out mirrored, a table's columns reversed.
const MARKER_SIDE = 'list-outside ps-5 [&_:is(.katex,.kw-wide)]:[direction:ltr]';

const checkClass = 'mt-[5px] h-3.5 w-3.5 shrink-0 rounded-sm accent-sky-500';

// The typing cursor (16a): at the end of the last line of text, so the reply doesn't lose a line when it lands.
const cursorClass = ['inline-block', 'w-1.5', 'h-4', 'ml-0.5', 'align-middle', 'bg-sky-400', 'animate-pulse', 'motion-reduce:animate-none', 'rounded-sm'];
const INLINE_END = new Set(['p', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6']);
const lastElement = (n: HastNode) => {
  const kids = n.children ?? [];
  for (let i = kids.length - 1; i >= 0; i--) {
    const k = kids[i];
    if (k.type === 'element') return k;
    if (k.type !== 'text' || (k.value ?? '').trim()) return null; // text after the last element: it ends there
  }
  return null;
};
/** The node to end with the cursor: the last paragraph or heading, or the last list item's last line. */
function cursorHost(block: HastNode | null): HastNode | null {
  if (!block) return null;
  if (INLINE_END.has(block.tagName ?? '')) return block;
  if (block.tagName === 'ul' || block.tagName === 'ol') return cursorHost(lastElement(block));
  if (block.tagName !== 'li') return null;
  const last = lastElement(block);
  if (!last) return block; // a tight item: its text is the last line
  if (last.tagName === 'p' || last.tagName === 'ul' || last.tagName === 'ol') return cursorHost(last);
  // A task item's box, or inline markup (a link, bold) closing the line
  if (!['pre', 'table', 'blockquote', 'hr', 'div'].includes(last.tagName ?? '')) return block;
  return null;
}
/** Appends the cursor inside the last text block; after a code block, table or quote it keeps its own line. */
const rehypeCursor = () => (tree: HastNode) => {
  const cursor: HastNode = { type: 'element', tagName: 'span', properties: { className: cursorClass, ariaHidden: 'true' }, children: [] };
  const host = cursorHost(lastElement(tree)) ?? tree;
  (host.children ??= []).push(cursor);
};

/** A task item's content without its checkbox or the space after it. */
function taskContent(children: React.ReactNode): React.ReactNode[] {
  const out = React.Children.toArray(children).filter((c) => !(React.isValidElement(c) && tagOf(c as MdElement) === 'input'));
  if (typeof out[0] === 'string') out[0] = out[0].replace(/^\s+/, '');
  return out;
}

function tableSource(children: React.ReactNode): ReplySource | null {
  let head: ReplyPart[] | null = null;
  const body: ReplyPart[][] = [];
  for (const section of elementsOf(children)) {
    const tag = tagOf(section);
    if (tag !== 'thead' && tag !== 'tbody') return null;
    for (const tr of elementsOf(section.props.children)) {
      if (tagOf(tr) !== 'tr') return null;
      const cells = elementsOf(tr.props.children).map((el) => part(el));
      if (tag === 'thead') {
        if (head) return null;
        head = cells;
      } else body.push(cells);
    }
  }
  return head ? { kind: 'table', head, body } : null;
}

function listSource(node: HastNode, children: React.ReactNode): ReplySource {
  const lis = elementsOf(children).filter((el) => tagOf(el) === 'li');
  const task = lis.length > 0 && lis.every((li) => isTaskItem(li.props.node));
  // A loose list wraps each item in <p>; unwrap it so the item reads as one line of text.
  const inline = (li: MdElement): React.ReactNode => {
    const kids = elementsOf(li.props.children);
    const content = task ? taskContent(shown(li)) : shown(li);
    // A tight task item's only element is its checkbox: that is not a loose item.
    if (!kids.some((el) => tagOf(el) === 'p') || kids.some((el) => tagOf(el) !== 'p' && tagOf(el) !== 'input')) return content;
    const ps = kids.filter((el) => tagOf(el) === 'p');
    return ps.flatMap((p, i) => {
      const c = task && i === 0 ? taskContent(shown(p)) : shown(p);
      return i ? [' ', c] : [c];
    });
  };
  const start = Number(node.properties?.start);
  return {
    kind: 'list',
    items: lis.map((li) => part(li, inline(li))),
    start: Number.isInteger(start) && start >= 0 ? start : 1,
    ordered: node.tagName === 'ol',
    task,
  };
}

// Memoized (14b): a finished message parses its markdown again only when its own props change, never
// because the reply streaming below it moved on.
export const MarkdownRenderer = React.memo(function MarkdownRenderer({
  content,
  className = '',
  isStreaming = false,
  cursor = isStreaming,
  results,
  messageId,
  plain = false,
}: MarkdownRendererProps) {
  if (plain) return <PlainText content={content} className={className} />;
  return <RichMarkdown content={content} className={className} isStreaming={isStreaming} cursor={cursor} results={results} messageId={messageId} />;
});

function RichMarkdown({ content, className = '', isStreaming = false, cursor = isStreaming, results, messageId }: MarkdownRendererProps) {
  // Never while streaming: the block appears when the final message arrives.
  const smart = !isStreaming && !!messageId && resultBlocks(results).length > 0;
  const slot = smart ? blockAt(results, { kind: 'slot' }) : null;
  // A recipe stands for a stretch of the reply: rehypeSmartSection cuts it out and leaves a placeholder.
  const section = smart ? sectionBlock(results) : null;
  // cb4: diagrams and math only in a finished reply; while it streams, the code block and the text stay as they are.
  // No math in a reply with Smart results: KaTeX's tree would no longer match the server's item text and the
  // block would fall back to a plain list (QA D1). Such a reply shows its formulas as text, exactly as before cb4.
  const math = useMath(content, !isStreaming && !smart);
  const smartPlugins = smart
    ? [rehypeSmartIndex as never, ...(section ? [rehypeSmartSection(content, results) as never] : [])]
    : cursor
      ? [rehypeCursor as never]
      : [];
  // KaTeX first, then the Smart Results / cursor plugins in their usual order.
  const rehypePlugins = math ? [...math.rehype, ...smartPlugins] : smartPlugins.length ? smartPlugins : undefined;

  const listView = (node: HastNode | undefined, children: React.ReactNode, plain: React.ReactElement) => {
    if (!smart || !node || node.data?.smartTop !== true || typeof node.data.smartIndex !== 'number') return plain;
    const raw = blockAt(results, { kind: 'list', index: node.data.smartIndex, ordered: node.tagName === 'ol' });
    if (!raw) return plain;
    return <SmartResult raw={raw} reply={listSource(node, children)} messageId={messageId as string} fallback={plain} />;
  };

  return (
    <ReplyText.Provider value={content}>
    <div className={`markdown-content ${BIDI} text-ui leading-relaxed text-zinc-200 ${className}`}>
      <ReactMarkdown
        remarkPlugins={math ? [remarkGfm, ...math.remark] : [remarkGfm]}
        urlTransform={urlTransform}
        rehypePlugins={rehypePlugins}
        components={{
          // Pre element pass-through to let CodeBlock handle layout
          pre: ({ children }) => <>{children}</>,

          // Code rendering: CodeBlock for blocks, styled pill for inline. A long inline run (a 46-character
          // identifier, `--test-threads=1`) may break anywhere rather than run past the bubble, and each
          // wrapped line keeps its own padding and radius (clone) instead of one box cut in two.
          code: ({ className: codeClassName, children, ...props }) => {
            const match = /language-(\w+)/.exec(codeClassName || '');
            const strVal = String(children).replace(/\n$/, '');
            const isMultiLine = strVal.includes('\n');

            if (match?.[1] === 'mermaid' && !isStreaming) return <DiagramBlock value={strVal} />;
            if (match || isMultiLine) {
              return (
                <CodeBlock
                  language={match ? match[1] : ''}
                  value={strVal}
                />
              );
            }

            return (
              <code
                className={inlineCodeClass}
                {...props}
              >
                {children}
              </code>
            );
          },

          // A stretch of the reply that one block stands for (a recipe). Its markdown is the fallback.
          div: ({ node, children, ...props }) => {
            const data = (node as HastNode | undefined)?.data;
            if (!section || data?.smartSection !== true || typeof data.markdown !== 'string') return <div {...props}>{children}</div>;
            const md = data.markdown;
            return (
              <SmartResult raw={section} reply={{ kind: 'section', markdown: md }} messageId={messageId as string} fallback={<MarkdownRenderer content={md} />} />
            );
          },

          // Tables
          table: ({ node, children }) => {
            const plain = (
              <ScrollTable>
                <table className="w-full text-start border-collapse text-meta font-sans">
                  {children}
                </table>
              </ScrollTable>
            );
            const index = (node as HastNode | undefined)?.data?.smartIndex;
            const raw = smart && typeof index === 'number' ? blockAt(results, { kind: 'table', index }) : null;
            const reply = raw ? tableSource(children) : null;
            return raw && reply ? <SmartResult raw={raw} reply={reply} messageId={messageId as string} fallback={plain} /> : plain;
          },
          thead: ({ children }) => (
            <thead className="bg-zinc-800/70 text-zinc-100 border-b border-zinc-700/60 font-medium">
              {children}
            </thead>
          ),
          tbody: ({ children }) => (
            <tbody className="divide-y divide-zinc-700/40 font-normal text-zinc-300">
              {children}
            </tbody>
          ),
          tr: ({ children }) => (
            <tr className="hover:bg-zinc-900/50 transition-colors">
              {children}
            </tr>
          ),
          th: ({ children }) => (
            <th className="min-w-[120px] sm:min-w-0 text-start px-3.5 py-2.5 text-meta font-semibold text-zinc-200 whitespace-nowrap">
              {React.Children.map(children, formatTextMentions)}
            </th>
          ),
          td: ({ children }) => (
            <td className="min-w-[120px] sm:min-w-0 text-start px-3.5 py-2.5 text-meta text-zinc-300 leading-relaxed align-top">
              {React.Children.map(children, formatTextMentions)}
            </td>
          ),

          // Headings
          h1: ({ children }) => (
            <h1 className="text-title font-bold text-zinc-100 mt-5 mb-2.5 pb-1.5 border-b border-zinc-800 flex items-center gap-2">
              {React.Children.map(children, formatTextMentions)}
            </h1>
          ),
          h2: ({ children }) => (
            <h2 className="text-body font-semibold text-zinc-100 mt-4 mb-2 pb-1 border-b border-zinc-800/60">
              {React.Children.map(children, formatTextMentions)}
            </h2>
          ),
          h3: ({ children }) => (
            <h3 className="text-ui font-semibold text-zinc-200 mt-3 mb-1.5">
              {React.Children.map(children, formatTextMentions)}
            </h3>
          ),
          h4: ({ children }) => (
            <h4 className="text-meta font-semibold text-zinc-300 mt-2 mb-1">
              {React.Children.map(children, formatTextMentions)}
            </h4>
          ),

          // Paragraphs & Text
          p: ({ children }) => (
            <p className="mb-3 last:mb-0 leading-relaxed">
              {React.Children.map(children, formatTextMentions)}
            </p>
          ),
          strong: ({ children }) => (
            <strong className="font-semibold text-zinc-100">
              {React.Children.map(children, formatTextMentions)}
            </strong>
          ),
          em: ({ children }) => (
            <em className="italic text-zinc-300">
              {children}
            </em>
          ),

          // Lists. A GFM task list keeps its boxes in the bullet's place, read-only until it becomes a
          // checklist block (results/Steps.tsx draws the same box).
          ul: ({ node, children }) => {
            const task = hasClass(node as HastNode | undefined, 'contains-task-list');
            const plain = (
              <ul className={`${task ? 'list-none pl-1' : `list-disc ${MARKER_SIDE}`} my-2.5 space-y-1 text-zinc-300`} dir={task ? undefined : 'auto'}>
                {children}
              </ul>
            );
            return listView(node as HastNode | undefined, children, plain);
          },
          ol: ({ node, children, start }) => {
            const task = hasClass(node as HastNode | undefined, 'contains-task-list');
            const plain = (
              <ol start={start} className={`${task ? 'list-none pl-1' : `list-decimal ${MARKER_SIDE}`} my-2.5 space-y-1 text-zinc-300`} dir={task ? undefined : 'auto'}>
                {children}
              </ol>
            );
            return listView(node as HastNode | undefined, children, plain);
          },
          li: ({ node, children }) =>
            isTaskItem(node as HastNode | undefined) ? (
              <li className="flex items-start gap-2 leading-relaxed">
                {React.Children.toArray(children).filter((c) => React.isValidElement(c) && tagOf(c as MdElement) === 'input')}
                <span className="min-w-0 [overflow-wrap:anywhere]">{React.Children.map(taskContent(children), formatTextMentions)}</span>
              </li>
            ) : (
              <li className="leading-relaxed ps-0.5">
                {React.Children.map(children, formatTextMentions)}
              </li>
            ),
          input: ({ node: _node, ...props }) =>
            props.type === 'checkbox' ? (
              <input type="checkbox" checked={!!props.checked} disabled readOnly className={checkClass} />
            ) : (
              <input {...props} />
            ),

          // Quotes & Dividers
          blockquote: ({ children }) => (
            <blockquote className="border-s-2 border-sky-500/70 ps-3.5 my-3 text-zinc-400 italic bg-sky-950/15 py-1.5 rounded-e-lg">
              {children}
            </blockquote>
          ),
          hr: () => <hr className="my-4 border-zinc-800" />,

          // Links
          a: ({ href, children }) =>
            href?.startsWith(DOC_SCHEME) ? (
              <DocQuoteChip href={href} fallback={children} />
            ) : (
            <a
              href={href}
              target="_blank"
              rel="noopener noreferrer"
              className={linkClass}
            >
              {children}
            </a>
            ),
        }}
      >
        {content}
      </ReactMarkdown>
      {slot && (
        <SmartResult
          raw={slot}
          reply={null}
          messageId={messageId as string}
          fallback={null}
          renderText={(md) => <MarkdownRenderer content={md} />}
        />
      )}

    </div>
    </ReplyText.Provider>
  );
}

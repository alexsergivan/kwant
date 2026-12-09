import React from 'react';
import { plainBlocks, plainInline } from '../plainText';
import { CodeBlock } from './CodeBlock';
import { inlineCodeClass, linkClass } from './markdownInline';

const mentionClass = 'inline-flex items-center px-1.5 py-0.5 rounded text-sky-400 bg-sky-500/10 font-medium text-meta border border-sky-500/20';

/**
 * user-messages-read-well (#1811): MarkdownRenderer's plain mode, for what a person typed. Code fences use the
 * chat's own CodeBlock (Copy, "Show all N lines"), `code` and links look as in a reply, and the rest stays as
 * typed: line breaks, spaces, a literal * or _. Never a diagram or math: a ```mermaid fence is its source.
 * Each line takes its own direction (dir="auto" + unicode-bidi: plaintext), so Arabic or Hebrew reads right to left.
 */
export function PlainText({ content, className = '' }: { content: string; className?: string }) {
  const blocks = React.useMemo(() => plainBlocks(content), [content]);
  return (
    <div className={`text-ui leading-relaxed ${className}`} data-plain-text="">
      {blocks.map((b, i) =>
        b.kind === 'code' ? (
          <CodeBlock key={i} language={b.lang} value={b.value} />
        ) : (
          <div key={i} dir="auto" className="whitespace-pre-wrap break-words [overflow-wrap:anywhere] [unicode-bidi:plaintext] my-2 first:mt-0 last:mb-0">
            {plainInline(b.text).map((p, k) =>
              p.kind === 'code' ? (
                <code key={k} className={inlineCodeClass} dir="ltr">
                  {p.value}
                </code>
              ) : p.kind === 'link' ? (
                <a key={k} href={p.href} target="_blank" rel="noopener noreferrer" className={linkClass}>
                  {p.value}
                </a>
              ) : p.kind === 'mention' ? (
                <span key={k} className={mentionClass}>
                  {p.value}
                </span>
              ) : (
                <React.Fragment key={k}>{p.value}</React.Fragment>
              ),
            )}
          </div>
        ),
      )}
    </div>
  );
}

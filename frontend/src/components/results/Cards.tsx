import React from 'react';
import { ExternalLink } from 'lucide-react';
import { CardItem, CardsBlock, inRange, isHttpUrl, isText, parseCommon, uniqueIds } from '../../smartResults';
import type { RendererProps } from './registry';

/** 3-12 link cards; a url must be http(s) or absent (plan §A.3). */
export function validCards(raw: unknown): CardsBlock | null {
  const b = parseCommon(raw, 'cards');
  if (!b || !inRange(b.items, 3, 12) || !uniqueIds(b.items)) return null;
  const items: CardItem[] = [];
  for (const it of b.items as Record<string, unknown>[]) {
    if (!isText(it.title) || !isText(it.description, 300, true)) return null;
    const url = it.url === null || it.url === undefined ? null : isHttpUrl(it.url) ? it.url : undefined;
    if (url === undefined) return null;
    if (!Array.isArray(it.meta) || !it.meta.every((m) => isText(m, 40))) return null;
    items.push({ id: it.id as string, title: it.title, url, description: it.description, meta: it.meta as string[] });
  }
  return { id: b.id, type: 'cards', title: b.title, source: b.source, provenance: b.provenance, items };
}

/** A link's domain, without a leading "www.", or the raw string if it doesn't parse. */
function urlDomain(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, '');
  } catch {
    return url;
  }
}

/** Compact cards: title, description, and the link's domain. Links open in a new tab, http(s) only. */
export const Cards: React.FC<RendererProps<CardsBlock>> = ({ block }) => (
  <div data-smart-result="cards" data-block-id={block.id}>
    <ul role="list" className="my-3.5 grid grid-cols-1 gap-2.5 sm:grid-cols-2">
      {block.items.map((item) => {
        const Wrapper = item.url ? 'a' : 'div';
        const wrapperProps = item.url ? { href: item.url, target: '_blank', rel: 'noopener noreferrer' } : {};
        return (
          <li key={item.id} className="min-w-0">
            <Wrapper
              {...wrapperProps}
              // The whole card opens its link, so a linked card is the interactive Lantern card; one without a link is plain.
              className={`${item.url ? 'kw-card-interactive' : 'kw-card'} block h-full p-3.5`}
            >
              <div className="flex items-start justify-between gap-2">
                <h4 className="text-ui font-semibold leading-snug text-zinc-100 [overflow-wrap:anywhere]">{item.title}</h4>
                {item.url && <ExternalLink size={12} className="mt-0.5 shrink-0 text-zinc-400" aria-hidden="true" />}
              </div>
              <p className="mt-1 text-meta leading-relaxed text-zinc-400 [overflow-wrap:anywhere]">{item.description}</p>
              <div className="mt-2 flex flex-wrap items-center gap-x-2 gap-y-1 text-meta text-zinc-400">
                {item.url && <span className="truncate">{urlDomain(item.url)}</span>}
                {item.meta.map((m, i) => (
                  <span key={i} className="kw-chip">
                    {m}
                  </span>
                ))}
              </div>
            </Wrapper>
          </li>
        );
      })}
    </ul>
  </div>
);

// kwant Life F1: where a Prep card sits on Today until Iris's PrepCard (F2) lands. It shows the card's title, its source
// and its lines as plain text, with no buttons: Looks good / Change / Not now arrive with F2. F2 replaces this file's body.

import type { PrepCard } from '../../life/types';

export function PrepCardSlot({ card, phone }: { card: PrepCard; phone: boolean }) {
  const lines = card.lines.filter((l) => l.text);
  return (
    <article
      data-prep-card={card.moment_id}
      aria-label={card.title}
      className={`rounded-[var(--kw-r-lg)] bg-surface-raised ring-1 ring-hairline ${phone ? 'p-4' : 'p-5'}`}
    >
      <div className="flex items-start gap-3">
        <span aria-hidden className="grid h-10 w-10 shrink-0 place-items-center rounded-[var(--kw-r-md)] bg-sunken text-title">
          {card.icon}
        </span>
        <div className="min-w-0 flex-1">
          <h3 className="text-ui font-semibold text-ink [text-wrap:balance] [overflow-wrap:anywhere]">{card.title}</h3>
          <p className="mt-0.5 text-meta text-muted">{card.why.source}</p>
        </div>
      </div>
      {card.changed ? <p className="mt-3 text-meta text-warn">{card.changed}</p> : null}
      {lines.length ? (
        <ul className="mt-3 space-y-1.5">
          {lines.map((l) => (
            <li key={l.step} className="flex gap-2 text-ui text-ink2">
              <span aria-hidden className={`mt-[0.45em] h-1.5 w-1.5 shrink-0 rounded-full ${l.state === 'ready' ? 'bg-ok' : 'bg-working'}`} />
              <span className="min-w-0">{l.text}</span>
            </li>
          ))}
        </ul>
      ) : null}
    </article>
  );
}

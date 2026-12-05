import React from 'react';
import type { GrantPart } from '../alwaysAllowed';

const CHIP = 'font-mono pl-1 rounded bg-ink/[.06] break-words';

/** A grant in words, a command in mono ("running `docker ps`"); `capital` starts it with a capital, as a list row does.
 *  `end` (a sentence's period) sits right against the last part: no text node between, and when that part is a chip it
 *  drops its right padding and the two never wrap apart, so it reads "`docker ps`." and never "`docker ps` ." (Mira, 5abed499 fix 1). */
export const GrantWords: React.FC<{ parts: GrantPart[]; capital?: boolean; end?: string }> = ({ parts, capital, end }) => (
  <>
    {parts.map((p, i) => {
      const text = capital && i === 0 && !p.mono ? p.text.charAt(0).toUpperCase() + p.text.slice(1) : p.text;
      const last = i === parts.length - 1;
      if (p.mono && last && end) {
        return (
          <span key={i} className="whitespace-nowrap" data-grant-end="">
            <code className={`${CHIP} pr-0.5`}>{text}</code>
            {end}
          </span>
        );
      }
      const node = p.mono ? (
        <code key={i} className={`${CHIP} pr-1`}>
          {text}
        </code>
      ) : (
        <React.Fragment key={i}>{text}</React.Fragment>
      );
      return last && end && !p.mono ? <React.Fragment key={i}>{text + end}</React.Fragment> : node;
    })}
  </>
);

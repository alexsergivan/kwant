import React from 'react';
import type { GrantPart } from '../alwaysAllowed';

/** A grant in words, a command in mono ("running `docker ps`"); `capital` starts it with a capital, as a list row does. */
export const GrantWords: React.FC<{ parts: GrantPart[]; capital?: boolean }> = ({ parts, capital }) => (
  <>
    {parts.map((p, i) => {
      const text = capital && i === 0 && !p.mono ? p.text.charAt(0).toUpperCase() + p.text.slice(1) : p.text;
      return p.mono ? (
        <code key={i} className="font-mono px-1 rounded bg-ink/[.06] break-words">
          {text}
        </code>
      ) : (
        <React.Fragment key={i}>{text}</React.Fragment>
      );
    })}
  </>
);

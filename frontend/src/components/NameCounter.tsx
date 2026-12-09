import { MAX_NAME_CHARS, nameLength } from '../names';

/**
 * "12/40" beside a name field (names-and-handles, #1806). Red only when the person must act: a name over the limit
 * that they changed. An older, longer name left as it was still saves.
 */
export function NameCounter({ name, initial, id }: { name: string; initial?: string; id?: string }) {
  const n = nameLength(name);
  const over = n > MAX_NAME_CHARS && name.trim() !== (initial ?? '').trim();
  return (
    <span id={id} data-name-counter className={`text-meta tabular-nums ${over ? 'text-bad' : 'text-zinc-500'}`} aria-live="polite">
      {n}/{MAX_NAME_CHARS}
      {over && <span className="sr-only"> characters: use {MAX_NAME_CHARS} or fewer</span>}
    </span>
  );
}

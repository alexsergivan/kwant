import { MAX_NAME_CHARS, nameLength } from '../names';

/**
 * "12/40" beside a name field (names-and-handles, #1806). Red only when the person must act: a name over the limit
 * that they changed. An older, longer name left as it was still saves.
 *
 * The counter itself is not a live region: the field's aria-describedby reads it on focus, and a polite region on a
 * typing field would read the count after every key. One sibling live region speaks only when the limit matters,
 * because maxLength stops typing without saying why. Its text is fixed per state, so each state is read once.
 */
export function NameCounter({ name, initial, id }: { name: string; initial?: string; id?: string }) {
  const n = nameLength(name);
  const over = n > MAX_NAME_CHARS && name.trim() !== (initial ?? '').trim();
  const live = over
    ? `Use ${MAX_NAME_CHARS} or fewer characters.`
    : n === MAX_NAME_CHARS
      ? `${MAX_NAME_CHARS} of ${MAX_NAME_CHARS} characters.`
      : '';
  return (
    <>
      <span id={id} data-name-counter className={`text-meta tabular-nums ${over ? 'text-bad' : 'text-zinc-500'}`}>
        {n}/{MAX_NAME_CHARS}
        {over && <span className="sr-only"> characters: use {MAX_NAME_CHARS} or fewer</span>}
      </span>
      <span data-name-limit-live className="sr-only" aria-live="polite">
        {live}
      </span>
    </>
  );
}

import React, { useCallback, useEffect, useId, useLayoutEffect, useRef } from 'react';
import { Check, Clock, Hand, HardDrive, RotateCcw, Trash2 } from 'lucide-react';
import { ModernAvatar } from './ModernAvatar';
import { buttonClass } from './Button';
import { botOf, chatName, failureText, isDecided, lossText, sentenceText, statusText, useWorkFiles, waitsOnYou, workFilesStore, type WorkFilesItem } from '../workFiles';

type Names = Readonly<Record<string, string>>;

/** Says when it leaves the page with the keyboard focus in it (or on it). A layout cleanup runs while the element is still there. */
function useFocusLeaves<T extends HTMLElement>(tell: () => void) {
  const el = useRef<T>(null);
  useLayoutEffect(() => {
    const at = el.current;
    return () => {
      if (at?.contains(document.activeElement)) tell();
    };
  }, [tell]);
  return el;
}

const ClearButton: React.FC<{ item: WorkFilesItem; describedBy: string; onFocusLost: () => void }> = ({ item, describedBy, onFocusLost }) => {
  const el = useFocusLeaves<HTMLButtonElement>(onFocusLost);
  const clearing = item.step === 'clearing';
  const again = !!item.failure;
  const Icon = again ? RotateCcw : Trash2;
  return (
    <button
      ref={el}
      type="button"
      aria-disabled={clearing || undefined}
      aria-describedby={describedBy}
      onClick={() => void workFilesStore.clear(item.row.chat)}
      className={buttonClass({ variant: 'primary' })}
      data-work-files-clear
    >
      <Icon size={13} aria-hidden="true" />
      {clearing ? 'Clearing…' : again ? 'Try again' : 'Clear working files'}
    </button>
  );
};

const Row: React.FC<{ item: WorkFilesItem; names: Names; onFocusLost: () => void }> = ({ item, names, onFocusLost }) => {
  const id = useId();
  const li = useFocusLeaves<HTMLLIElement>(onFocusLost);
  const status = useRef<HTMLParagraphElement>(null);
  // The button goes once the person has decided: its focus moves to the line that says what happened.
  const buttonHadFocus = useRef(false);
  const buttonLost = useCallback(() => void (buttonHadFocus.current = true), []);
  useLayoutEffect(() => {
    if (!buttonHadFocus.current) return;
    buttonHadFocus.current = false;
    status.current?.focus();
  });
  const { row, step } = item;
  const decided = isDecided(item);
  // A row that already waits when the Inbox opens is read as it stands; only a change is announced.
  const asFound = useRef(decided);
  if (!decided) asFound.current = false;
  const name = chatName(row, names);
  const bot = botOf(row, names) ?? 'A bot';
  const says = statusText(item, names);
  const sentence = sentenceText(item, names);
  const failure = failureText(item, names);
  const waits = waitsOnYou(item);
  return (
    <li ref={li} data-work-files={row.chat} data-state={failure ? 'failed' : step} className={`kw-card ${decided ? 'opacity-80' : ''}`}>
      <div className="flex items-start gap-3 p-4">
        {row.kind === 'channel' ? (
          <span aria-hidden="true" className={`mt-0.5 inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-xl ${decided ? 'bg-zinc-800 text-zinc-400' : 'bg-warn-soft text-warn'}`}>
            <HardDrive size={16} />
          </span>
        ) : (
          <span className="mt-0.5 shrink-0" aria-hidden="true">
            <ModernAvatar role={bot} name={bot} size={32} kwantId={row.kwant_id ?? undefined} mood={waits ? 'needs_you' : undefined} />
          </span>
        )}
        <div className="min-w-0 flex-1">
          <p id={`${id}-name`} title={name} className="text-meta font-semibold text-zinc-300 truncate" data-row-name>
            {name}
          </p>
          <p ref={status} tabIndex={-1} className={`kw-focus mt-0.5 flex items-center gap-1 rounded text-meta font-semibold ${decided ? 'text-zinc-300' : 'text-warn'}`} data-row-status>
            {step === 'waiting' ? (
              <Clock size={12} strokeWidth={2.25} className="shrink-0 text-zinc-400" aria-hidden="true" />
            ) : decided ? (
              <Check size={12} strokeWidth={2.25} className="shrink-0 text-ok" aria-hidden="true" />
            ) : (
              <Hand size={12} strokeWidth={2.25} className="shrink-0" aria-hidden="true" />
            )}
            <span className="min-w-0 [overflow-wrap:anywhere]">{says}</span>
          </p>
          {sentence && (
            <p id={`${id}-text`} className={`mt-1.5 text-ui [overflow-wrap:anywhere] ${decided ? 'text-zinc-300' : 'text-zinc-100'}`} data-row-sentence>
              {sentence}
            </p>
          )}
          {!decided && (
            <p className="mt-0.5 text-meta text-zinc-400 [overflow-wrap:anywhere]" data-work-files-loss>
              {lossText(row, names)}
            </p>
          )}
          {failure && (
            <p role="alert" className="mt-1 text-meta text-bad [overflow-wrap:anywhere]" data-work-files-error>
              {failure}
            </p>
          )}
          {/* The one line that is announced, here from the start; the visible lines have no role, or it is read twice. */}
          <p role="status" className="sr-only">
            {decided && !asFound.current ? [`${says}.`, sentence].filter(Boolean).join(' ') : ''}
          </p>
        </div>
      </div>
      {!decided && (
        <div className="px-4 pb-4 sm:pl-[60px]">
          <ClearButton item={item} describedBy={`${id}-name ${id}-text`} onFocusLost={buttonLost} />
        </div>
      )}
    </li>
  );
};

/**
 * a-big-temp-folder-says-so (Mira's words.md): one Needs you row for each chat whose working files take up a lot of
 * space, or fill a nearly full disk, with one button. Built like BudgetNeedsYou. What was cleared stays for this visit;
 * a clear that waits for the bot's turn stays until it is done. The app reads the list (useWorkFilesWaiting).
 */
export const WorkFilesNeedsYou: React.FC<{
  spaceId: string;
  names: Names;
  /** How many rows wait on the person, for the page's Needs you count. */
  onWaiting?: (n: number) => void;
}> = ({ spaceId, names, onWaiting }) => {
  const items = useWorkFiles(spaceId);
  useEffect(() => workFilesStore.visit(), []);
  const waitingN = items.filter(waitsOnYou).length;
  // M1 (Mira): the Needs you count includes these rows. A cleanup reports 0 when it unmounts.
  useEffect(() => {
    onWaiting?.(waitingN);
    return () => onWaiting?.(0);
  }, [waitingN, onWaiting]);
  // The largest first, but a row never changes places while the person looks at it: a new size would move it, and a
  // button that moves loses the focus.
  const order = useRef<string[]>([]);
  for (const i of items) if (!order.current.includes(i.row.chat)) order.current.push(i.row.chat);
  const shown = [...items].sort((a, b) => order.current.indexOf(a.row.chat) - order.current.indexOf(b.row.chat));
  // A row that goes by itself (cleared after the turn, or on another device) with the focus in it: on to the list's
  // heading, or to the page's title when nothing else is in the list, because then the list has no heading.
  const rowHadFocus = useRef(false);
  const rowLost = useCallback(() => void (rowHadFocus.current = true), []);
  useLayoutEffect(() => {
    if (!rowHadFocus.current) return;
    rowHadFocus.current = false;
    const heading = document.getElementById('inbox-needs') ?? document.querySelector<HTMLElement>('[data-page-header] h1');
    heading?.setAttribute('tabindex', '-1');
    heading?.classList.add('kw-focus', 'rounded'); // the app's ring, not the browser's black box
    heading?.focus();
  });
  if (!shown.length) return null;
  return (
    // All rows decided: the block drops data-needs-you, so the all-clear line can come back.
    <section aria-labelledby="needs-work-files-h" data-needs-work-files data-needs-you={waitingN ? '' : undefined}>
      <h3 id="needs-work-files-h" className="sr-only">
        Needs you: working files
      </h3>
      <ul role="list" className="space-y-2">
        {shown.map((i) => (
          <Row key={i.row.chat} item={i} names={names} onFocusLost={rowLost} />
        ))}
      </ul>
    </section>
  );
};

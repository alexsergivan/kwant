// screen-control-s4b: "What Mia saw", the pictures kwant took of this Mac's screen for a bot, under its message.
// Small ones while the bot works; after the run the newest is large, with the rest in a strip under it. Each opens in
// the chat's image viewer. The server sends no step name, app or time with a picture, so none is shown.
import React, { useRef, useState } from 'react';
import { ImageOff } from 'lucide-react';
import { attachmentUrl, type AttachmentRef } from '../attachments';
import { ImageViewer } from './Attachments';

/** More pictures than this: the last five, and a tile that opens the rest. */
export const SHOTS_SHOWN = 6;

export interface Shot {
  file: AttachmentRef;
  at: string | null;
}

const FOCUS = 'focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-500';
const TILE = `relative shrink-0 w-[104px] h-[65px] sm:w-[136px] sm:h-[85px] rounded-lg overflow-hidden border border-zinc-800 bg-zinc-900 cursor-zoom-in ${FOCUS}`;

const Picture: React.FC<{ file: AttachmentRef; className: string }> = ({ file, className }) => {
  const [broken, setBroken] = useState(false);
  return broken ? (
    <span className="w-full h-full inline-flex items-center justify-center text-zinc-500" data-shot-broken="">
      <ImageOff size={18} aria-hidden="true" />
    </span>
  ) : (
    <img src={attachmentUrl(file.id)} alt="" loading="lazy" decoding="async" onError={() => setBroken(true)} className={className} />
  );
};

export const ScreenShots: React.FC<{ shots: Shot[]; bot: string; running: boolean }> = ({ shots, bot, running }) => {
  const [openId, setOpenId] = useState<string | null>(null);
  const from = useRef<HTMLElement | null>(null);
  const total = shots.length;
  if (total === 0) return null;
  const at = shots.findIndex((s) => s.file.id === openId);
  const newest = shots[total - 1];
  const hidden = total > SHOTS_SHOWN ? total - (SHOTS_SHOWN - 1) : 0;
  const open = (i: number) => (e: React.MouseEvent<HTMLElement>) => {
    from.current = e.currentTarget;
    setOpenId(shots[i].file.id);
  };
  const nameOf = (i: number) => `Open screenshot ${i + 1} of ${total}${i === total - 1 && total > 1 ? ', the newest' : ''}`;
  return (
    <section data-screen-shots={running ? 'running' : 'done'} aria-label={`What ${bot} saw`} className="mt-1 w-full max-w-[720px] min-w-0">
      {!running && (
        <button type="button" onClick={open(total - 1)} aria-label={nameOf(total - 1)} data-shot-large="" className={`block w-full sm:w-[480px] max-w-full aspect-[16/10] rounded-xl overflow-hidden border border-zinc-800 bg-zinc-900 cursor-zoom-in ${FOCUS}`}>
          <Picture key={newest.file.id} file={newest.file} className="block w-full h-full object-contain" />
        </button>
      )}
      <div className={`flex items-center gap-3 text-meta ${running ? '' : 'mt-1 sm:max-w-[480px]'}`}>
        <span className="min-w-0 truncate font-medium text-zinc-200">What {bot} saw</span>
        {total > 1 && (
          <button type="button" onClick={open(0)} data-shots-open="" className={`ml-auto shrink-0 inline-flex items-center min-h-[44px] sm:min-h-[32px] rounded font-medium text-sky-300 hover:text-sky-200 ${FOCUS}`}>
            Open {total} screenshots
          </button>
        )}
      </div>
      {(running || total > 1) && (
        <ul className="mt-1 flex flex-wrap gap-2 p-0.5" aria-label="Screenshots, oldest first">
          {shots.map((s, i) =>
            i < hidden ? null : (
              <li key={s.file.id} className="flex">
                <button type="button" onClick={open(i)} aria-label={nameOf(i)} data-shot={i + 1} className={`${TILE}${i === total - 1 ? ' ring-2 ring-sky-500' : ''}`}>
                  <Picture file={s.file} className="block w-full h-full object-cover object-top" />
                  <span className="absolute top-1 left-1 min-w-5 px-1 rounded bg-black/75 text-white text-meta leading-5 text-center tabular-nums" aria-hidden="true">
                    {i + 1}
                  </span>
                </button>
              </li>
            ),
          )}
          {hidden > 0 && (
            <li className="flex">
              <button type="button" onClick={open(0)} aria-label={`+${hidden} earlier screenshots`} data-shots-more="" className={`${TILE} inline-flex items-center justify-center text-body font-semibold text-zinc-200 hover:bg-zinc-800`}>
                +{hidden}
              </button>
            </li>
          )}
        </ul>
      )}
      {at >= 0 && (
        <ImageViewer
          file={shots[at].file}
          sharedBy={bot}
          at={shots[at].at}
          title={total > 1 ? `Screenshot ${at + 1} of ${total}` : 'Screenshot'}
          onPrev={total > 1 ? (at > 0 ? () => setOpenId(shots[at - 1].file.id) : null) : undefined}
          onNext={total > 1 ? (at < total - 1 ? () => setOpenId(shots[at + 1].file.id) : null) : undefined}
          onClose={() => {
            setOpenId(null);
            from.current?.focus();
          }}
        />
      )}
    </section>
  );
};

import React, { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Download, Loader2, RotateCw, X } from 'lucide-react';
import { type AttachmentRef, attachmentUrl } from '../attachments';
import { useEscapeLayer } from '../escape';
import { PAGE_COPY, type PageLook, type PageSharer, lookAtPage, pageUrl } from '../pageLook';
import { READ_LIMIT_MS, readWithin } from '../readWithin';
import { ModernAvatar } from './ModernAvatar';
import { Glyph } from './PanelTabs';

/** A page with a folded corner (9×9), in the style of the Files tab's folder. */
const PAGE = ['######...', '#....##..', '#....###.', '#......#.', '#.####.#.', '#......#.', '#.###..#.', '#......#.', '########.'];
/** A look that is quick says nothing about waiting. */
const QUIET_MS = 300;
/** How long the line about a link out stays. */
const LINK_LINE_MS = 6000;

const ring = 'focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400';
const button = `inline-flex items-center justify-center gap-1.5 shrink-0 rounded-lg px-3 h-11 sm:h-9 text-meta font-medium border border-hairline-strong bg-ink/[0.04] text-zinc-200 hover:bg-ink/[0.09] hover:text-zinc-50 ${ring}`;

export interface ViewedPage {
  file: AttachmentRef;
  by: PageSharer;
}

/**
 * A web page a bot shared, in a window with kwant's border on all four sides (Mira, a-bots-website-can-be-looked-at).
 * The page can look like anything, an approval card included, so what says whose it is and that it isn't kwant never
 * scrolls, folds or gets covered. Two locks on the page: the server's rule, asked for before the page goes in the
 * frame, and the frame's own empty `sandbox`. Neither may be loosened to make a page work.
 */
export const PageViewer: React.FC<ViewedPage & { onClose: () => void }> = ({ file, by, onClose }) => {
  const boxRef = useRef<HTMLDivElement>(null);
  const closeRef = useRef<HTMLButtonElement>(null);
  const frameRef = useRef<HTMLIFrameElement>(null);
  const [look, setLook] = useState<'opening' | 'failed' | PageLook>('opening');
  const [attempt, setAttempt] = useState(0);
  const [slow, setSlow] = useState(false);
  const [loaded, setLoaded] = useState(false);
  // Whether the app asked for the frame's next `load` itself, how often it put the page back, and the wait for that.
  const ours = useRef(true);
  const backs = useRef(0);
  const cover = useRef<ReturnType<typeof setTimeout>>(undefined);
  const [linkLine, setLinkLine] = useState(0);

  // Before useEscapeLayer, which would put focus on the window itself.
  useEffect(() => closeRef.current?.focus(), []);
  useEscapeLayer(boxRef, true, onClose, {
    modal: true,
    // The card it was opened from can have moved (its bot's reply landed), or Safari never focused the button.
    fallback: () => [...document.querySelectorAll<HTMLElement>(`[data-view-page="${CSS.escape(file.id)}"]`)].find((b) => b.offsetParent !== null),
  });

  useEffect(() => {
    const left = new AbortController();
    setLook('opening');
    setLoaded(false);
    ours.current = true;
    readWithin(fetch, READ_LIMIT_MS, left.signal, (send) => lookAtPage(file.id, send)).then(setLook, () => setLook('failed'));
    return () => {
      left.abort();
      clearTimeout(cover.current);
    };
  }, [file.id, attempt]);

  const waiting = look === 'opening' || (look === 'ready' && !loaded);
  useEffect(() => {
    if (!waiting) return;
    const quiet = setTimeout(() => setSlow(true), QUIET_MS);
    return () => {
      clearTimeout(quiet);
      setSlow(false);
    };
  }, [waiting]);
  // The look went well and then the page itself never came.
  useEffect(() => {
    if (look !== 'ready' || loaded) return;
    const t = setTimeout(() => setLook('failed'), READ_LIMIT_MS);
    return () => clearTimeout(t);
  }, [look, loaded]);

  const onLoad = () => {
    clearTimeout(cover.current);
    if (ours.current) {
      ours.current = false;
      setLoaded(true);
      return;
    }
    // A load nobody here asked for: a link took the frame out of the page, or, in Safari, one went to a place on it.
    // Nothing tells the two apart, so the frame is sent to a made-up place on the page. Still on it, the page stays
    // where it is; gone from it, it loads again. One more load follows either way. `replace` and not `src`: that would
    // add a step to the history each time, and Back could never get past the link.
    ours.current = true;
    backs.current += 1;
    frameRef.current?.contentWindow?.location.replace(`${pageUrl(file.id)}#kw-back-${backs.current}`);
    // Until a slow page is back, what the link led to isn't left standing inside kwant's border.
    cover.current = setTimeout(() => setLoaded(false), QUIET_MS);
  };
  // The line about a link out only when the browser says it stopped one, by kwant's own `frame-src` rule. Without that
  // word (a link within kwant, a server that doesn't send the rule) the page comes back and nothing is claimed.
  useEffect(() => {
    const onStopped = (e: SecurityPolicyViolationEvent) => {
      if (e.effectiveDirective === 'frame-src' && frameRef.current) setLinkLine((n) => n + 1);
    };
    document.addEventListener('securitypolicyviolation', onStopped);
    return () => document.removeEventListener('securitypolicyviolation', onStopped);
  }, []);
  useEffect(() => {
    if (!linkLine) return;
    const t = setTimeout(() => setLinkLine(0), LINK_LINE_MS);
    return () => clearTimeout(t);
  }, [linkLine]);

  // A press inside the page gives it the keyboard, and then Esc closes nothing and a made-up password field takes
  // typing. So focus comes back to the window. Tab may go in: that is how the page scrolls without a mouse.
  // A Tab counts until focus lands somewhere, however long a slow computer takes, so no clock decides it.
  useEffect(() => {
    let tab = false;
    const onKey = (e: KeyboardEvent) => {
      tab = e.key === 'Tab';
    };
    const landed = (e: Event) => {
      if (e.target !== frameRef.current) tab = false;
    };
    const onBlur = () => {
      const byTab = tab;
      tab = false;
      setTimeout(() => {
        if (!byTab && frameRef.current && document.activeElement === frameRef.current) boxRef.current?.focus({ preventScroll: true });
      });
    };
    window.addEventListener('keydown', onKey, true);
    window.addEventListener('focusin', landed);
    window.addEventListener('pointerdown', landed, true);
    window.addEventListener('blur', onBlur);
    return () => {
      window.removeEventListener('keydown', onKey, true);
      window.removeEventListener('focusin', landed);
      window.removeEventListener('pointerdown', landed, true);
      window.removeEventListener('blur', onBlur);
    };
  }, []);

  useEffect(() => {
    const { style } = document.body;
    const before = style.overflow;
    style.overflow = 'hidden';
    return () => {
      style.overflow = before;
    };
  }, []);

  const framed = look === 'ready';
  const again = () => {
    // The button goes away with the message it is in.
    closeRef.current?.focus();
    setAttempt((n) => n + 1);
  };
  const message = (title: string, line?: string, more?: React.ReactNode) => (
    <div className="h-full flex flex-col items-center justify-center text-center gap-2 px-6 text-zinc-400">
      <span className="text-zinc-500">
        <Glyph rows={PAGE} name="page" />
      </span>
      <p className="mt-1 text-ui font-medium text-zinc-100">{title}</p>
      {line && <p className="text-meta leading-5 max-w-[18rem]">{line}</p>}
      {more}
    </div>
  );

  return createPortal(
    <div
      className="kw-viewer-in fixed inset-0 z-[200] bg-scrim sm:p-6 flex items-center justify-center"
      style={{ height: '100dvh' }}
      data-page-viewer={waiting ? 'opening' : look}
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        ref={boxRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby="page-viewer-title"
        aria-describedby="page-viewer-note"
        tabIndex={-1}
        className="flex flex-col w-full h-full sm:max-w-[1200px] overflow-hidden bg-surface-raised outline-none pl-[env(safe-area-inset-left)] pr-[env(safe-area-inset-right)] sm:px-0 sm:rounded-2xl sm:border sm:border-ink/[0.14] sm:shadow-panel"
      >
        <div className="shrink-0 flex items-center gap-2.5 pl-3 pr-1 sm:pr-2 pb-2 pt-[max(0.5rem,env(safe-area-inset-top))] sm:pt-2" data-page-head="">
          <ModernAvatar role={by.role} name={by.name} kwantId={by.kwantId} size={32} modelBadge={false} mood="idle" />
          <div className="min-w-0 flex-1">
            <h2 id="page-viewer-title" className="text-ui leading-5 font-semibold text-zinc-50 break-words">
              {PAGE_COPY.title(by.name)}
            </h2>
            <p id="page-viewer-note" className="text-meta leading-4 text-zinc-300">
              {PAGE_COPY.notKwant}
            </p>
          </div>
          <button
            ref={closeRef}
            type="button"
            aria-label="Close"
            onClick={onClose}
            className={`shrink-0 w-11 h-11 sm:w-9 sm:h-9 inline-flex items-center justify-center rounded-lg text-zinc-300 hover:text-zinc-50 hover:bg-ink/[0.06] ${ring}`}
          >
            <X size={18} aria-hidden="true" />
          </button>
        </div>
        <div className="flex-1 min-h-0 px-2 sm:px-3">
          <div className="relative h-full overflow-hidden rounded-lg border border-hairline-strong bg-surface-main" data-page-mat="">
            {framed && (
              <iframe
                ref={frameRef}
                sandbox=""
                src={pageUrl(file.id)}
                title={PAGE_COPY.frame(by.name)}
                referrerPolicy="no-referrer"
                onLoad={onLoad}
                // Most pages set no background of their own, and their black text needs a white one in dark too.
                className="block w-full h-full border-0 bg-[white] [color-scheme:light]"
              />
            )}
            {/* Over the frame until its page is there, so an empty white one never shows first. */}
            {(waiting || !framed) && (
              <div className="absolute inset-0 bg-surface-main" role="status">
                {waiting && slow && (
                  <p className="h-full flex items-center justify-center gap-2 text-ui text-zinc-300">
                    <Loader2 size={14} className="animate-spin motion-reduce:animate-none text-zinc-400" aria-hidden="true" /> {PAGE_COPY.opening}
                  </p>
                )}
                {look === 'gone' && message(PAGE_COPY.gone, PAGE_COPY.askAgain(by.name))}
                {look === 'older' && message(PAGE_COPY.older, PAGE_COPY.olderLine)}
                {look === 'no-frame' && message(PAGE_COPY.noFrame(window.isSecureContext), PAGE_COPY.noFrameLine(window.isSecureContext))}
                {look === 'failed' &&
                  message(
                    PAGE_COPY.failed,
                    undefined,
                    <button type="button" onClick={again} className={`${button} mt-1`}>
                      <RotateCw size={13} aria-hidden="true" /> Try again
                    </button>,
                  )}
              </div>
            )}
          </div>
        </div>
        <div className="shrink-0 flex items-center gap-3 px-3 pt-2.5 pb-[max(0.625rem,env(safe-area-inset-bottom))] sm:pb-2.5 min-h-[52px]" data-page-foot="">
          {/* Both lines share one place, so the page above never moves. */}
          <div className="min-w-0 flex-1 grid items-center text-meta leading-[18px] text-zinc-300">
            {(framed || waiting) && <p className={`[grid-area:1/1] ${linkLine && framed ? 'invisible' : ''}`}>{PAGE_COPY.off}</p>}
            <p role="status" className="[grid-area:1/1] text-zinc-100">
              {linkLine > 0 && framed ? PAGE_COPY.linkOut : ''}
            </p>
          </div>
          {look !== 'gone' && (
            <a href={attachmentUrl(file.id, true)} download={file.name} aria-label={`Download ${file.name}`} className={button}>
              <Download size={14} aria-hidden="true" /> Download
            </a>
          )}
        </div>
      </div>
    </div>,
    document.body,
  );
};

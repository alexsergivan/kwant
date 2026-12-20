import React, { useId, useRef } from 'react';
import { useLiveStepsToggle, type LiveStepsKeep } from '../liveStepsKeep';
import { ChevronDown, ChevronRight, RotateCcw } from 'lucide-react';
import { useCreatureFor, renderCreature, quirkOf } from './ModernAvatar';
import { useLife } from '../avatarLife';
import { Steps } from './ActivityList';
import { isOpenStep, retriedSteps, type LiveActivity } from '../activity';
import { sceneLine } from '../workingStrip';
import { Clock, useThrottledText } from './WorkingClock';
import { WatchButton } from './WatchLive';

// The bot at work (working-avatar/design.md §3): one inline SVG on a 36×18 cell grid, drawn at 3 px a cell (2 on a phone).
// Every motion is a CSS keyframe in stream.css (.kw-wa-*); the resting state is the reduced-motion still frame.
// The clock and the spoken sentence tick in WorkingClock.tsx: text, never motion.
const KEYS = [17, 19, 21, 23, 25, 27, 29, 31];
const PLUS: Array<[number, number]> = [[18, 1], [17, 2], [19, 2], [18, 3]];
const TIPS: Array<[number, number]> = [[18, 0], [16, 2], [20, 2], [18, 4]];
const LINES: Array<[number, number]> = [[8, 11], [10, 9], [12, 6]]; // [y, width], x = 19
// 36d (working-scene/design.md §2): a shell step shows a prompt on the screen: a static chevron, the typed command, one output line.
const CHEVRON: Array<[number, number]> = [[19, 8], [20, 9], [19, 10]];

export interface WorkingAvatarProps {
  name: string;
  /**
   * 16b: this turn is a double-check of another bot's work. The line says so in the same words as the
   * bot's status and the Live now chip (`auditTurnLine`), instead of the step.
   */
  audit?: { line: string; short?: string; onOpenTask?: () => void } | null;
  /** 36d: the running turn's steps: line 1's words, the Steps toggle and the list it opens. */
  live?: LiveActivity | null;
  /** #1815: the turn's start from the server, so the clock survives a refresh. */
  since?: string | null;
  /** The reply's words have started: line 1 says so and the words stream under the scene (`children`). */
  writing?: boolean;
  /** 2 px cells and the meta row under the scene (design §2, phone 390). */
  phone?: boolean;
  /** 36d: the live engine/switch note, the last line of the opened step list. */
  footer?: string | null;
  /** Something that must stay in reach while the bot works (the browsed-pages chip), under the scene row. */
  lead?: React.ReactNode;
  /** 36a: the bot doing the work, for a retried step's title. */
  who?: string;
  /** W1: this chat's browser is active and its panel is closed: "Watch" opens it (it was on the strip before 36d). */
  onWatch?: () => void;
  /** Unique per turn: the step list's id. */
  idBase?: string;
  /** The streaming words (B · writing): under the scene, behind a hairline. */
  children?: React.ReactNode;
  /** live-steps-keep-open: the turn's Steps toggle as ChatView keeps it, so it outlives this scene. */
  keep?: LiveStepsKeep;
  /**
   * name-once (Oleks, Dec 19): false where the reply header right above already names the bot (the live bubble).
   * Line 1 then says only what is happening ("Getting started", "Running tests on shop.example.com"); the polite
   * region keeps the full sentence with the name, so a screen reader still hears who. Default true: a place with no
   * header above keeps today's words.
   */
  showName?: boolean;
}

const cap = (t: string) => (t ? t.charAt(0).toUpperCase() + t.slice(1) : t);

const Dot = () => <span className="text-zinc-500" aria-hidden="true">·</span>;

export const WorkingAvatar: React.FC<WorkingAvatarProps> = ({ name, audit, live, since, writing = false, phone = false, footer, lead, who, onWatch, idBase, children, keep, showName = true }) => {
  // Same role and name as the row's avatar, so the bot at the laptop is the bot in the portrait.
  const c = useCreatureFor(name, name);
  const { open, toggle, ref: toggleRef } = useLiveStepsToggle(keep);
  // Living avatars (Ada's "one bot on screen while it works"): the bot at the laptop is the row's only bot, so it gets
  // the working face and the chat header's lighter blink rate on the shared clock. Reduced motion: nothing registers.
  const stageRef = useRef<HTMLDivElement>(null);
  useLife(stageRef, { zone: 'header', mood: 'working', quirk: quirkOf(c) });
  const autoId = useId();
  const listId = `${idBase ?? autoId}-steps`;
  const line = sceneLine(name, { live, writing }, audit?.line);
  const said = useThrottledText(`${line.text}.`);
  const steps = live?.steps ?? [];
  const retried = retriedSteps(steps, true).size;
  const hasList = steps.length > 0 || !!footer;
  const cell = phone ? 2 : 3;
  const glyph = line.command && steps.some(isOpenStep);
  // work-tab-labels N1: the toggle counts tool calls, not plan steps (the strip's "Step 4 of 7" counts the plan), in
  // the status bar's word ("9 calls"). Only tool rows count (F1): Thinking, a question or a sign-in step is no call.
  // Before the first call the list holds only those rows, so the toggle says "Details".
  const toolCalls = steps.filter((s) => s.kind === 'tool').length;
  const calls = toolCalls ? `${toolCalls} ${toolCalls === 1 ? 'call' : 'calls'}` : 'Details';
  const stepsName = `${calls}${retried ? `, ${retried} retried` : ''}`;
  // 16b: on a phone an audit shows its short line ("Double-checking “Weekly report”"); the region says the full one.
  // name-once: without the name (showName false) the short line is used on desktop too.
  const subject = `${name} is `;
  const sentence = line.audit ? (
    (phone || !showName) && audit?.short ? (
      audit.short
    ) : line.text.startsWith(name) ? (
      showName ? (
        // Mira's 36d fix 3: the bot's name is bright in C as in A and B.
        <>
          <span className="font-medium text-zinc-50">{name}</span>
          {line.text.slice(name.length)}
        </>
      ) : line.text.startsWith(subject) ? (
        cap(line.text.slice(subject.length))
      ) : (
        line.text
      )
    ) : (
      line.text
    )
  ) : (
    <>
      {showName && <span className="font-medium text-zinc-50">{name}</span>}
      {line.host ? (
        <>
          {showName ? line.text.slice(name.length, line.text.length - line.host.length) : cap(line.text.slice(subject.length, line.text.length - line.host.length))}
          <span className="font-medium text-zinc-50">{line.host}</span>
        </>
      ) : showName ? (
        line.text.slice(name.length)
      ) : (
        cap(line.text.slice(subject.length))
      )}
    </>
  );
  return (
    <div className="kw-wa-card" data-working-avatar="" data-audit={audit ? '' : undefined} data-phone={phone ? '' : undefined} data-writing={writing ? '' : undefined}>
      {/* One polite region per turn: one sentence per step, never the clock (design §5). */}
      <p className="sr-only" role="status" aria-live="polite" data-scene-said="">{said}</p>
      <div className="kw-wa">
        <div ref={stageRef} className="kw-wa-stage kw-avatar" data-life-zone="header">
          <svg className="kw-wa-scene" viewBox="0 0 36 18" width={36 * cell} height={18 * cell} aria-hidden="true" focusable="false" data-glyph={glyph ? 'command' : 'lines'}>
            <rect x={1} y={17} width={35} height={1} fill="var(--kw-wa-ground)" />
            <g transform="translate(-5 -2)">
              <g className="kw-wa-bob">{renderCreature(c, { mood: 'working', life: true }).filter((r) => r.key !== 'shadow')}</g>
            </g>
            <rect x={14} y={16} width={22} height={1} fill="var(--kw-wa-edge)" />
            <rect x={15} y={15} width={20} height={1} fill="var(--kw-wa-deck)" />
            {KEYS.map((x) => <rect key={x} x={x} y={15} width={1} height={1} fill="var(--kw-wa-key)" />)}
            <rect x={17} y={6} width={16} height={9} fill="var(--kw-wa-lid)" />
            <rect x={17} y={6} width={16} height={1} fill="var(--kw-wa-rim)" />
            <rect x={17} y={7} width={1} height={8} fill="var(--kw-wa-rim)" />
            <rect x={18} y={7} width={14} height={7} fill="var(--kw-wa-screen)" />
            {glyph ? (
              <>
                {CHEVRON.map(([x, y]) => <rect key={`c${x}-${y}`} x={x} y={y} width={1} height={1} fill="var(--kw-wa-type)" />)}
                <rect className="kw-wa-l kw-wa-l1" x={22} y={9} width={9} height={1} fill="var(--kw-wa-type)" />
                <rect className="kw-wa-l kw-wa-l3" x={19} y={12} width={7} height={1} fill="var(--kw-wa-type)" />
              </>
            ) : (
              LINES.map(([y, w], i) => (
                <rect key={y} className={`kw-wa-l kw-wa-l${i + 1}`} x={19} y={y} width={w} height={1} fill="var(--kw-wa-type)" />
              ))
            )}
            <g className="kw-wa-paw"><rect x={13} y={14} width={3} height={1} fill={c.body} data-paw="" /></g>
            <g className="kw-wa-spark">
              {TIPS.map(([x, y]) => <rect key={`t${x}-${y}`} className="kw-wa-s3" x={x} y={y} width={1} height={1} fill="var(--kw-wa-spark)" />)}
              {PLUS.map(([x, y]) => <rect key={`p${x}-${y}`} className="kw-wa-s2" x={x} y={y} width={1} height={1} fill="var(--kw-wa-spark)" />)}
              <rect className="kw-wa-s1" x={18} y={2} width={1} height={1} fill="var(--kw-wa-spark-core)" />
            </g>
          </svg>
        </div>
        <p className="kw-wa-now line-clamp-2 text-ui leading-5 text-zinc-300 [overflow-wrap:anywhere]" aria-hidden="true" data-scene-line="">
          {sentence}
        </p>
        <div className="kw-wa-meta flex min-w-0 items-center gap-x-2 whitespace-nowrap text-zinc-400" data-scene-meta="">
          <Clock live={live} since={since} />
          {hasList && (
            <>
              <Dot />
              <button
                type="button"
                ref={toggleRef}
                onClick={toggle}
                aria-expanded={open}
                aria-controls={listId}
                aria-label={stepsName}
                data-scene-steps=""
                className={`${phone ? 'min-h-11' : 'min-h-7'} -mx-2 inline-flex items-center gap-2 rounded-md px-2 text-zinc-300 hover:bg-surface-overlay hover:text-zinc-100 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent-ink`}
              >
                <span>{calls}</span>
                {retried > 0 && (
                  <>
                    <Dot />
                    <span className="inline-flex items-center gap-1">
                      <RotateCcw size={11} aria-hidden="true" />
                      {retried} retried
                    </span>
                  </>
                )}
                {open ? <ChevronDown size={13} aria-hidden="true" /> : <ChevronRight size={13} aria-hidden="true" />}
              </button>
            </>
          )}
          {audit?.onOpenTask && (
            <>
              <Dot />
              <button type="button" className="kw-wa-open" onClick={audit.onOpenTask} data-open-audited-task="">
                Open the task
              </button>
            </>
          )}
          {onWatch && (
            <>
              <Dot />
              <span className="-ml-2 inline-flex">
                <WatchButton name={name} line={!phone} phone={phone} onWatch={onWatch} />
              </span>
            </>
          )}
        </div>
      </div>
      {lead && <div className="kw-wa-lead" data-scene-lead="">{lead}</div>}
      {/* Rendered closed too (hidden), so aria-controls always names an element. No height animation (design §4). */}
      <div id={listId} hidden={!open} className="border-t border-hairline" data-scene-steps-list="">
        {steps.length > 0 && (
          <div className="max-h-[22rem] overflow-y-auto">
            <Steps steps={steps} live={live ?? undefined} id={`${listId}-rows`} who={who} />
          </div>
        )}
        {footer && (
          <p className={`${steps.length ? 'border-t border-zinc-700/40 ' : ''}px-3 py-2 text-meta leading-5 text-zinc-400 break-words`} data-failover-note="" data-scene-footer="">
            {footer}
          </p>
        )}
      </div>
      {children && (
        <div className="kw-wa-words border-t border-hairline" data-scene-words="">
          {children}
        </div>
      )}
    </div>
  );
};

// new-look-pickers (F): the Skills sheet (mockups/2 skills-*, screens-2.md row 3). Opened from the composer's
// Skills chip: a popover over the composer on desktop, a sheet on the phone. It lists the bot's approved skills
// from the same GET /api/skills the Skills tab uses, with category chips and counts, Favourites (kept in this
// browser, localStorage kwant.skillFavs), and search on the "/" key. It works while a reply runs: a picked skill
// goes into the message, which waits for the bot like any other ("Use next").
import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Layers, Search, Settings2, Plus, Sparkles, Star, User, Users, X, MousePointerClick } from 'lucide-react';
import { useEscapeLayer } from '../escape';
import { useFocusAfterRender } from '../focusAfterRender';
import { onContinuity } from '../continuity';
import { skillsApi, applySkillEvent, type Skill } from '../skills';
import { Button } from './Button';

export const FAVS_KEY = 'kwant.skillFavs';

export function readFavs(store: Pick<Storage, 'getItem'> | undefined = typeof localStorage === 'undefined' ? undefined : localStorage): Set<string> {
  try {
    const v = JSON.parse(store?.getItem(FAVS_KEY) ?? '[]');
    return new Set(Array.isArray(v) ? v.filter((x) => typeof x === 'string') : []);
  } catch {
    return new Set();
  }
}

export function writeFavs(favs: Set<string>, store: Pick<Storage, 'setItem'> | undefined = typeof localStorage === 'undefined' ? undefined : localStorage) {
  try {
    store?.setItem(FAVS_KEY, JSON.stringify([...favs]));
  } catch {
    /* private mode: favourites last for this visit */
  }
}

export type SkillCategory = 'all' | 'favs' | 'own' | 'shared' | 'shown';

/** Categories with counts; a category with nothing in it is left out (All always shows). */
export function skillCategories(skills: Skill[], favs: Set<string>, botName: string): Array<{ id: SkillCategory; label: string; count: number }> {
  const cats: Array<{ id: SkillCategory; label: string; count: number }> = [
    { id: 'all', label: 'All', count: skills.length },
    { id: 'favs', label: 'Favourites', count: skills.filter((s) => favs.has(s.id)).length },
    { id: 'own', label: `${botName}’s own`, count: skills.filter((s) => s.kwant_id !== null).length },
    { id: 'shared', label: 'Shared by every bot', count: skills.filter((s) => s.kwant_id === null).length },
    { id: 'shown', label: 'Shown once', count: skills.filter((s) => s.source === 'shown').length },
  ];
  return cats.filter((c) => c.id === 'all' || c.id === 'favs' || c.count > 0);
}

export function inCategory(s: Skill, c: SkillCategory, favs: Set<string>): boolean {
  if (c === 'favs') return favs.has(s.id);
  if (c === 'own') return s.kwant_id !== null;
  if (c === 'shared') return s.kwant_id === null;
  if (c === 'shown') return s.source === 'shown';
  return true;
}

/** Only what the bot can use now: approved and switched on. */
export const usableSkills = (list: Skill[]) => list.filter((s) => s.status === 'enabled').sort((a, b) => a.name.localeCompare(b.name));

/** The words a picked skill puts in the message. */
export const skillAsk = (name: string) => `Use the ${name} skill: `;

const CAT_ICON: Record<SkillCategory, React.ReactNode> = {
  all: <Layers size={15} aria-hidden="true" />,
  favs: <Star size={15} aria-hidden="true" />,
  own: <User size={15} aria-hidden="true" />,
  shared: <Users size={15} aria-hidden="true" />,
  shown: <MousePointerClick size={15} aria-hidden="true" />,
};

export interface SkillsSheetProps {
  open: boolean;
  kwantId: string;
  botName: string;
  /** A reply is running: picking still works, and the button says "Use next". */
  busy: boolean;
  phone: boolean;
  onUse: (text: string) => void;
  /** Space settings › Skills for this bot (the manage page). */
  onManage?: () => void;
  onClose: () => void;
}

export const SkillsSheet: React.FC<SkillsSheetProps> = ({ open, kwantId, botName, busy, phone, onUse, onManage, onClose }) => {
  const rootRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const focusAfter = useFocusAfterRender();
  const [skills, setSkills] = useState<Skill[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState('');
  const [cat, setCat] = useState<SkillCategory>('all');
  const [favs, setFavs] = useState<Set<string>>(() => readFavs());
  useEscapeLayer(rootRef, open, onClose, { modal: phone });

  const load = useCallback(() => {
    setError(null);
    skillsApi
      .list({ kwant_id: kwantId })
      .then((list) => setSkills(list))
      .catch(() => setError('Couldn’t load the skills.'));
  }, [kwantId]);

  useEffect(() => {
    if (!open) return;
    setQuery('');
    setCat('all');
    setFavs(readFavs());
    setSkills(null);
    load();
    return onContinuity('skill_updated', (ev) => setSkills((prev) => (prev ? applySkillEvent(prev, ev, kwantId) : prev)));
  }, [open, kwantId, load]);

  // "/" finds a skill, unless the person is typing somewhere.
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== '/' || e.metaKey || e.ctrlKey || e.altKey) return;
      const t = e.target as HTMLElement | null;
      if (t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.isContentEditable)) return;
      e.preventDefault();
      searchRef.current?.focus();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open]);

  useEffect(() => {
    if (open) focusAfter(() => searchRef.current);
  }, [open]);

  const usable = useMemo(() => usableSkills(skills ?? []), [skills]);
  if (!open) return null;

  const cats = skillCategories(usable, favs, botName);
  const q = query.trim().toLowerCase();
  const matches = usable.filter((s) => inCategory(s, cat, favs) && (!q || `${s.name} ${s.description}`.toLowerCase().includes(q)));
  const favList = cat === 'all' && !q ? matches.filter((s) => favs.has(s.id)) : [];
  const toggleFav = (id: string) =>
    setFavs((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      writeFavs(next);
      return next;
    });
  const use = (s: Skill) => {
    onUse(skillAsk(s.name));
    onClose();
  };

  const row = (s: Skill) => {
    const fav = favs.has(s.id);
    const icon = (
      <span className="w-9 h-9 shrink-0 rounded-xl bg-sunken text-ink2 flex items-center justify-center" aria-hidden="true">
        {s.source === 'shown' ? <MousePointerClick size={16} /> : <Sparkles size={16} />}
      </span>
    );
    const text = (
      <span className="min-w-0 flex-1">
        <span className="block text-ui text-ink truncate">{s.name}</span>
        <span className="block text-meta text-muted truncate">
          {s.kwant_id === null ? 'Shared · ' : ''}
          {s.description || 'No description yet'}
        </span>
      </span>
    );
    return (
      <li key={s.id} className={`flex items-center gap-3 rounded-xl hover:bg-ink/[0.04] ${phone ? 'pr-2' : 'px-2 py-2'}`} data-skill-row={s.name}>
        {phone ? (
          // Phone (as the mockup): the whole row uses the skill, so it's one 44 px+ target next to the star.
          <button
            type="button"
            onClick={() => use(s)}
            aria-label={`${busy ? 'Use next' : 'Use'}: ${s.name}`}
            className="min-w-0 flex-1 flex items-center gap-3 min-h-[44px] px-2 py-2 rounded-xl text-left focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus"
          >
            {icon}
            {text}
            {busy && <span className="shrink-0 text-meta text-accent-ink">Use next</span>}
          </button>
        ) : (
          <>
            {icon}
            {text}
            <Button size="sm" edge onClick={() => use(s)} aria-label={`${busy ? 'Use next' : 'Use'}: ${s.name}`}>
              {busy ? 'Use next' : 'Use'}
            </Button>
          </>
        )}
        <button
          type="button"
          aria-pressed={fav}
          aria-label={fav ? `Remove ${s.name} from favourites` : `Add ${s.name} to favourites`}
          onClick={() => toggleFav(s.id)}
          className={`kws-hit w-7 h-7 shrink-0 rounded-lg flex items-center justify-center hover:bg-ink/[0.06] focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus ${fav ? 'text-accent-ink' : 'text-muted'}`}
        >
          <Star size={18} fill={fav ? 'currentColor' : 'none'} aria-hidden="true" />
        </button>
      </li>
    );
  };

  const empty =
    skills === null ? (
      error ? (
        <div className="px-2 py-6 space-y-2">
          <p role="alert" className="text-ui text-bad">{error}</p>
          <Button size="sm" edge onClick={load}>
            Try again
          </Button>
        </div>
      ) : (
        <p className="px-2 py-6 text-meta text-muted" aria-live="polite">
          Loading skills…
        </p>
      )
    ) : usable.length === 0 ? (
      <div className="px-2 py-8 flex flex-col items-center text-center gap-2">
        <Sparkles size={24} className="text-accent-ink" aria-hidden="true" />
        <p className="text-ui text-ink">{botName} has no skills yet</p>
        <p className="text-meta text-muted max-w-xs">Skills are written steps {botName} follows. Add one, or approve one {botName} proposes.</p>
      </div>
    ) : matches.length === 0 ? (
      <p className="px-2 py-6 text-meta text-muted">{cat === 'favs' && !q ? 'No favourites yet. Star a skill to keep it here.' : 'No skill matches.'}</p>
    ) : null;

  const footerLinks = (
    <>
      {onManage && (
        <button
          type="button"
          onClick={() => {
            onManage();
            onClose();
          }}
          className="flex items-center gap-2 h-9 px-2 rounded-lg text-ui text-ink2 hover:text-ink hover:bg-ink/[0.05] focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus"
        >
          <Plus size={15} aria-hidden="true" /> New skill
        </button>
      )}
      {onManage && (
        <button
          type="button"
          onClick={() => {
            onManage();
            onClose();
          }}
          className="flex items-center gap-2 h-9 px-2 rounded-lg text-ui text-ink2 hover:text-ink hover:bg-ink/[0.05] focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus"
        >
          <Settings2 size={15} aria-hidden="true" /> Manage skills
        </button>
      )}
    </>
  );

  const sheet = (
    <div className={phone ? 'fixed inset-0 z-50 flex items-end' : 'absolute inset-x-0 bottom-full mb-2 z-40 flex justify-center px-2'}>
      {phone && <div className="absolute inset-0 bg-canvas/70" aria-hidden="true" onClick={onClose} />}
      <div
        ref={rootRef}
        role="dialog"
        aria-modal={phone ? 'true' : undefined}
        aria-labelledby="kw-skills-title"
        tabIndex={-1}
        data-name="skills-sheet"
        className={`relative flex bg-overlay border border-hairline shadow-raised text-ink ${
          phone ? 'w-full h-[88dvh] rounded-t-2xl flex-col' : 'w-full max-w-3xl h-[min(34rem,calc(100dvh-14rem))] rounded-2xl'
        }`}
      >
        {phone ? (
          <header className="flex items-center gap-3 px-4 pt-4 pb-2">
            <h2 id="kw-skills-title" className="flex-1 text-title font-semibold">
              Skills
            </h2>
            <Button icon aria-label="Close" onClick={onClose} className="kws-hit">
              <X size={18} aria-hidden="true" />
            </Button>
          </header>
        ) : (
          <nav className="w-56 shrink-0 border-r border-hairline p-3 flex flex-col" aria-labelledby="kw-skills-title">
            <h2 id="kw-skills-title" className="px-2 pt-1 pb-3 text-body font-semibold">
              Skills
            </h2>
            <div role="radiogroup" aria-label="Categories" className="space-y-0.5">
              {cats.map((c) => (
                <button
                  key={c.id}
                  type="button"
                  role="radio"
                  aria-checked={cat === c.id}
                  onClick={() => setCat(c.id)}
                  className={`w-full flex items-center gap-2.5 h-9 px-2 rounded-lg text-ui focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus ${
                    cat === c.id ? 'bg-accent-tint text-ink' : 'text-ink2 hover:bg-ink/[0.05]'
                  }`}
                >
                  {CAT_ICON[c.id]}
                  <span className="flex-1 text-left truncate">{c.label}</span>
                  <span className="text-meta text-muted tabular-nums">{c.count}</span>
                </button>
              ))}
            </div>
            <div className="mt-auto pt-3 space-y-0.5">{footerLinks}</div>
          </nav>
        )}

        <div className="flex-1 min-w-0 min-h-0 flex flex-col">
          <div className={phone ? 'px-4 pb-2 space-y-2' : 'p-3 pb-2'}>
            <label className="relative block">
              <span className="sr-only">Search skills</span>
              <Search size={15} className="absolute left-3 top-1/2 -translate-y-1/2 text-muted" aria-hidden="true" />
              <input
                ref={searchRef}
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="Search skills"
                aria-keyshortcuts="/"
                className="w-full h-9 rounded-xl bg-sunken border border-control-edge pl-9 pr-8 text-ui text-ink placeholder:text-muted focus:outline focus:outline-2 focus:outline-focus"
              />
              {!phone && (
                <kbd className="absolute right-3 top-1/2 -translate-y-1/2 text-meta text-muted font-sans" aria-hidden="true">
                  /
                </kbd>
              )}
            </label>
            {phone && (
              <div role="radiogroup" aria-label="Categories" className="flex gap-1.5 overflow-x-auto pb-1">
                {cats.map((c) => (
                  <button
                    key={c.id}
                    type="button"
                    role="radio"
                    aria-checked={cat === c.id}
                    onClick={() => setCat(c.id)}
                    className={`kw-chip kws-hit h-8 shrink-0 cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus ${cat === c.id ? 'kw-chip-accent' : ''}`}
                  >
                    {c.label}
                    <span className="text-muted tabular-nums">{c.count}</span>
                  </button>
                ))}
              </div>
            )}
            {busy && (
              <p className="mt-2 rounded-xl bg-working-soft px-3 py-2 text-meta text-ink2" role="status">
                {botName} is working. You can still pick a skill: it goes in your message and starts after this task.
              </p>
            )}
          </div>
          <div className={`flex-1 min-h-0 overflow-y-auto ${phone ? 'px-2' : 'px-1'} pb-2`}>
            {empty ?? (
              <>
                {favList.length > 0 && (
                  <section aria-label="Favourites">
                    <p className="flex justify-between px-3 pt-1 pb-1 text-ui font-semibold text-ink">
                      Favourites <span className="text-meta text-muted font-normal">{favList.length}</span>
                    </p>
                    <ul className="px-1">{favList.map(row)}</ul>
                  </section>
                )}
                <section aria-label={cats.find((c) => c.id === cat)?.label ?? 'Skills'}>
                  <p className="flex justify-between px-3 pt-2 pb-1 text-ui font-semibold text-ink">
                    {cat === 'all' ? 'All skills' : cats.find((c) => c.id === cat)?.label}
                    <span className="text-meta text-muted font-normal">{matches.length}</span>
                  </p>
                  <ul className="px-1">{matches.map(row)}</ul>
                </section>
              </>
            )}
          </div>
          {phone && <div className="border-t border-hairline px-3 py-2 flex gap-1">{footerLinks}</div>}
        </div>
      </div>
    </div>
  );
  return phone ? createPortal(sheet, document.body) : sheet;
};

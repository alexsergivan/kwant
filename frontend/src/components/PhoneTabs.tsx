import React from 'react';
import { Boxes, Code, CalendarClock, ChevronRight, Compass, KanbanSquare, Lightbulb, Bell, Palette, Plug, Gauge, SlidersHorizontal, Settings2, Smartphone, Split, Sun } from 'lucide-react';
import { useDevBuildingCount } from './DevDesk';
import { readAppearance } from '../appearance';
import { ModernAvatar } from './ModernAvatar';
import type { DevTeamRef } from '../devMode';
import { PLUGINS_NAME, PluginCounts, countWords } from '../plugins';

// new-look-phone-tabs (B3, mockups set 2 row 9): the phone's Pinned and More tabs. Pinned holds the pages Jar and the
// desktop sidebar's Pinned list open today; More holds what the old Space tab opened, the app settings pages and Help.
// Every row is at least 44 px tall. No counts here: the only number is on the Needs you tab.

const tile =
  'min-h-[104px] w-full flex flex-col items-start justify-between gap-3 rounded-2xl border border-hairline bg-surface-raised p-3 text-left text-zinc-100 hover:bg-ink/[0.04] kw-focus';
const tileIcon = 'w-9 h-9 rounded-xl bg-accent-soft text-sky-300 flex items-center justify-center';

const Tile: React.FC<{ icon: React.ReactNode; name: string; line?: string; onOpen: () => void; data: string }> = ({ icon, name, line, onOpen, data }) => (
  <button type="button" onClick={onOpen} className={tile} data-pinned-tile={data}>
    <span className={tileIcon} aria-hidden="true">
      {icon}
    </span>
    <span className="min-w-0 w-full">
      <span className="block text-ui font-semibold truncate">{name}</span>
      {line && <span className="block text-meta text-zinc-400 truncate">{line}</span>}
    </span>
  </button>
);

const DevTile: React.FC<{ spaceId: string; teams: DevTeamRef[]; onOpen: () => void }> = ({ spaceId, teams, onOpen }) => {
  const n = useDevBuildingCount(spaceId, teams);
  return <Tile data="dev" icon={<Code size={18} />} name="Dev desk" line={n > 0 ? `${n} building` : 'Nothing building'} onOpen={onOpen} />;
};

export interface PhonePinnedProps {
  spaceId: string;
  ideaJarCount: number;
  onOpenIdeaJar: () => void;
  devOn: boolean;
  onOpenDevDesk: () => void;
  devTeams: DevTeamRef[];
  onOpenPocketApps: () => void;
  onOpenRoutines: () => void;
  onOpenMissions?: () => void;
  onOpenParallel?: () => void;
  /** kwant Life (F1): opens Today. Given only while Life is on; without it there is no tile. */
  onOpenToday?: () => void;
}

export const PhonePinned: React.FC<PhonePinnedProps> = (p) => (
  <section aria-labelledby="kw-phone-pinned-head" className="p-3" data-phone-tab-page="pinned">
    <h1 id="kw-phone-pinned-head" className="px-1 pb-3 text-title font-semibold text-zinc-50">
      Pinned
    </h1>
    <div className="grid grid-cols-2 gap-2.5">
      {p.onOpenToday && <Tile data="today" icon={<Sun size={18} />} name="Today" line="What kwant prepared" onOpen={p.onOpenToday} />}
      <Tile data="jar" icon={<Lightbulb size={18} />} name="Idea jar" line={p.ideaJarCount > 0 ? (p.ideaJarCount === 1 ? '1 take ready' : `${p.ideaJarCount} takes ready`) : 'Drop an idea'} onOpen={p.onOpenIdeaJar} />
      {p.devOn && (
        <DevTile spaceId={p.spaceId} teams={p.devTeams} onOpen={p.onOpenDevDesk} />
      )}
      <Tile data="pocket" icon={<Boxes size={18} />} name="Pocket apps" line="Apps your bots made" onOpen={p.onOpenPocketApps} />
      <Tile data="routines" icon={<CalendarClock size={18} />} name="Routines" line="What runs on its own" onOpen={p.onOpenRoutines} />
      {p.onOpenMissions && <Tile data="missions" icon={<KanbanSquare size={18} />} name="Mission board" onOpen={p.onOpenMissions} />}
      {p.onOpenParallel && <Tile data="parallel" icon={<Split size={18} />} name="Parallel Universe" onOpen={p.onOpenParallel} />}
    </div>
    {!p.devOn && <p className="px-1 pt-3 text-meta text-zinc-400">Dev desk joins here when Dev mode is on.</p>}
  </section>
);

const Row: React.FC<{ icon: React.ReactNode; name: string; value?: string; warn?: boolean; onOpen: () => void; data: string }> = ({ icon, name, value, warn, onOpen, data }) => (
  <button type="button" onClick={onOpen} data-more-row={data} className="w-full min-h-14 flex items-center gap-3 px-3 py-3 rounded-xl text-ui text-zinc-100 text-left hover:bg-ink/[0.05] kw-focus">
    <span className="w-6 shrink-0 flex justify-center text-zinc-400" aria-hidden="true">
      {icon}
    </span>
    <span className="flex-1 min-w-0 truncate">{name}</span>
    {value && <span className={`shrink-0 max-w-[45%] truncate text-meta ${warn ? 'font-medium text-warn' : 'text-zinc-400'}`}>{value}</span>}
    <ChevronRight size={16} className="shrink-0 text-zinc-500" aria-hidden="true" />
  </button>
);

const Head: React.FC<{ id: string; children: React.ReactNode }> = ({ id, children }) => (
  <h2 id={id} className="px-3 pt-3 pb-1 text-meta font-semibold text-zinc-400">
    {children}
  </h2>
);

export interface PhoneMoreProps {
  spaceName: string;
  onOpenSpaceSettings: () => void;
  onOpenPlugins: () => void;
  /** What its row says ("4 on", "1 needs you"); null while unknown. */
  pluginCounts: PluginCounts | null;
  onOpenAppSettings: (page: 'general' | 'appearance' | 'usage' | 'notifications') => void;
  guide: { id: string; name: string; avatar_sprite?: string } | null;
  onAskPip?: () => void;
  onShowMeAround: () => void;
  onThisPhone: () => void;
}

export const PhoneMore: React.FC<PhoneMoreProps> = (p) => (
  <div className="p-2" data-phone-tab-page="more">
    <h1 className="px-3 pt-1 pb-1 text-title font-semibold text-zinc-50">More</h1>
    <section aria-labelledby="kw-more-space">
      <Head id="kw-more-space">This space</Head>
      <Row data="space-settings" icon={<SlidersHorizontal size={18} />} name="Space settings" value={p.spaceName} onOpen={p.onOpenSpaceSettings} />
      <Row data="plugins" icon={<Plug size={18} />} name={PLUGINS_NAME} value={countWords(p.pluginCounts)?.text} warn={!!p.pluginCounts?.need} onOpen={p.onOpenPlugins} />
    </section>
    <section aria-labelledby="kw-more-app">
      <Head id="kw-more-app">App</Head>
      <Row data="settings" icon={<Settings2 size={18} />} name="Settings" onOpen={() => p.onOpenAppSettings('general')} />
      <Row data="appearance" icon={<Palette size={18} />} name="Appearance" value={{ system: 'System', light: 'Light', dark: 'Dark' }[readAppearance().theme]} onOpen={() => p.onOpenAppSettings('appearance')} />
      <Row data="usage" icon={<Gauge size={18} />} name="Usage" onOpen={() => p.onOpenAppSettings('usage')} />
      <Row data="notifications" icon={<Bell size={18} />} name="Notifications" onOpen={() => p.onOpenAppSettings('notifications')} />
    </section>
    <section aria-labelledby="kw-more-help">
      <Head id="kw-more-help">Help</Head>
      {p.onAskPip && p.guide && (
        <Row
          data="ask-pip"
          icon={<ModernAvatar role={p.guide.avatar_sprite} name={p.guide.name} size={24} kwantId={p.guide.id} />}
          name={`Ask ${p.guide.name} about kwant`}
          value="your guide"
          onOpen={p.onAskPip}
        />
      )}
      <Row data="show-me-around" icon={<Compass size={18} />} name="Show me around" onOpen={p.onShowMeAround} />
      <Row data="this-phone" icon={<Smartphone size={18} />} name="This phone" onOpen={p.onThisPhone} />
    </section>
  </div>
);

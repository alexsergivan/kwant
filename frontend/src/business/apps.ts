// The desk's tools (the dock) and the props every part of the desk shares.
import type React from 'react';
import { CalendarClock, FileText, Globe, Inbox, Lightbulb, Megaphone, Palette, Plug, Send, Share2, Telescope, TrendingUp, UserSearch } from 'lucide-react';
import type { Kwant } from '../components/Sidebar';
import type { Tier } from '../engines';
import type { useEngines } from '../useEngines';
import type { Key, Lang, T } from './i18n';
import { SPECS, type BizState, type Business, type FnId } from './otto';
import { APP_TINTS } from './art';
import type { Sheet } from './Launch';

export interface Props {
  spaceId: string;
  kwants: Kwant[];
  phone: boolean;
  onBotsAdded: (bots: Kwant[]) => void;
  /** A bot saved with a new model or persona: replace it in the list. */
  onBotsChanged?: (bots: Kwant[]) => void;
  onOpenBot: (id: string) => void;
  onOpenInbox: () => void;
  onOpenConnectors: () => void;
  onOpenRoutines: () => void;
  onBack?: () => void;
}

export interface DeskProps extends Props {
  t: T;
  lang: Lang;
  state: BizState;
  biz: Business;
  engines: ReturnType<typeof useEngines>['engines'];
  working: string[];
  update: (f: (s: BizState) => BizState) => void;
  patchBiz: (id: string, f: (b: Business) => Business) => void;
  onNew: () => void;
  openTool: (fn: FnId) => void;
  openSheet: (s: Sheet) => void;
  /** The plan and website steps (firstSteps.ts): why they stopped, and starting again. */
  launch: { err: string | null; retry: () => void };
}

export type AppId = FnId | 'docs' | 'connectors' | 'inbox' | 'routines';
export interface App {
  id: AppId;
  label: Key;
  icon: React.ElementType;
  color: string;
}

/** The dock, in groups: find out, make, sell, run. */
export const APP_GROUPS: App[][] = [
  [
    { id: 'research', label: 'appResearch', icon: Telescope, color: APP_TINTS.research },
    { id: 'idea', label: 'appIdea', icon: Lightbulb, color: APP_TINTS.idea },
  ],
  [
    { id: 'site', label: 'appSite', icon: Globe, color: APP_TINTS.site },
    { id: 'brand', label: 'appBrand', icon: Palette, color: APP_TINTS.brand },
    { id: 'social', label: 'appSocial', icon: Share2, color: APP_TINTS.social },
    { id: 'ads', label: 'appAds', icon: Megaphone, color: APP_TINTS.ads },
  ],
  [
    { id: 'outreach', label: 'appOutreach', icon: Send, color: APP_TINTS.outreach },
    { id: 'leads', label: 'appLeads', icon: UserSearch, color: APP_TINTS.leads },
    { id: 'pipeline', label: 'appPipeline', icon: TrendingUp, color: APP_TINTS.pipeline },
  ],
  [
    { id: 'docs', label: 'appDocs', icon: FileText, color: APP_TINTS.docs },
    { id: 'inbox', label: 'appInbox', icon: Inbox, color: APP_TINTS.inbox },
    { id: 'routines', label: 'appRoutines', icon: CalendarClock, color: APP_TINTS.routines },
    { id: 'connectors', label: 'appConnectors', icon: Plug, color: APP_TINTS.connectors },
  ],
];
export const APPS: App[] = APP_GROUPS.flat();
export const appOf = (id: AppId) => APPS.find((a) => a.id === id)!;
export const isFn = (id: AppId): id is FnId => id in SPECS;

export const TIER_WORD: Record<Tier, Key> = { fast: 'tierFast', balanced: 'tierBalanced', deep: 'tierDeep' };

export const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The first web address in the brief: the site of a business that already has one. */
export function siteOf(brief: string): string | null {
  const m = /\bhttps?:\/\/[^\s,;)]+|\b[a-z0-9-]+(?:\.[a-z0-9-]+)*\.(?:com|it|de|at|ch|eu|net|org|io|app|shop|store)\b(?:\/[^\s,;)]*)?/i.exec(brief);
  if (!m) return null;
  return /^https?:\/\//i.test(m[0]) ? m[0] : `https://${m[0]}`;
}

/** What to do next: three tools no bot has worked on yet, most useful first for how the business
 *  started. `skip` turns the list for the refresh button. */
export function suggestions(b: Business, skip = 0): FnId[] {
  const order: FnId[] =
    b.start === 'find' || b.start === 'fuzzy'
      ? ['idea', 'research', 'brand', 'site', 'leads', 'social']
      : b.start === 'site'
        ? ['research', 'leads', 'social', 'ads', 'brand', 'outreach']
        : ['research', 'brand', 'site', 'leads', 'social', 'ads'];
  const open = order.filter((fn) => !b.bots[fn]);
  if (open.length <= 3) return open;
  const from = (skip * 3) % open.length;
  return [...open.slice(from), ...open.slice(0, from)].slice(0, 3);
}

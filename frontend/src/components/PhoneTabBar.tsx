import React from 'react';
import { badgeText } from '../away';

export interface PhoneTabItem<T extends string> {
  id: T;
  label: string;
  icon: React.ReactNode;
  badge?: number;
  /** amber = needs you (Inbox); violet = an offer, like the Idea jar's ready takes; neutral = new, nothing to do (31c). */
  badgeTone?: 'amber' | 'violet' | 'neutral';
  /** What the count means, for the aria-label: "Inbox, 2 waiting" / "Jar, 2 takes ready". */
  badgeNoun?: string;
}

/** The phone's bottom tab bar (spec A6, new-look-layers 4): 65px (52px raised tabs, 6px above and
 *  below, a 1px top border) plus the home-indicator inset, the app's own violet palette, the raised active tab and an 18px count (amber only for a real ask) on the icon's top-right. */
export function PhoneTabBar<T extends string>({
  label,
  tabs,
  active,
  onSelect,
}: {
  label: string;
  tabs: PhoneTabItem<T>[];
  active: T;
  onSelect: (id: T) => void;
}) {
  return (
    <nav
      aria-label={label}
      data-tab-bar
      className={`shrink-0 grid ${tabs.length >= 5 ? 'grid-cols-5' : 'grid-cols-4'} gap-1 px-2 pt-1.5 border-t border-ink/[0.07] bg-canvas pb-[calc(6px+env(safe-area-inset-bottom))]`}
    >
      {tabs.map((t) => {
        const on = t.id === active;
        return (
          <button
            key={t.id}
            type="button"
            aria-current={on ? 'page' : undefined}
            aria-label={t.badge ? `${t.label}, ${t.badge} ${t.badgeNoun ?? 'waiting'}` : undefined}
            data-tab={t.id}
            onClick={() => onSelect(t.id)}
            className={`kw-raise h-[52px] rounded-[14px] flex flex-col items-center justify-center gap-0.5 text-meta leading-4 font-medium focus-visible:outline focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-focus ${
              on ? 'kw-raise-on' : 'text-muted hover:text-ink'
            }`}
          >
            <span className="relative">
              {t.icon}
              {!!t.badge && (
                <span
                  aria-hidden="true"
                  data-tab-badge
                  data-tone={t.badgeTone ?? 'amber'}
                  className={`absolute top-[-4px] left-[10px] h-[18px] min-w-[18px] px-1 rounded-full ${
                    t.badgeTone === 'violet'
                      ? 'bg-accent text-on-accent text-meta leading-[18px] font-semibold text-center ring-2 ring-sunken'
                      : t.badgeTone === 'neutral'
                        ? 'bg-zinc-600 text-zinc-50 text-meta leading-[18px] font-semibold text-center'
                        : 'bg-warn text-raised text-meta leading-[18px] font-semibold text-center'
                  }`}
                >
                  {badgeText(t.badge)}
                </span>
              )}
            </span>
            {t.label}
          </button>
        );
      })}
    </nav>
  );
}

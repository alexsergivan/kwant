// The desk's dropdown: a pill that opens a rounded list under it, in place of the browser's own select.
// Arrow keys move, Enter picks, Escape or a click outside closes.
import React, { useEffect, useId, useRef, useState } from 'react';
import { Check, ChevronDown } from 'lucide-react';

export interface MenuItem<V extends string> {
  value: V;
  label: string;
  /** A second, quieter line (a model's engine, a style's mood). */
  hint?: string;
  /** A group heading shown above this item when it differs from the one before. */
  group?: string;
}

export function Menu<V extends string>({ value, items, onChange, label, className = '', strong = false, align = 'left' }: {
  value: V;
  items: MenuItem<V>[];
  onChange: (v: V) => void;
  label: string;
  className?: string;
  strong?: boolean;
  align?: 'left' | 'right';
}) {
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState(0);
  const box = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const id = useId();
  const cur = items.find((i) => i.value === value);
  useEffect(() => {
    if (!open) return;
    setAt(Math.max(0, items.findIndex((i) => i.value === value)));
    const off = (e: PointerEvent) => !box.current?.contains(e.target as Node) && setOpen(false);
    document.addEventListener('pointerdown', off);
    return () => document.removeEventListener('pointerdown', off);
  }, [open]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (open) list.current?.querySelector<HTMLElement>(`[data-i="${at}"]`)?.scrollIntoView({ block: 'nearest' });
  }, [open, at]);
  const pick = (v: V) => {
    onChange(v);
    setOpen(false);
  };
  const key = (e: React.KeyboardEvent) => {
    if (!open) {
      if (['ArrowDown', 'ArrowUp', 'Enter', ' '].includes(e.key)) (e.preventDefault(), setOpen(true));
      return;
    }
    if (e.key === 'Escape') (e.preventDefault(), e.stopPropagation(), setOpen(false));
    else if (e.key === 'ArrowDown') (e.preventDefault(), setAt((i) => Math.min(items.length - 1, i + 1)));
    else if (e.key === 'ArrowUp') (e.preventDefault(), setAt((i) => Math.max(0, i - 1)));
    else if (e.key === 'Enter' || e.key === ' ') (e.preventDefault(), items[at] && pick(items[at].value));
    else if (e.key === 'Tab') setOpen(false);
  };
  return (
    <div ref={box} className={`biz-menu ${className}`}>
      <button
        type="button"
        className={`biz-menu-btn ${strong ? 'font-semibold' : ''}`}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        aria-activedescendant={open ? `${id}-${at}` : undefined}
        aria-label={`${label}: ${cur?.label ?? ''}`}
        onClick={() => setOpen((o) => !o)}
        onKeyDown={key}
      >
        <span className="truncate">{cur?.label ?? label}</span>
        <ChevronDown size={14} className="biz-menu-chev shrink-0" aria-hidden="true" />
      </button>
      {open && (
        <ul ref={list} id={id} role="listbox" aria-label={label} className="biz-menu-list" data-align={align}>
          {items.map((it, i) => (
            <React.Fragment key={it.value}>
              {it.group && it.group !== items[i - 1]?.group && <li role="presentation" className="biz-menu-group">{it.group}</li>}
              <li
                id={`${id}-${i}`}
                data-i={i}
                role="option"
                aria-selected={it.value === value}
                data-at={i === at ? '' : undefined}
                className="biz-menu-item"
                onPointerMove={() => setAt(i)}
                onClick={() => pick(it.value)}
              >
                <span className="min-w-0 flex-1">
                  <span className="block truncate">{it.label}</span>
                  {it.hint && <span className="block truncate text-meta biz-muted">{it.hint}</span>}
                </span>
                {it.value === value && <Check size={14} className="shrink-0" aria-hidden="true" />}
              </li>
            </React.Fragment>
          ))}
        </ul>
      )}
    </div>
  );
}

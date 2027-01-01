// Escape works the same in Settings and in the dialogs over it: it closes the top one, never the
// one under it, and never throws away typed text.
//
// An inline editor handles Escape first, with `editorProps`: it closes when nothing in it is
// unsaved and otherwise does nothing. Either way it calls preventDefault, which every layer
// around it respects. Editors also mark their root `data-editor`, plus `data-unsaved` while they
// hold changes, so Escape pressed elsewhere in the layer keeps them too. Text typed into any other
// field counts as unsaved while focus stays in that field, until it's back to what it first held.
import type React from 'react';
import { RefObject, useEffect, useRef } from 'react';
import { trapFocusTarget } from './imports';

const TEXT_TYPES = new Set(['text', 'search', 'url', 'email', 'password', 'tel', 'number']);
type TextField = HTMLInputElement | HTMLTextAreaElement;
// By tag name, not `instanceof Element`: that needs the page's own Element, which a test page may not share.
export const isTextField = (el: EventTarget | null): el is TextField => {
  const tag = (el as Element | null)?.tagName;
  return tag === 'TEXTAREA' || (tag === 'INPUT' && TEXT_TYPES.has((el as HTMLInputElement).type));
};

/** Props for an inline editor's root (usually its form). `close` is left out for one that stays on screen. */
export function editorProps(unsaved: boolean, close?: () => void) {
  return {
    'data-editor': '',
    'data-unsaved': unsaved ? '' : undefined,
    onKeyDown: (e: React.KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return;
      // Clean and nothing of its own to close: the layer around it closes.
      if (!unsaved && !close) return;
      e.preventDefault();
      if (!unsaved) close?.();
    },
  };
}

/** The field focus is in, what it held when focus got there, and what it held the first time. */
type Typing = { el: TextField; value: string; first?: string } | null;

/** Whether Escape would lose something in `root`: a marked editor, or text typed into the focused field. */
export function keepsText(root: Element, typing: Typing): boolean {
  if (root.querySelector('[data-unsaved]')) return true;
  if (!typing) return false;
  const { el, value, first = value } = typing;
  return el.isConnected && root.contains(el) && !el.closest('[data-editor]') && el.value !== value && el.value !== first;
}

// `:disabled`, not `[disabled]`: a control disabled through its `<fieldset disabled>` has no attribute of its own.
const FOCUSABLE = 'button:not(:disabled), textarea:not(:disabled), input:not(:disabled), select:not(:disabled), a[href], [tabindex]:not([tabindex="-1"])';

/**
 * What Tab can reach inside `root`, in page order: what the modal trap cycles through. Hidden elements and
 * anything in an inert block are left out, so the trap sees the real first and last; `active` (the focused
 * element) always counts.
 */
export function focusTargets(root: Element, active: Element | null): HTMLElement[] {
  return [...root.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => (el.offsetParent !== null || el === active) && !el.closest('[inert]'));
}
const FOLLOWING = 4; // Node.DOCUMENT_POSITION_FOLLOWING

/**
 * A dialog that came after `root` in the page (opened from it, so above it), such as Tools over the
 * bot editor. Layers don't count: the stack already orders them, and phone Settings is a dialog
 * that comes after the bot editor in the page but sits under it.
 */
function dialogAbove(root: Element): boolean {
  return [...document.querySelectorAll('[role="dialog"], [role="alertdialog"]')].some(
    (d) => d !== root && !root.contains(d) && !d.contains(root) && !d.hasAttribute('data-escape-layer') && !!(root.compareDocumentPosition(d) & FOLLOWING),
  );
}

/** What each open layer answers to `escapeKeeps`. */
const keeping = new WeakMap<Element, () => boolean>();
/** Whether Escape would leave this layer open because something typed or changed in it would be lost. */
export const escapeKeeps = (root: Element): boolean => keeping.get(root)?.() ?? false;
/** What each open layer answers to `slideKeeps`. */
const typedIn = new WeakMap<Element, () => boolean>();
/** Whether a slide would lose something: what Escape keeps, and text typed into any field of the layer, focused or not. A saved value left read-only doesn't count. */
export const slideKeeps = (root: Element): boolean => escapeKeeps(root) || (typedIn.get(root)?.() ?? false);

/** Open layers, oldest first. Only the last one acts on Escape. */
const layers: object[] = [];

export interface LayerOptions {
  /** Changes held by the layer itself, such as a dialog's own form. */
  unsaved?: boolean;
  /** Something that isn't a layer is on top, checked when Escape is pressed. Dialogs default to one opened after them. */
  covered?: () => boolean;
  /** A dialog: focus moves in when it opens, Tab stays inside, and focus goes back to the opener when it closes. */
  modal?: boolean;
  /** Where focus goes when the opener is gone. */
  fallback?: () => HTMLElement | null | undefined;
}

/**
 * Escape closes this layer when it's on top and nothing in it is unsaved. The decision waits for
 * every keydown listener, so a dialog or editor inside that handles Escape (preventDefault) wins
 * whatever order the listeners were added in.
 */
export function useEscapeLayer(rootRef: RefObject<HTMLElement | null>, open: boolean, close: () => void, opts: LayerOptions = {}) {
  const latest = useRef({ close, opts });
  latest.current = { close, opts };
  // Read while rendering: an autoFocus inside would take focus before any effect runs.
  const opener = useRef<HTMLElement | null>(null);
  const wasOpen = useRef(false);
  if (open && !wasOpen.current && typeof document !== 'undefined') opener.current = document.activeElement as HTMLElement | null;
  wasOpen.current = open;

  useEffect(() => {
    if (!open) return;
    const me = {};
    layers.push(me);
    const root = rootRef.current;
    root?.setAttribute('data-escape-layer', '');
    const modal = !!latest.current.opts.modal;
    let typing: Typing = null;
    const firstSeen = new Map<TextField, string>();
    const track = (el: Element | null) => {
      if (!isTextField(el)) return;
      if (!firstSeen.has(el)) firstSeen.set(el, el.value);
      typing = { el, value: el.value, first: firstSeen.get(el) };
    };
    const onFocus = (e: FocusEvent) => track(e.target as Element);
    root?.addEventListener('focusin', onFocus);
    if (root) keeping.set(root, () => !!latest.current.opts.unsaved || keepsText(root, typing));
    if (root) typedIn.set(root, () => [...firstSeen].some(([el, first]) => el.isConnected && root.contains(el) && !el.readOnly && !el.closest('[data-editor]') && el.value !== first));
    // A dialog root with no tabindex can't take focus, so focus would stay in the page behind: give it -1 for as
    // long as the dialog is open (and take it back only if we added it).
    const madeFocusable = modal && !!root && !root.hasAttribute('tabindex');
    if (madeFocusable) {
      root.setAttribute('tabindex', '-1');
      root.setAttribute('data-escape-focus', '');
    }
    if (root?.contains(document.activeElement)) track(document.activeElement);
    else if (modal) root?.focus();

    const timers = new Set<number>();
    const onKey = (e: KeyboardEvent) => {
      if (layers[layers.length - 1] !== me || !root) return;
      const { opts: o } = latest.current;
      // Focus inside, or lost to <body> (a button that disabled itself while it had focus drops it there) with
      // nothing else over the dialog.
      const a = document.activeElement;
      const lost = !a || a === document.body;
      if (e.key === 'Tab' && modal && (root.contains(a) || (lost && !(o.covered ? o.covered() : dialogAbove(root))))) {
        const items = focusTargets(root, a);
        if (!items.length) {
          // Nothing to reach (every control disabled while it works): focus waits on the dialog itself.
          e.preventDefault();
          root.focus();
          return;
        }
        const next = trapFocusTarget(items.length, items.indexOf(a as HTMLElement), e.shiftKey);
        if (next === null) return;
        e.preventDefault();
        items[next].focus();
        return;
      }
      if (e.key !== 'Escape' || (o.covered ? o.covered() : dialogAbove(root))) return;
      const t = window.setTimeout(() => {
        timers.delete(t);
        if (e.defaultPrevented || !root.isConnected || escapeKeeps(root)) return;
        latest.current.close();
      });
      timers.add(t);
    };
    window.addEventListener('keydown', onKey);
    return () => {
      layers.splice(layers.indexOf(me), 1);
      root?.removeAttribute('data-escape-layer');
      if (root) keeping.delete(root);
      if (root) typedIn.delete(root);
      root?.removeEventListener('focusin', onFocus);
      window.removeEventListener('keydown', onKey);
      timers.forEach((t) => window.clearTimeout(t));
      if (madeFocusable) {
        root.removeAttribute('tabindex');
        root.removeAttribute('data-escape-focus');
      }
      if (!modal) return;
      // Only when focus was lost with the dialog: a choice that moved it on (a link) keeps it.
      const a = document.activeElement;
      if (a && a !== document.body && a.isConnected) return;
      const o = opener.current;
      const back = o && o !== document.body && o.isConnected && !o.closest('[inert]') ? o : latest.current.opts.fallback?.();
      back?.focus();
    };
  }, [open]);
}

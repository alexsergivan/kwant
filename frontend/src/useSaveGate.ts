import { RefObject, useEffect, useState } from 'react';
import { SaveGate, saveGate, storeApi } from './passwordStore';

/**
 * Whether a token can be saved right now, for a form that shows its field only when the answer is `open`.
 * Read once `on`, before the person types ('checking' until then). A failed read leaves the form open: the
 * server's 409 still catches it. While a card is up it's read again when the person comes back to this window,
 * so Bitwarden unlocked or approvals changed elsewhere opens the form.
 */
export function useSaveGate(on: boolean): [SaveGate | 'checking', (gate: SaveGate) => void] {
  const [gate, setGate] = useState<SaveGate | 'checking'>('checking');
  useEffect(() => {
    if (!on || gate === 'open') return undefined;
    let live = true;
    const read = () => void storeApi.peek().then(
      (s) => live && setGate(saveGate(s)),
      () => live && gate === 'checking' && setGate('open'),
    );
    if (gate === 'checking') read();
    else window.addEventListener('focus', read);
    return () => {
      live = false;
      window.removeEventListener('focus', read);
    };
  }, [on, gate]);
  return [gate, setGate];
}

/**
 * Puts the focus on a choice's first button when it comes up (`card` is its selector, null while there is none): the
 * button pressed before is off or gone by then. The first way on can be off until the store has answered, so it's
 * tried again for a moment.
 */
export function useFocusOnCard(root: RefObject<HTMLElement | null>, card: string | null): void {
  useEffect(() => {
    if (!card) return undefined;
    let tries = 0;
    let h = 0;
    const land = () => {
      const first = root.current?.querySelector<HTMLButtonElement>(`${card} button`);
      if (first && !first.disabled) first.focus();
      else if (++tries < 30) h = window.setTimeout(land, 50);
    };
    h = window.setTimeout(land, 0);
    return () => window.clearTimeout(h);
  }, [root, card]);
}

// kwant Cloud H2 (kwant-cloud/h2-hosted-ui): whether this kwant runs on kwant Cloud, read once from GET /api/hosted
// (H1, #2179). Every hidden row and every Cloud wording keys off `useHosted()`. Your own kwant answers
// {"hosted": false}, and a failed or odd answer counts as not hosted, so nothing changes there.

import { useEffect, useSyncExternalStore } from 'react';

export interface HostedInfo {
  hosted: boolean;
  /** kwant.si's account page (plan, payments, invoices); null when the service didn't set one. */
  accountUrl: string | null;
}

export const NOT_HOSTED: HostedInfo = { hosted: false, accountUrl: null };

/** What the answer means; anything but `hosted: true` is your own kwant. Only https account links are kept. */
export function parseHosted(body: unknown): HostedInfo {
  if (!body || typeof body !== 'object') return NOT_HOSTED;
  const b = body as { hosted?: unknown; account_url?: unknown };
  if (b.hosted !== true) return NOT_HOSTED;
  const url = typeof b.account_url === 'string' && /^https:\/\//i.test(b.account_url) ? b.account_url : null;
  return { hosted: true, accountUrl: url };
}

let current: HostedInfo = NOT_HOSTED;
let asked: Promise<void> | null = null;
const listeners = new Set<() => void>();

const set = (next: HostedInfo) => {
  if (next.hosted === current.hosted && next.accountUrl === current.accountUrl) return;
  current = next;
  listeners.forEach((l) => l());
};

/** Reads /api/hosted once per page load (again only after a failure). */
export function loadHosted(fetcher: typeof fetch = fetch): Promise<void> {
  asked ??= fetcher('/api/hosted')
    .then((r) => (r.ok ? r.json() : null))
    .then((b) => set(parseHosted(b)))
    .catch(() => {
      asked = null;
      set(NOT_HOSTED);
    });
  return asked;
}

export const hostedStore = {
  get: (): HostedInfo => current,
  subscribe: (l: () => void) => {
    listeners.add(l);
    return () => {
      listeners.delete(l);
    };
  },
  /** Tests and screenshots: set the answer without a server. */
  prime: (info: HostedInfo) => {
    asked = Promise.resolve();
    set(info);
  },
  reset: () => {
    asked = null;
    set(NOT_HOSTED);
  },
};

/** Whether this kwant is on kwant Cloud. False until the answer comes, and on any failure. */
export function useHosted(): HostedInfo {
  useEffect(() => {
    void loadHosted();
  }, []);
  return useSyncExternalStore(hostedStore.subscribe, hostedStore.get, hostedStore.get);
}

/** The Settings page that holds AI and usage is called "kwant AI" on Cloud; your own kwant keeps "Usage". */
export const KWANT_AI_LABEL = 'kwant AI';

/**
 * What the AI is called here, whichever model ran: "kwant AI" on Cloud, where every bot runs on it and its model
 * names ("kwant-ai/everyday") are our own. Null on your own kwant: each place names the model itself.
 */
export const aiNameHere = (hosted = hostedStore.get().hosted): string | null => (hosted ? KWANT_AI_LABEL : null);
export const MANAGED_BY_CLOUD = 'Managed by kwant Cloud';

// The first load's lists (/api/kwants, /api/channels, /api/teams). A server short of process slots answered random
// 500s (zombie-pids-teams, Dec 6): a 500 body stored as the bot list crashed the page, and a failed /api/teams left
// the Bots list flat for good. A non-ok answer, a network error or anything but a JSON array is a failure here.

/** Waits before each retry: four tries over about five seconds. */
export const FIRST_LOAD_RETRY_MS = [500, 1500, 3000];

/** One GET of a list: the array, or null when it failed. */
export async function fetchList(url: string): Promise<unknown[] | null> {
  try {
    const res = await fetch(url);
    if (!res.ok) return null;
    const body: unknown = await res.json();
    return Array.isArray(body) ? body : null;
  } catch {
    return null;
  }
}

/** fetchList, tried again after each wait in `delays` while it fails and `live()` holds. Null when every try failed. */
export async function fetchListRetrying(url: string, live: () => boolean = () => true, delays: number[] = FIRST_LOAD_RETRY_MS): Promise<unknown[] | null> {
  let list = await fetchList(url);
  for (const ms of delays) {
    if (list || !live()) break;
    await new Promise((r) => setTimeout(r, ms));
    if (!live()) break;
    list = await fetchList(url);
  }
  return list;
}

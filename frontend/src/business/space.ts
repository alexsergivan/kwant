// Which spaces are Business spaces: they open on the desk, with no bot list beside it.
// shortcut: kept in this browser like the businesses themselves (otto.ts); move to the server's space row when spaces sync across devices.
const KEY = 'kwnt.businessSpaces';

function read(): string[] {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) || '[]');
    return Array.isArray(v) ? v.filter((x) => typeof x === 'string') : [];
  } catch {
    return [];
  }
}

export const isBusinessSpace = (spaceId: string) => read().includes(spaceId);

export function markBusinessSpace(spaceId: string) {
  try {
    localStorage.setItem(KEY, JSON.stringify([...new Set([...read(), spaceId])]));
  } catch {
    // private mode: the space opens as an ordinary one
  }
}

/** Fetch the desk's code before it's needed, so opening it is instant. */
export const preloadBusiness = () => import('./BusinessView');

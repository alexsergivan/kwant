// F4: the wishlist's lazy chunk; only a pocket whose kit is `wishlist` loads it. One chunk serves the guest page and
// the owner's page (#host= or #remote=), so its CSS ships once and a phone pays for it once.
import './wish.css';
import { WishlistApp, type WishEnv } from './app';
import { WishlistHost } from './host';

export { WishlistApp, WishlistHost };

/** The owner's page for a one-time remote token (#remote=) or a host key (#host=, even empty), else the guest page. */
export function wishlist(root: HTMLElement, env: Omit<WishEnv, 'random'>, code: string, host?: string, remote?: string) {
  return remote !== undefined
    ? new WishlistHost(root, env, code, remote || undefined, 'token')
    : host !== undefined
      ? new WishlistHost(root, env, code, host || undefined)
      : new WishlistApp(root, { ...env, random: (b) => crypto.getRandomValues(b) }, code);
}

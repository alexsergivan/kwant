// mac-link: the parts of Plugins & MCPs that are about the person's own Mac. One section per Mac between Connected and
// Add an app, or a card that says how to get one. The rows are the page's own. Design: autonomy/mac-link/design.md.
import React from 'react';
import { LinkedMac, macName, offlineText } from '../deviceLink';
import { MAC_DOWNLOAD_URL } from '../pwa';

/** A small Mac on the kit's pixel grid. */
export const PixelMac: React.FC<{ size?: number; className?: string }> = ({ size = 16, className = '' }) => (
  <svg width={size} height={size} viewBox="0 0 7 7" shapeRendering="crispEdges" fill="currentColor" aria-hidden="true" className={`shrink-0 ${className}`.trim()} data-pixel-mac="">
    <path d="M1 1h5v1H1zM1 2h1v2H1zM5 2h1v2H5zM1 4h5v1H1zM0 5h7v1H0z" />
  </svg>
);

/** "On Oleks’s Mac · Online" and its rows. */
export const MacSection: React.FC<{ mac: LinkedMac; now: number; children: React.ReactNode }> = ({ mac, now, children }) => {
  const id = `plg-mac-${mac.id}`;
  return (
    <section className="plg-sec" data-device-group={mac.id} data-device-online={mac.online} aria-labelledby={id}>
      <div>
        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-0.5">
          <span className="inline-flex min-w-0 items-center gap-2.5">
            <PixelMac className="text-accent-ink" />
            <h2 id={id} className="m-0 min-w-0 text-ui font-semibold text-ink [overflow-wrap:anywhere]">
              On <bdi>{macName(mac.label)}</bdi>
            </h2>
          </span>
          <span className={`inline-flex items-center gap-1.5 text-meta font-medium ${mac.online ? 'text-ok' : 'text-muted'}`} data-device-status>
            <span aria-hidden="true" className={`plg-dot shrink-0 ${mac.online ? 'bg-current' : ''}`} />
            {mac.online ? 'Online' : offlineText(mac.last_seen, now)}
          </span>
        </div>
        <p className="plg-text mt-1 text-meta text-muted">
          {mac.online ? 'These run on your Mac. Bots can use them while kwant is open there.' : 'Bots can’t use these right now. Open kwant on your Mac to bring them back.'}
        </p>
      </div>
      <div className="plg-card plg-c">
        <ul className="m-0 list-none p-0">{children}</ul>
      </div>
    </section>
  );
};

/** Under "Your own MCP server" while no Mac shares anything here. `getApp`: off on a phone, in the Mac app and once a Mac is linked. */
export const NoMacCard: React.FC<{ getApp: boolean; btn: string }> = ({ getApp, btn }) => (
  <div className="plg-c">
    <div className="plg-card plg-own" data-no-mac>
      <span aria-hidden="true" className="plg-mark border border-hairline text-muted">
        <PixelMac size={18} />
      </span>
      <div className="min-w-0">
        <h3 className="m-0 text-ui font-semibold text-ink">Apps on your own Mac</h3>
        <p className="plg-text text-meta text-muted">Open this server in the kwant Mac app, then choose Share in its menu bar menu.</p>
      </div>
      {getApp && (
        <a href={MAC_DOWNLOAD_URL} target="_blank" rel="noopener noreferrer" className={btn}>
          Get the Mac app<span className="sr-only"> (opens in a new tab)</span>
        </a>
      )}
    </div>
  </div>
);

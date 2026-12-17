### Added
- When kwant loses its live connection, a quiet "Offline · reconnecting…" line shows after a few seconds, Send waits and keeps your text, and "Back online" shows when it reconnects (#2321)

### Fixed
- A bot's "Working" clock keeps counting from when the turn started after you refresh the page, instead of starting again at 0:00 (#2321)
- After kwant restarts behind a reverse proxy (Caddy, nginx, Cloudflare), live updates come back by themselves instead of needing a page reload, and a browser signed out from another device goes to the sign-in screen (#2321)

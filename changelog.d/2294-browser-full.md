### Fixed
- kwant no longer says the browser is full while it still has room. When room is needed, the browser page of a team
  that is not using it is closed, least recently used first; its cookie sign-ins are kept (#2294)
- When the browser really is full, kwant keeps closing pages and retrying a step on its own for a few minutes before
  giving up, and never tells a job to close a page or say "continue" itself (#2294)

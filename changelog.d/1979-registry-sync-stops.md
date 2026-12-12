### Fixed
- A misbehaving MCP registry no longer makes Find a tool's background sync read and store thousands of pages it then
  throws away; the sync stops at its 400,000-entry limit or when the registry repeats itself (#1979)

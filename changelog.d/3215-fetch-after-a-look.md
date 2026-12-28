### Fixed
- When a bot looks around first and then fetches from GitHub in the same command, the fetch now uses your connected GitHub account too, so it no longer fails on a private repository (#3215)
- When a bot only opens a web page with `curl`, that no longer counts as changing something (#3215)

### Changed
- When a board task fails because Claude, Codex or Grok couldn't be started, kwant now waits 1 minute, then 5, before it tries again, and the board shows when. Before, it tried again at once, and only once (#2811)

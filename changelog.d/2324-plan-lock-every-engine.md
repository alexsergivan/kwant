### Fixed
- A Framework change that stops before the build now holds Codex, grok and API-engine bots (and every bot's app
  tools) to planning documents until the plan is approved, as it already held Claude; other CLIs wait for the
  approval. The decided reply to a held question is held the same way: it could write code early (#2324)

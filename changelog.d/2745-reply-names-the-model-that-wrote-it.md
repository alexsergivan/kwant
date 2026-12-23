### Changed
- With "Run Claude inside the VM" on, "Opus" and "Sonnet" are named after the Claude Code in the VM, now 2.1.353: they read as 5.5 there until the VM moves to 2.1.354 or newer (#2745)
- Letters and documents read with a Claude API key and no model picked now use Sonnet 5.6, the same Sonnet the model picker offers (#2745)

### Fixed
- A Claude reply's "Ran on" line, the bar and the bot's badge name the model that wrote the reply, also after "Opus" or "Sonnet" has moved to a newer one. Older replies that didn't save it say "Claude Opus" with no version (#2745)

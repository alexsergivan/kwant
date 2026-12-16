### Fixed
- The Computer card in Settings never shows an unavailable mode as selected, and VM says "VM needs Docker on this computer. Install it, or use Local." with the install command in a copyable code block instead of raw orange text (#1799, #2304)
- The Local and VM cards in Settings fill their column evenly instead of shrinking to their text width (#1799, #2304)
- A bot browser call no longer wrongly says Docker needs installing when Docker is running but a command of its just failed (a build, a taken name or port); the person's browser panel shows the same "VM needs Docker" line as the Settings card instead of a bot's wording (#1799, #2304)

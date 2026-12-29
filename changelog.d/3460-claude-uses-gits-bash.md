### Changed
- On Windows, Claude runs its commands in Git's bash, as kwant itself does. Without Git for Windows, the bot tells you how to install it when a step needs a command (#3460)

### Fixed
- On a Windows computer without Git, Claude can read and write files again (#3460)

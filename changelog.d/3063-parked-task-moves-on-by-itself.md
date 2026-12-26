### Fixed
- A task that waits for a teammate's result goes on by itself once everything it needs can be read again, without a restart; if that takes longer, the chat says so once (#3063)
- A task retried after it couldn't start is no longer started a second time by the task it once waited for (#3063)
- A task that waits for one that no longer exists ends with the reason instead of waiting for ever (#3063)

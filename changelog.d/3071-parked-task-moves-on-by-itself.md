### Fixed
- A task that waits for a teammate's result goes on by itself once everything it needs can be read again, without a restart; if that takes more than a few minutes, the chat says so once (#3071)
- Retrying a task that couldn't start no longer makes it start a second time when the task it once waited for finishes (#3071)
- A task that waits for one that no longer exists ends with the reason instead of waiting for ever (#3071)

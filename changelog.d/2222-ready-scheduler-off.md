### Fixed
- `/api/ready` no longer reports a copy started with `KWNT_SCHEDULER=off` as not ready: its `scheduler` check passes and says `"off": true` instead of failing with "the scheduler is not running" (#2222)

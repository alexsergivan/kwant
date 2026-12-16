### Added
- A team's Framework no longer stops after a step: kwnt carries it on by itself, loops review and fix until the review is clean, and says so when it is stuck. When a step sits for 10 minutes with nothing running, its bot gets a turn to carry on (at most 3); after that the change shows as Stuck in Needs attention. A review that finds critical or important problems sends the Build back with them, up to 3 rounds (#2287)
- A team bot's commits now have an author: when neither the repo nor your git settings name one, the bot's turn uses its own name and `<bot>@kwnt.local` (#2287)

### Fixed
- A Framework step now moves on when the bot writes its `Done:` line near the top of its reply, not only as the very last line (#2287)
- On a Framework set to never stop, bots no longer ask you to approve the design or plan and then wait: they decide, say what they decided and go on. A yes on the bot's own question card counts as that step's approval (#2287)
- A change whose first step never started no longer blocks your next request for a day: after an hour, a new request starts a new change (#2287)

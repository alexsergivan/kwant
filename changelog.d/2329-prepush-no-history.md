### Fixed
- A push from a shallow clone, a folder without the base branch or an orphan branch is now checked instead of
  failing with "shares no history with main": kwant fetches the base itself, and a push it still can't check waits
  for you with a plain next step instead of promising a re-run (#2329)

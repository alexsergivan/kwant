### Fixed
- A bot's `git -C` with `..` through a symlink can no longer pass kwant's pre-push check as a push in its own folder
  while git runs in another repo (#2310)

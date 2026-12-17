### Fixed
- Bots can push with a full path to their own folder or after a short wait, kwant waits for its pre-push check instead
  of telling them to try again, and Push anyway on a bot's git push now pushes that commit right away (#2292)

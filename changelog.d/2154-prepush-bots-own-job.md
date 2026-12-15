### Changed
- A blocked or failed pre-push card is the bots' own job to clear: deny text no longer invites
  "push anyway" or overriding the card, a finding that doesn't apply gets answered in the commit
  message instead of asked about, and kwant resumes the author's own turn once a blocked push's
  turn has ended, up to 5 tries, stopping early if the same findings repeat (#2154)

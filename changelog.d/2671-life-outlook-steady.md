### Fixed
- Life asks Outlook for calendar times in UTC, so a time zone Microsoft doesn't list can't stop the sync, and an
  Outlook mail sync stops fetching mails while kwant's reader has to wait, which saves Composio reads (#2671)

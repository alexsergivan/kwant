### Fixed
- A bot that asked you to sign in and never got a Done no longer stays locked out of its browser: after 30 minutes, its next try closes the old card, says so in the chat and carries on. If the site still wants you to sign in it asks again with a new card, but your phone hears about it at most once in 12 hours (#2782)
- Pressing Done or Decline on an old "needs you" card now makes the bot carry on with the newest job the card was blocking, instead of going back to what it was doing when it first asked (#2782)

### Fixed
- A bot whose sign-in card nobody answered can use its browser again: if the card is at least 30 minutes old when the bot next needs the browser, kwant closes it, says so in the chat and lets the bot carry on. If the site still needs you to sign in, the bot asks again with a new card, but sends no second notification about that site within 12 hours (#2782)
- Pressing Done or Skip on an old "needs you" card now makes the bot carry on with the newest job the card was blocking, instead of going back to what it was doing when it first asked (#2782)

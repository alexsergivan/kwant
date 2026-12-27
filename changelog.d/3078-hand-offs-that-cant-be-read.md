### Fixed
- When kwant can't look up a bot's hand-offs for a moment, it no longer takes that as "there are none". A team lead isn't pushed on while its team may still be working or a question is open, and its reply isn't marked done too early (#3078)
- The same task isn't sent to a bot twice when kwant can't check whether the bot just got it. Whoever sent it hears that it wasn't sent and can try again (#3078)

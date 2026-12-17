### Fixed
- kwant now also pauses the turn, instead of posting the message as the bot's answer or failing the hand-off, when
  Claude says "You've reached your Fable limit", "You've hit your channel's monthly spend limit", "You've hit your
  team's shared budget", "You're out of usage credits", "You're out of extra usage", "Your org is out of usage" or
  "Fable 5 requires usage credits". It carries on at the reset time Claude gives, or after an hour when it gives none
  (#2318)

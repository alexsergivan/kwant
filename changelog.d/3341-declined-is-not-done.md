### Fixed
- When a model on an API key declines a request, the bot now says so in one line that names the model, instead of showing an empty or half answer as if it were done. A routine or hand-off that ended this way counts as failed and isn't run again by itself (#3341)
- A routine whose model call failed is now shown as failed, not as done (#3341)
- A reply from a Custom API account that was cut at its output limit now says so (#3341)

### Fixed
- When a model on an API key declines a request, nothing kwant starts by itself asks that model again: no continuation for a missing picture, no "keep going" turn, no retry for a busy browser page, no second try at a Dev mode card (#3359)
- A routine or hand-off that ran out of model calls and whose automatic continuation ended with an error now counts as failed, with the reason. What it had written stays in the chat (#3359)
- A reply from a Custom API account that broke off midway now makes a routine or hand-off fail with the reason, instead of passing for a finished answer. A chat still shows what arrived (#3359)

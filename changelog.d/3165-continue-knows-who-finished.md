### Fixed
- Continue, after the pause at 64 hand-offs, no longer leaves out a teammate whose awaited teammate had finished in the meantime: it starts with that result, and the ones behind it follow in order (#3165)
- A teammate that is still on an older task of its own and also has to wait for someone now waits for both, and gets the result it waited for (#3165)

### Added
- Dev mode: the Code structure check on the card before a push now reads Rust, Go, C#, C/C++, PHP and Ruby too: functions that got more tangled and files that grew too big. A push in several languages is checked in each, and the row says what wasn't checked. On first use it downloads tree-sitter's parsers (2 MB) (#3483)

### Fixed
- Dev mode: the Code structure check of JS/TS, Python and Java works when the temp folder is behind a link, as on a Mac (#3483)

### Fixed
- Task contracts: a folder in "must not change" written without its trailing slash (src/screen) now covers the files under it, so the verifier flags them and the inbox no longer shows it as met; src/screenshot.rs is still not covered (#2267)

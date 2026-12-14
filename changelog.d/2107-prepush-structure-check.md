### Added
- Dev mode's pre-push card has an optional Code structure tile: it lists only the import cycles, folder cycles, hubs, big files and tangled functions a push adds, in plain words with a fix, and never blocks a push. It covers JS/TS, Python and Java, and runs Archify's Code Analysis (MIT) in a locked-down node sandbox, fetched once from a pinned, checksummed commit (#2107)

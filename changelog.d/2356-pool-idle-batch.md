### Changed
- Pocket apps' background check every 5 s now reads the database on one connection instead of one per read, and the
  Ollama check every 15 s does the same, so database connections left unused can close while kwant is idle (#2356)

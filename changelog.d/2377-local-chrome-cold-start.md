### Fixed
- kwant's local Chrome gets 45 seconds, not 20, to open its debugging port on a cold start, so a slow first launch (several bots' browsers starting at once, or a slower disk) no longer fails as "did not open its debugging port in time" (#2377)

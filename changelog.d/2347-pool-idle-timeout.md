### Changed
- kwant uses about 3 MB less memory after Find a tool syncs: database connections left unused for 10 s now close
  (#2347)
- Every database connection now writes with SQLite's `synchronous = NORMAL`: an app crash loses nothing, and a power
  cut or OS crash can lose only the last few changes, never corrupt the database (#2347)

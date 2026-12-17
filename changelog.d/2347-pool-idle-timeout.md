### Changed
- kwant uses less memory while idle: database connections a busy moment opened close again after 10 s unused, and
  every connection now writes with the intended `synchronous = NORMAL` setting (#2347)

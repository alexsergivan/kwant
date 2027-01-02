### Fixed
- Linux AppImage: GStreamer no longer scans its ~260 plugins again at every start (the mount path changed
  each time), so the first sound and dictation start without the wait (#3553)

### Fixed
- The watchdog no longer flags a lower-case path, URL or email written in a placeholder after a credential name (such
  as `API_KEY=<projects/123456789/secrets/api-key/versions/1>`) as a secret leaving (#2416)

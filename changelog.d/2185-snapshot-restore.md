### Added
- `kwnt snapshot --out <file>` writes everything kwant keeps into one file while it runs, and `kwnt restore <file>` puts it back into an empty folder. The file isn't encrypted and holds your saved passwords and keys, so keep it private. `KWNT_SCHEDULER=off` starts a restored copy that does nothing by itself, so you can look at it next to the original (#2185)

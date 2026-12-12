### Changed
- **Room to think.** On an API account or your own model server, a bot that plans has at least 10,000 tokens for thinking and its reply, and kwant waits longer for it. Before it had 4,096, and a local model could use them all up thinking and send an empty reply; now it is asked once more to write it. At low effort a reply is no longer cut off at 512 tokens: it has up to 4,096 (#1636)

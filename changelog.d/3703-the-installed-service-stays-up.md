### Fixed
- On Linux, kwant installed with the one-line installer keeps running when memory runs out and the system ends a program a bot started. Before, the whole kwant service was stopped and started again. Run the one-line installer once more to get this. If you wrote the service file yourself, add `OOMPolicy=continue` to its `[Service]` part (#3703)

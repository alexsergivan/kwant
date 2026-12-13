### Changed
- **A bot that goes round in circles is stopped.** On an API account or your own model server, a bot whose last 3 steps
  brought nothing new is told to try another way, and after 6 it has to say what it did and what is missing, and its
  reply says it was stopped. Before, it went on up to its limit of calls (#1630)

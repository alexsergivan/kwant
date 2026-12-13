### Added
- **Your own Ollama models per effort.** Name one in `OLLAMA_MODEL_FAST` or `OLLAMA_MODEL_DEEP` and light or hard work
  runs on it (#1637)

### Changed
- **A larger model plans, a smaller one does the work.** A team's lead runs on the deepest model at high effort when it
  plans work for its teammates (xhigh when the work is hard), and says what each part needs: "@Ann (fast, high): …"
  runs on the small model with more effort, "(deep, low)" on the deepest with little. Without it a planned part runs on
  the balanced model. Before, a hand-off was rated by its whole prompt and usually ran on the deepest. A model you
  pinned on a bot still wins. Without a Claude key for the analyzer, a lead plans every message of more than 12 words
  that isn't a question, so team chats on API accounts can cost more than before (#1637)
- Accounts with an OpenAI, xAI or OpenRouter key now get the effort kwant picked too, as newer Claude models already
  did, and Claude Opus 4.5, Opus 4.6 and Sonnet 4.6 get the nearest level they take. A provider that refuses the effort
  gets the request again without it (#1637)

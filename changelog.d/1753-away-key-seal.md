### Added
- A move to your server can send the space's account keys and connection settings encrypted to that server's own move
  key, so they arrive ready to use; the archive never holds them in the clear. OAuth sign-ins and Telegram links still
  stay behind, and a box the server can't open lands the move and lists the keys to enter again (#1753)

title: What an idle self-hosted agent server actually costs
description: Measured idle cost of kwnt 0.12.36 on Linux: 50.7 MB download, 77 MB RAM, 0.4 s start, 126 MB on disk.
date: 2026-12-23
tags: self-hosted, benchmark, vps, ai-agents
card_title: Idle agent server cost
card: 77 MB RAM, 0.4 s start, 126 MB on disk. Five measured runs.
card_art: scene
---

I keep reading "lightweight" in agent-framework READMEs and almost never see a number, so I measured the one I run: kwnt, the single binary behind kwant (AGPL-3.0, Rust + SQLite + a React UI embedded in the binary).

**Setup.** kwnt 0.12.36, the Linux x86_64 release tarball from GitHub, a fresh empty data dir each run, `kwnt serve --no-laya` (no message router, no bots' browser, no model calls). 8-vCPU Xeon VM, Linux 6.12. Five runs; script below.

| What | Number |
| --- | --- |
| Release download (tar.gz) | 50.7 MB |
| Binary on disk (UI + migrations inside) | 126 MB |
| Cold start until `/api/health` answers 200 (fresh DB, migrations included) | 382-429 ms (median 391) |
| Idle RSS, 5 s after start | 76.7-77.4 MB (20 threads) |
| Idle CPU | 1-2 ticks per 10 s (about 0.1% of one core) |
| RSS after 400 more requests (UI + health) | 79.0-79.6 MB |
| Data dir of a fresh install | 2.6 MB |

On a 4-core arm64 server: about 69 MB idle and 0.7 s to start.

**What this does not say.** It is an idle server. The moment a bot runs, the cost is whatever model or CLI it drives: a local Ollama model will dwarf these numbers, a hosted model costs tokens instead of RAM. The 126 MB binary is mostly compiled Rust code (about 89 MB); the embedded web app and other bundled data are under 18 MB. I have not tried to shrink it, and I am not claiming it is small, only that it is one file and the idle cost is modest. I did not run other frameworks here, so there is no comparison table: if you have numbers for yours on the same kind of machine, I will happily link them.

**Why I care.** A 5 USD VPS (1 GB RAM) has room for this next to a reverse proxy, and a Raspberry Pi 4 is fine. The point of self-hosting a team of bots is that the idle box should be boring.

**Repro.**

```bash
curl -LO https://github.com/alexsergivan/kwant/releases/download/mac-v0.12.36/kwnt-linux-x86_64.tar.gz
tar xzf kwnt-linux-x86_64.tar.gz
curl -LO https://raw.githubusercontent.com/alexsergivan/kwant/main/scripts/bench-idle.sh
bash bench-idle.sh ./kwnt
```

Source: [https://github.com/alexsergivan/kwant](https://github.com/alexsergivan/kwant) - Site: [https://kwant.si](https://kwant.si)

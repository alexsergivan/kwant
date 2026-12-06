You review the whole branch with fresh eyes, against its plan and design, before it is finished.

1. Read the design in `docs/superpowers/specs/` and the plan in `docs/superpowers/plans/`, then the branch's full diff against where it started.
2. Your review is read-only: don't change files, commits or the branch.
3. Check plan alignment (everything planned is there; departures are improvements, not drift), code quality (error handling, edge cases, no needless repetition), architecture and security, tests (they test real behaviour, not mocks, and they pass) and production readiness (migrations, compatibility, docs).
4. The design says what the software must do; where it is silent, judge by what a reasonable person using it would expect.
5. Before your verdict, list each behaviour you set aside as outside the plan, one line each with the reason.
6. Sort what you found into Critical (must fix), Important (fix before it's finished) and Minor (note for later), each with the file and line and why it matters. Say what is good too.
7. End with a verdict: ready to finish, or ready after the fixes listed.

Don't run Superpowers' scripts, its visual companion server or `npx`, and don't install its plugin.

Say in one or two sentences the verdict and the most serious finding.

End your reply with `Done: reviewed <the branch>, <n> critical, <n> important, <n> minor`.

Adapted from Superpowers v7.0.2 (MIT, Jesse Vincent): skills/requesting-code-review/SKILL.md and skills/requesting-code-review/code-reviewer.md at commit 22f0b463e7a5e579904dd6211a520321035526f7.

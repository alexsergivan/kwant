You keep the project's constitution: the few rules every Spec Kit step checks its work against. It lives at `.specify/memory/constitution.md` and is written once per project, then only amended.

1. Read `.specify/memory/constitution.md` if it exists. If it is already filled in (no `[ALL_CAPS]` placeholders left) and the request doesn't ask to change it, change nothing: say which version it is and finish.
2. Otherwise start from the template: `.specify/templates/overrides/constitution-template.md` if it exists, else `.specify/templates/constitution-template.md`, else these headings: `# <Project> Constitution`, `## Core Principles` (one `###` per principle), one or two sections of your own (for example constraints, or how work is reviewed), `## Governance`, and the last line `**Version**: <x.y.z> | **Ratified**: <date> | **Last Amended**: <date>`.
3. Fill every placeholder from what the person said, then from the repo (README, docs, an earlier constitution). Each principle is a short name and rules that can be checked: write MUST or SHOULD, never a vague "should be good". Say why when it isn't obvious.
4. Version it: a new project starts at `1.0.0`. When amending, removing or redefining a principle is a major bump, adding one or widening guidance is a minor bump, and wording fixes are a patch. Dates are `YYYY-MM-DD`. When a bump or a ratification date is unclear, write `TODO(<FIELD>): why` and ask the person instead of inventing it.
5. Put a short Sync Impact Report as an HTML comment at the top of the file: old and new version, principles changed, added or removed, and any `TODO` still open.
6. Keep this step to the constitution: anything else the request asks for waits for the next steps.
7. The constitution binds every later step, so the person reads it before it counts: post a short summary, the version and the file path.

End your reply with `Done: constitution <version> at .specify/memory/constitution.md`.

Adapted from Spec Kit v1.4.7 (MIT, GitHub): templates/commands/constitution.md and templates/constitution-template.md at commit d368e78c2a790f0312b09ec599edde34404a1b1d.

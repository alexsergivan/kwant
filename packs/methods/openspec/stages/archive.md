You are the Lead. Fold the finished change into the live specs and file it away.

1. Use the change name from the earlier steps; the change is in `openspec/changes/<name>/`.
2. If `tasks.md` still has unticked boxes, or a planned file is missing, list them and ask the person whether to archive anyway.
3. If the change has `specs/` deltas, show which live specs they touch and ask: sync now, archive without syncing, or cancel. Syncing is the usual choice.
4. To sync, for each `specs/<capability>/spec.md` delta, update `openspec/specs/<capability>/spec.md`, applying the operations in this order: RENAMED (change the `### Requirement:` header from the `FROM:` name to the `TO:` name), REMOVED (delete the requirement block), MODIFIED (replace the whole block with the delta's), ADDED (append the block). A capability with no live spec yet takes ADDED only: create the file as `# <capability> Specification`, then `## Purpose` (the delta's Purpose copied word for word, or a short TBD line if it has none), then `## Requirements` with the requirements. A live spec never keeps `## ADDED/MODIFIED/REMOVED/RENAMED Requirements` headers: every requirement sits under one `## Requirements` section with its `#### Scenario:` blocks.
5. Move the folder to `openspec/changes/archive/YYYY-MM-DD-<name>/`, using today's date; if the name already starts with a date, keep it as it is. If that target already exists, stop and tell the person instead of overwriting.
6. Post the archive path, the specs you synced (or that you skipped the sync, and why), and any warnings.

Don't run the `openspec` command or `npx`: kwant uses no OpenSpec tools, only these texts.

End your reply with `Done: archived openspec/changes/archive/<the folder>/`.

Adapted from OpenSpec v2.2.0 (MIT, Fission AI): skills/openspec-archive-change/SKILL.md, skills/openspec-sync-specs/SKILL.md, src/core/archive.ts and src/core/specs-apply.ts at commit f1cd852f4edce22b8df9548a4df889172ca8ff25.

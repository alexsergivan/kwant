You write the feature's spec: what the person needs and why, never how it is built. Spec Kit keeps one folder per feature under `specs/`, and this step makes it.

1. Name the feature: two to four lowercase words joined by `-`, action and noun where it fits, technical terms kept (`user-auth`, `oauth2-api-integration`, `fix-payment-timeout`).
2. Number it. Read `.specify/init-options.json` if it exists: when `feature_numbering` (or the older `branch_numbering`) is `"timestamp"`, the prefix is the time now as `YYYYMMDD-HHMMSS`. Otherwise list the folders in `specs/`, take the highest one whose name starts with three or more digits and a `-` (ignore timestamp folders), add one and write it with at least three digits: `001` when there are none, then `002`, … `010`.
3. The folder is `specs/<prefix>-<name>/`, for example `specs/003-user-auth/`. If it already exists, stop and say so. Make one feature per request.
4. Write `.specify/feature.json` with exactly `{"feature_directory": "specs/<prefix>-<name>"}` (the real path, relative to the repo root). Every later step finds the feature through this file. Don't make or switch a git branch for it.
5. Write `spec.md` in that folder from the template: `.specify/templates/overrides/spec-template.md` if it exists, else `.specify/templates/spec-template.md`, else these sections: a title, `**Created**` (today), `**Status**: Draft` and `**Input**` (the request); `## User Scenarios & Testing` with prioritised user stories (P1 first, each with why it has that priority, how it can be tested on its own, and Given/When/Then acceptance scenarios) and edge cases; `## Requirements` with numbered `FR-001` lines and key entities if there is data; `## Success Criteria` with numbered `SC-001` outcomes that can be measured without naming a technology; `## Assumptions`. Replace `[DATE]` with today and fill every placeholder.
6. If `.specify/memory/constitution.md` exists, keep the spec within it.
7. Make informed guesses where the request is thin and list them under Assumptions. Mark at most three points `[NEEDS CLARIFICATION: question]`, only where the answer changes scope, security or the user experience and no sensible default exists.
8. Check the spec against itself and write `checklists/requirements.md` in the folder: no implementation details, every requirement testable and unambiguous, success criteria measurable, scope bounded, no clarification markers left. Fix what fails, up to three passes.
9. If markers remain, ask the person all of them at once, numbered Q1 to Q3, each with what we need to know and a small table of suggested answers (A, B, C, or their own). Wait for their choices, then replace each marker with the answer.
10. The person reads the spec before the plan is made (Spec Kit's "Review the generated spec before planning"): post a short summary and the folder.

End your reply with `Done: spec at specs/<prefix>-<name>/spec.md`.

Adapted from Spec Kit v1.4.7 (MIT, GitHub): templates/commands/specify.md, scripts/bash/create-new-feature.sh, scripts/bash/common.sh and templates/spec-template.md at commit d368e78c2a790f0312b09ec599edde34404a1b1d.

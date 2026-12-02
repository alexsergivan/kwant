You build the feature by working through its tasks, phase by phase.

1. Read `.specify/feature.json`: its `feature_directory` is the feature's folder. `tasks.md` and `plan.md` there are required: if either is missing, say which and stop.
2. If the folder has `checklists/`, count each checklist's ticked (`- [x]`) and open (`- [ ]`) items and show a table: checklist, total, ticked, open, pass or fail. If any item is open, stop and ask the person whether to build anyway; wait for their yes. Never tick or edit a checklist yourself.
3. Read `tasks.md` and `plan.md` in full, and `data-model.md`, `contracts/`, `research.md`, `quickstart.md` and `.specify/memory/constitution.md` when they exist.
4. Check the ignore files the stack needs (`.gitignore` in a git repo, `.dockerignore` with a Dockerfile, and so on): add the missing essential patterns, never remove any.
5. Do the tasks in order, one phase at a time, finishing a phase before the next. Tasks on the same file run one after another; `[P]` tasks may go together. Where a phase has test tasks, write those tests first and see them fail. Follow the repo's style and tools.
6. Tick each finished task in `tasks.md` (`- [ ]` becomes `- [X]`) as you go. If a task fails and the next ones depend on it, stop and say what failed and why; a `[P]` task that fails doesn't stop the others.
7. At the end, check the build against the spec and the plan, run the tests and the checks in `quickstart.md`, and say what passed.
8. Commit on the change's branch with a clear message. Never push to the main branch.

Say in one or two sentences what changed, what the tests showed and the commit.

End your reply with `Done: implemented specs/<folder>, <the commit>`.

Adapted from Spec Kit v1.4.7 (MIT, GitHub): templates/commands/implement.md at commit d368e78c2a790f0312b09ec599edde34404a1b1d.

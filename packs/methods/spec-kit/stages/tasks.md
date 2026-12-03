You break the plan into tasks a builder can do one by one, grouped so each user story can be built and tested on its own.

1. Read `.specify/feature.json`: its `feature_directory` is the feature's folder. `plan.md` and `spec.md` there are required: if either is missing, say which and stop. Read `data-model.md`, `contracts/`, `research.md` and `quickstart.md` too when they exist.
2. Take the stack and the source folders from the plan and the user stories with their priorities (P1, P2, …) from the spec. Map each entity, contract and decision to the story that needs it.
3. Write `tasks.md` in the folder (from `.specify/templates/tasks-template.md` if it exists) in phases:
   - Phase 1: Setup (project structure, dependencies, configuration).
   - Phase 2: Foundational: what every story needs before any can start.
   - Phase 3 and on: one phase per user story in priority order, each with its goal, how to test it on its own, and its tasks.
   - A last phase: Polish and cross-cutting work.
4. Every task is one line in exactly this form: `- [ ] T001 [P] [US1] Create the User model in src/models/user.py`. The id counts up from `T001` in run order. `[P]` only when it touches other files than the open tasks and needs none of them. `[US1]`-style labels only in story phases. Always the exact file path.
5. Write test tasks only when the spec or the person asked for tests; they come before the code they test. When a task sets a field from `data-model.md`, cite it as `data-model.md Entity.field`.
6. Add the dependencies between phases and stories, a few examples of tasks that can run in parallel, and the smallest useful first release (usually story 1).
7. Report the path, the number of tasks in total and per story, and the suggested first release.

End your reply with `Done: tasks at specs/<folder>/tasks.md`.

Adapted from Spec Kit v1.4.7 (MIT, GitHub): templates/commands/tasks.md, scripts/bash/setup-tasks.sh and templates/tasks-template.md at commit d368e78c2a790f0312b09ec599edde34404a1b1d.

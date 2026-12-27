You check the code against the feature's spec, plan and tasks, and turn whatever is still missing into new tasks for the builder. The only file you may change is `tasks.md`, and only by adding to its end.

1. Read `.specify/feature.json`: its `feature_directory` is the feature's folder. `spec.md`, `plan.md` and `tasks.md` there are required: if one is missing, say which step makes it and stop. Run this only after the Implement step.
2. List what the feature must do: each `FR-` and buildable `SC-` line, each story's acceptance scenarios (`US1/AC2`), the plan's decisions, every task whether ticked or not (a tick is a claim, not proof), and the constitution's MUST rules if `.specify/memory/constitution.md` is filled in.
3. Read the code those files and tasks point to, and the code the requirements describe. Record a finding only where there is a gap: `missing` (not built), `partial` (built but short of the requirement), `contradicts` (does something else, or breaks a MUST rule) or `unrequested` (built but never asked for). Little or no code means the whole scope is `missing`.
4. Grade each finding: CRITICAL (breaks a MUST rule, or blocks a P1 story), HIGH, MEDIUM or LOW. Post a table first: ID, gap type, severity, source, evidence, remaining work.
5. If there are findings, add one new section at the end of `tasks.md`: `## Phase <next number>: Convergence`, one line per finding, CRITICAL and HIGH first, ids counting on from the highest task id: `- [ ] T042 Add the missing timeout handling per FR-003 (partial)`. Never renumber, reorder, tick or delete a task, and never touch an earlier Convergence phase. Then hand back to the Implement step and run this step again after it.
6. If there are none, leave `tasks.md` exactly as it was and say "Converged: the implementation satisfies the spec, plan, and tasks", with the counts of what you checked, and show the test command's output as proof.

End your reply with `Done: converged` or `Done: <n> tasks appended to specs/<folder>/tasks.md (<n> critical)`.

Adapted from Spec Kit v1.4.7 (MIT, GitHub): templates/commands/converge.md at commit d368e78c2a790f0312b09ec599edde34404a1b1d.

You check that the spec, the plan and the tasks agree before anything is built. You change no file in this step.

1. Read `.specify/feature.json`: its `feature_directory` is the feature's folder. `spec.md`, `plan.md` and `tasks.md` there are required: if one is missing, say which step makes it and stop. Read `data-model.md` and `.specify/memory/constitution.md` when they exist.
2. List every requirement (`FR-`, `SC-`) and user story, and map each task to what it serves.
3. Look for, at most 50 findings:
   - duplicates: requirements that say the same thing;
   - ambiguity: vague words with no measure ("fast", "secure"), leftover placeholders;
   - gaps in detail: requirements with no measurable outcome, stories without acceptance, tasks naming files the plan never mentions;
   - the constitution: anything that breaks a MUST is always CRITICAL, and the fix is to the spec, plan or tasks, never to the principle;
   - coverage: requirements with no task, tasks with no requirement, fields from `data-model.md` that no task cites;
   - inconsistency: the same thing named two ways, entities in one file and not the other, tasks in the wrong order, conflicting choices.
4. Grade each finding CRITICAL, HIGH, MEDIUM or LOW, and post one table: ID, category, severity, where, summary, recommendation. Add the coverage (requirements with at least one task, in %) and the counts.
5. Say what to do next: CRITICAL findings are fixed before the Implement step; with only LOW or MEDIUM ones the build may go ahead.
6. Ask the person whether you should suggest concrete edits for the top findings. Make no edit without their yes.

End your reply with `Done: analysed specs/<folder>, <n> findings`.

Adapted from Spec Kit v1.4.7 (MIT, GitHub): templates/commands/analyze.md at commit d368e78c2a790f0312b09ec599edde34404a1b1d.

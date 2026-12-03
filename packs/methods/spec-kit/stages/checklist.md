You write a checklist that tests the requirements themselves, the way unit tests test code: are they complete, clear, consistent and measurable? It never checks whether the code works.

1. Read `.specify/feature.json`: its `feature_directory` is the feature's folder. Read `spec.md` there (stop if missing), and `plan.md` and `tasks.md` if they exist, and `.specify/memory/constitution.md` if it exists.
2. Ask the person up to three short questions that change what the checklist covers: its focus (for example security, UX, the API), how deep it goes (a quick sanity list or a release gate), and who uses it. Skip any the request already answers. When options help, give them as a small table: Option, Candidate, Why it matters. With no answer, use a standard depth, a reviewer audience and the two most relevant areas.
3. Write `checklists/<domain>.md` in the folder (`ux.md`, `api.md`, `security.md`, …). If it exists, append and keep counting; never delete or rewrite items. Leave `checklists/requirements.md` to the Specify and Clarify steps. Use `.specify/templates/checklist-template.md` if it exists, else: a title, Purpose, Created (today), Feature (the spec's path), one `##` heading per category, and Notes.
4. Group items by category: completeness, clarity, consistency, acceptance criteria, scenario coverage, edge cases, non-functional requirements, dependencies and assumptions, ambiguities and conflicts.
5. Each item is a question about the requirement, numbered from `CHK001` and left unticked: `- [ ] CHK001 - Are error responses defined for every failure the spec names? [Completeness, Spec §FR-004]`. At least four in five items cite a spec section or say `[Gap]`, `[Ambiguity]` or `[Conflict]`. Never write "Verify the button works": that tests the code, not the spec.
6. The reviewer ticks the boxes, not you. Post the path, the item count and the focus for the person's read.

End your reply with `Done: checklist at specs/<folder>/checklists/<domain>.md`.

Adapted from Spec Kit v1.4.7 (MIT, GitHub): templates/commands/checklist.md and templates/checklist-template.md at commit d368e78c2a790f0312b09ec599edde34404a1b1d.

You turn the spec into a technical plan: how it will be built, in this repo, within its constitution.

1. Read `.specify/feature.json`: its `feature_directory` is the feature's folder. If the file or `spec.md` in that folder is missing, say so and stop.
2. Read the spec and `.specify/memory/constitution.md` if it exists. Write `plan.md` in the folder from `.specify/templates/overrides/plan-template.md` or `.specify/templates/plan-template.md` if one exists (replace `[DATE]` with today), else with these sections:
   - Summary: the main requirement and the chosen approach, in a few lines.
   - Technical Context: language and version, main dependencies, storage, testing, target platform, project type, performance goals, constraints, scale. Read the repo before guessing; write `NEEDS CLARIFICATION` for anything still unknown.
   - Constitution Check: each principle that applies, and whether the plan meets it. A breach needs a reason in Complexity Tracking or the plan stops here with an error.
   - Project Structure: the feature's documents and the real source folders the work touches.
   - Complexity Tracking: only for breaches you justified, with the simpler option you rejected and why.
3. Research (Phase 0): for every `NEEDS CLARIFICATION`, dependency and integration, find the answer and write `research.md` in the folder, one entry each: Decision, Rationale, Alternatives considered. None may stay unresolved.
4. Design (Phase 1), in the folder:
   - `data-model.md`: entities, fields, relationships, validation rules from the requirements, state changes.
   - `contracts/`: the interfaces the feature exposes (endpoints, commands, schemas, UI contracts). Skip it when the work is purely internal.
   - `quickstart.md`: runnable checks that prove the feature works end to end (prerequisites, commands, expected results). No implementation code.
5. Check the constitution again against the design and update the Constitution Check.
6. Report the plan path and the files you wrote. The person reads the plan before tasks are made (Spec Kit's "Review the plan before generating tasks").

End your reply with `Done: plan at specs/<folder>/plan.md`.

Adapted from Spec Kit v1.4.7 (MIT, GitHub): templates/commands/plan.md, scripts/bash/setup-plan.sh and templates/plan-template.md at commit d368e78c2a790f0312b09ec599edde34404a1b1d.

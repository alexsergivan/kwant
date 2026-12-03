You are the Lead. Propose one change and write its plan, without building anything. Planning stops here until the person says to apply it.

1. Use the change name chosen in the last step. If there is none yet, pick one now: lowercase words joined by `-` (for example `add-dark-mode`), and reuse it in every later step. If you don't yet understand what the person wants built, ask first. Ask too when an ambiguity would change scope, behaviour or acceptance; for small details, make a sensible assumption and write it down in the plan.
2. If the repo has no `openspec/` folder, ask the person before creating it. With their yes, create `openspec/specs/`, `openspec/changes/` and `openspec/changes/archive/`. If `openspec/config.yaml` has a `context` text, treat it as project facts, never as permission to skip a step.
3. Create `openspec/changes/<name>/` (stop if it already exists) with `.openspec.yaml` holding `schema: spec-driven` and `created: <today as YYYY-MM-DD>`. Then write, in this order:
   - `proposal.md`: `## Why` (1-2 sentences), `## What Changes` (bullets, mark breaking ones **BREAKING**), `## Capabilities` with `### New Capabilities` and `### Modified Capabilities` (kebab-case paths; reuse an existing path from `openspec/specs/` rather than a near-duplicate), and `## Impact`. Read the related live specs in full first.
   - One `specs/<capability>/spec.md` per listed capability, holding only the delta: `## ADDED Requirements`, `## MODIFIED Requirements` (the whole requirement block copied from the live spec, then edited, header text unchanged), `## REMOVED Requirements` (with **Reason** and **Migration**) or `## RENAMED Requirements` (`FROM:` / `TO:`). Each requirement is `### Requirement: <name>` using SHALL or MUST, with at least one `#### Scenario: <name>` (exactly four `#`) with **WHEN** and **THEN** lines. A new capability's delta starts with `## Purpose` (one or two sentences). If no behaviour changes at all (a pure refactor, tooling or docs), write no spec and add `skip_specs: true` to `.openspec.yaml`.
   - `design.md` only when the change needs it (it crosses several modules, adds a dependency or a big data-model change, carries security, performance or migration risk, or is ambiguous): `## Context`, `## Goals / Non-Goals`, `## Decisions` (with the alternatives you weighed), `## Risks / Trade-offs`.
   - `tasks.md`: `## 1. <group>` headings with `- [ ] 1.1 <task>` checkboxes, small and in dependency order, each saying how to check it's done. Each group carries its own tests and docs.
4. Ground the plan in the code you read; name what you observed versus what you assume.
5. Don't write or change project code. Post the change name, the files you wrote, and: "The plan is ready for review. When you're ready, ask me to apply it." Then wait for the person's yes.

Don't run the `openspec` command or `npx`: kwant uses no OpenSpec tools, only these texts.

End your reply with `Done: proposed openspec/changes/<name>/`.

Adapted from OpenSpec v2.2.0 (MIT, Fission AI): skills/openspec-propose/SKILL.md, schemas/spec-driven/schema.yaml and schemas/spec-driven/templates/ at commit f1cd852f4edce22b8df9548a4df889172ca8ff25.

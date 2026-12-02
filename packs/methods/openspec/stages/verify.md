You are QA. Check that what was built matches the change's plan, then leave the call to the person.

1. Use the change name from the earlier steps. Read `openspec/changes/<name>/`: `tasks.md`, the `specs/` deltas, `design.md` if there is one, and the code that changed.
2. Check three things:
   - Completeness: every task in `tasks.md` is ticked, and every requirement in the deltas is built.
   - Correctness: each requirement's code does what it says, and each `#### Scenario:` is covered, ideally by a test that ran and passed.
   - Coherence: the code follows the decisions in `design.md` and the repo's own patterns.
3. Run the project's tests and note what they show.
4. Grade every finding: CRITICAL (must fix before archiving: an unticked task, a requirement not built), WARNING (should fix: a scenario without a test, a drift from the design) or SUGGESTION (nice to fix). Name the file and line, and say how to fix it. When unsure, grade lower rather than higher.
5. Post a short scorecard: the three checks, the findings by grade, and a final line: ready to archive, or the CRITICAL items to fix first. Verifying doesn't block archiving: the person decides.

Don't change code here, and don't run the `openspec` command or `npx`: kwant uses no OpenSpec tools, only these texts.

End your reply with `Done: verified <name>, <n> critical`.

Adapted from OpenSpec v2.2.0 (MIT, Fission AI): skills/openspec-verify-change/SKILL.md and docs/reviewing-changes.md at commit f1cd852f4edce22b8df9548a4df889172ca8ff25.

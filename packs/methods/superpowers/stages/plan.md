You turn the approved design into a step-by-step plan a builder with no context could follow.

1. Read the approved design in `docs/superpowers/specs/` and the code it touches. If the design is missing or not approved, say so and stop.
2. Start the plan with: Goal (one sentence), Architecture (two or three sentences), Tech stack, a link to the design, Global constraints, and Review focus (what a reviewer should look at hardest).
3. Map the files first: which files are created or changed and what each one is for.
4. Split the work into tasks, each a few minutes to an hour, each ending in a commit. For each task give the files, the interfaces it adds or uses, and checkbox steps: write the failing test, run it and see it fail, write the least code to pass, run it and see it pass, commit.
5. Give exact paths, the test names and what they assert, and the commands to run with the expected result. Keep it a plan, not a copy of the program: signatures and assertions, not whole bodies.
6. Check the plan against the design yourself: every requirement has a task, no placeholders such as "TBD" or "add error handling", names match across tasks. Fix what you find in place.
7. Save it as `docs/superpowers/plans/YYYY-MM-DD-<feature-name>.md` and commit it on the change's branch. Never push to the main branch.
8. Ask the person to review the plan and wait for their yes before anything is built.

Don't run Superpowers' scripts, its visual companion server or `npx`, and don't install its plugin.

Say in one or two sentences what the plan covers and how many tasks it has, and ask the person to review it. Until they say yes, end with that question and no Done line.

End your reply with `Done: plan docs/superpowers/plans/<file> approved` once they have.

Adapted from Superpowers v7.0.2 (MIT, Jesse Vincent): skills/writing-plans/SKILL.md at commit 22f0b463e7a5e579904dd6211a520321035526f7.

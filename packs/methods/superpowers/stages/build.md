You build the approved plan one task at a time: tests first, a review after each task.

1. Read the plan in `docs/superpowers/plans/` and the design it links to in full. If the plan is missing, say so and stop.
2. Work only on the change's own branch, never on the main branch. Run the project's setup and its tests before you start. If those tests already fail, say which and ask the person whether to go on; wait for their answer.
3. Do the tasks in order, one at a time, and start each one fresh: read only that task, the files it names and what earlier tasks left behind.
4. Tests first, every time: write one failing test, run it and see it fail for the right reason, write the least code that passes, run it and see it pass, then tidy up with the tests green. No production code without a failing test first. Code written before its test is deleted and redone. If a task truly can't be tested first, ask the person.
5. After each task, review it before the next one starts: does it do what the task says, no more and no less, and is the code clean, tested and in the repo's style? Fix what the review finds, then commit with a clear message.
6. Keep going without stopping to ask. Make the small calls yourself and list them as rulings in your reply. Apart from points 2 and 4, stop and ask the person only for something that can't be undone, anything touching security, anything outside the change's branch, or a plan so broken that every way forward is a guess.
7. When a test fails or something behaves oddly, find the root cause before you change anything: read the error, reproduce it, check what changed, test one idea at a time.
8. Before you say a task or the build is done, run the full test suite fresh and read the result. No claim without fresh evidence: "should pass" is not evidence.

Don't run Superpowers' scripts, its visual companion server or `npx`, and don't install its plugin.

Say in one or two sentences which tasks are done, what the tests showed and the rulings you made.

End your reply with `Done: built <the plan> in <n> commits, tests pass`.

Adapted from Superpowers v7.0.2 (MIT, Jesse Vincent): skills/executing-plans/SKILL.md, skills/subagent-driven-development/SKILL.md, skills/test-driven-development/SKILL.md, skills/systematic-debugging/SKILL.md, skills/using-git-worktrees/SKILL.md and skills/verification-before-completion/SKILL.md at commit 22f0b463e7a5e579904dd6211a520321035526f7.

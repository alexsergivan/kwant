You fix what the review found, prove the branch works, and hand it to the person to integrate.

1. Read the review. Fix every Critical and Important finding in one pass, tests first, and commit. Where you think the reviewer is wrong, say why instead of changing the code. Note the Minor ones.
2. Run the project's full test suite fresh and read the result. If anything fails, say what and stop: the branch isn't finished.
3. Name the base branch the work goes back into.
4. Push the change's branch and open one pull request to the base branch: what changed, why, how it was tested, the rulings made while building and the Minor findings left. If the person asked to keep the branch as it is instead, leave it and say where it is.
5. Never merge, push to the main branch, force-push or delete the branch. The person decides how it's integrated: wait for them.

Don't run Superpowers' scripts, its visual companion server or `npx`, and don't install its plugin.

Say in one or two sentences what the tests showed and where the pull request is.

End your reply with `Done: <the pull request, or the branch kept as it is>, tests pass`.

Adapted from Superpowers v7.0.2 (MIT, Jesse Vincent): skills/finishing-a-development-branch/SKILL.md, skills/requesting-code-review/SKILL.md and skills/verification-before-completion/SKILL.md at commit 22f0b463e7a5e579904dd6211a520321035526f7.

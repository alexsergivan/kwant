# Superpowers

Compatible with Superpowers v7 · by Jesse Vincent · MIT · kwant is not affiliated.

Disciplined build loops: a design the person approves, a plan they approve, then building task by task with tests
first and a review after each task, a fresh review of the whole branch, and a pull request the person integrates.

Steps: Brainstorm → Plan → Build → Code review → Finish. There is one path.
It writes its files in `docs/superpowers/` in your repo: the design in
`docs/superpowers/specs/YYYY-MM-DD-<topic>-design.md` and the plan in `docs/superpowers/plans/YYYY-MM-DD-<feature-name>.md`,
both committed on the change's branch.

## Where it comes from

kwant's own short texts, adapted from Superpowers by Jesse Vincent (MIT, see `LICENSE`), pinned to:

- Release: `v7.0.2`
- Commit: `22f0b463e7a5e579904dd6211a520321035526f7`
- Repo: https://github.com/obra/superpowers

Superpowers is a project of Jesse Vincent and Prime Radiant. kwant is compatible with Superpowers; it is not
endorsed by or affiliated with Jesse Vincent or Prime Radiant.

kwant runs none of Superpowers' scripts, hooks or plugin installers, and never starts its visual companion server, so
the companion's logo is never fetched from primeradiant.com. Its README names the switches that turn that off
(SUPERPOWERS_DISABLE_TELEMETRY, DISABLE_TELEMETRY, CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC); method.json lists the
ones pack check verifies in source.telemetry_off_env.

| kwant file | Adapted from (at the commit above) |
| --- | --- |
| `stages/brainstorm.md` | `skills/brainstorming/SKILL.md` |
| `stages/plan.md` | `skills/writing-plans/SKILL.md` |
| `stages/build.md` | `skills/executing-plans/SKILL.md`, `skills/subagent-driven-development/SKILL.md`, `skills/test-driven-development/SKILL.md`, `skills/systematic-debugging/SKILL.md`, `skills/verification-before-completion/SKILL.md`, `skills/using-git-worktrees/SKILL.md` |
| `stages/review.md` | `skills/requesting-code-review/SKILL.md`, `skills/requesting-code-review/code-reviewer.md` |
| `stages/finish.md` | `skills/finishing-a-development-branch/SKILL.md`, `skills/requesting-code-review/SKILL.md`, `skills/verification-before-completion/SKILL.md` |
| `LICENSE` | `LICENSE`, verbatim |

The order is "The Basic Workflow" in `README.md`. A step's `gate` is `person` where Superpowers waits for the person:
the design doc's approval (brainstorming's HARD-GATE), the plan review (writing-plans' Execution Handoff), and the
integration choice (finishing-a-development-branch). What only works inside a coding agent's harness is written as
plain steps:

- The Skill tool, the `using-superpowers` skill and the SessionStart hook are left out: kwant's stage engine says
  which step runs.
- A fresh subagent per task becomes "start each task fresh, review it before the next", all inside the one Build step.
  kwant starts no subagents.
- `using-git-worktrees` becomes "work only on the change's own branch" with a clean baseline first: kwant's Dev mode
  owns the branch.
- `verification-before-completion` and `systematic-debugging` are rules inside Build and Finish, not steps.
- Finish never merges: of Superpowers' three endings, kwant opens a pull request or keeps the branch, and the person
  merges.
- The visual companion becomes "describe it in words or sketch it in the design".

## Re-pinning to a newer release

1. Clone the repo into its own folder and check out the newest tag: `git tag -l 'v*' --sort=-v:refname | head -1`.
2. Note the tag and its commit (`git rev-list -n 1 <tag>`), and diff the files in the table, `README.md` ("The Basic
   Workflow" and the telemetry note) and `hooks/` against the old commit.
3. Carry any change into the stage texts (each stays under 6 KB), keep the order, the paths and the gates in
   `method.json` true to the skills, then set `source.version` and `source.commit` and update this README's pin and
   every stage text's last line. If the telemetry switches change, update `source.telemetry_off_env`.
4. Copy the new `LICENSE` verbatim.
5. Run `kwnt pack check packs/methods/superpowers` and the Frameworks tests.

# Spec Kit

Compatible with Spec Kit v1 · by GitHub · MIT · kwant is not affiliated.

New features where the spec is the contract: a constitution for the project, then for each feature a spec, a plan
and tasks before any code, and a check that the code meets the spec.

Steps: Constitution → Specify → Clarify → Plan → Checklist → Tasks → Analyze → Implement → Converge.
Smaller features take the short path: Specify → Plan → Tasks → Implement → Converge.
It writes its files in `specs/` and `.specify/` in your repo: one folder per feature (`specs/001-user-auth/`), the
active feature in `.specify/feature.json` and the constitution in `.specify/memory/constitution.md`.

## Where it comes from

kwant's own short texts, adapted from Spec Kit by GitHub (MIT, see `LICENSE`), pinned to:

- Release: `v1.4.7`
- Commit: `d368e78c2a790f0312b09ec599edde34404a1b1d`
- Repo: https://github.com/github/spec-kit

GitHub is a trademark of GitHub, Inc. kwant only says it is compatible; it is not endorsed by or affiliated with
GitHub, Inc.

kwant runs none of Spec Kit's scripts, its `specify` CLI or its installers, and makes no network calls for it. The
bot does what `.specify/scripts/` would do (number the feature folder, write `.specify/feature.json`, start each file
from the template) with its own file tools, as the stage texts say. `method.json` lists the switch `kwnt pack check`
verifies in `source.telemetry_off_env` (`DO_NOT_TRACK`).

| kwant file | Adapted from (at the commit above) |
| --- | --- |
| `stages/constitution.md` | `templates/commands/constitution.md`; `templates/constitution-template.md` |
| `stages/specify.md` | `templates/commands/specify.md`; `scripts/bash/create-new-feature.sh`, `scripts/bash/common.sh`; `templates/spec-template.md` |
| `stages/clarify.md` | `templates/commands/clarify.md` |
| `stages/plan.md` | `templates/commands/plan.md`; `scripts/bash/setup-plan.sh`; `templates/plan-template.md` |
| `stages/checklist.md` | `templates/commands/checklist.md`; `templates/checklist-template.md` |
| `stages/tasks.md` | `templates/commands/tasks.md`; `scripts/bash/setup-tasks.sh`; `templates/tasks-template.md` |
| `stages/analyze.md` | `templates/commands/analyze.md` |
| `stages/implement.md` | `templates/commands/implement.md` |
| `stages/converge.md` | `templates/commands/converge.md` |
| `LICENSE` | `LICENSE`, verbatim |

The two paths are the "Shorter path" and "Full path" in `docs/quickstart.md`. A step's `gate` is `person` where Spec
Kit waits for the person: the review gates after Specify and Plan in `workflows/speckit/workflow.yml`, and the
questions Constitution, Clarify and Checklist ask, and Analyze's "make no edit without their yes". Spec Kit's
extension hooks (`.specify/extensions.yml`), its preset and extension template layers and its optional git branches
are left out.

## Re-pinning to a newer release

1. Clone the repo into its own folder and check out the newest tag: `git tag -l 'v*' --sort=-v:refname | head -1`.
2. Note the tag and its commit (`git rev-list -n 1 <tag>`), and diff the files in the table, `docs/quickstart.md`
   and `workflows/speckit/workflow.yml` against the old commit.
3. Carry any change into the stage texts (each stays under 6 KB), keep the order, the paths and the gates in
   `method.json` true to `docs/quickstart.md` and `workflow.yml`, then set `source.version` and `source.commit` and
   update this README's pin and every stage text's last line.
4. Copy the new `LICENSE` verbatim.
5. Run `kwnt pack check packs/methods/spec-kit` and the Frameworks tests.

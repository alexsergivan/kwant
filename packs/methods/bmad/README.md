# BMad Method

Compatible with BMad Method v7 · by BMad Code, LLC · MIT · kwant is not affiliated.

Big or new projects: a brief, requirements, a design and a technical plan first, then stories built one at a time.

Steps: Brief → Requirements → UX design → Technical design → Stories → Story plan → Build → Code review.
Small changes take the short path: Story plan → Build → Code review.
It writes its files in `_bmad-output/` in your repo.

## Where it comes from

kwant's own short texts, adapted from BMad Method by BMad Code, LLC (MIT, see `LICENSE`), pinned to:

- Release: `v7.2.1`
- Commit: `5b9138e610fb5f9d16e302b4be3f5f031f440864`
- Repo: https://github.com/bmad-code-org/BMAD-METHOD

BMad, BMad Method and BMad Core are trademarks of BMad Code, LLC. kwant only says it is compatible; it is not
endorsed by or affiliated with BMad Code, LLC.

kwant runs none of BMad's scripts or installers and makes no network calls for it. `method.json` lists the switch
`kwnt pack check` verifies in `source.telemetry_off_env` (`DO_NOT_TRACK`).

| kwant file | Adapted from (at the commit above) |
| --- | --- |
| `stages/brief.md` | `skills/method/bmad-agent-analyst/SKILL.md`, `customize.toml`; `skills/method/bmod-method/doc-templates/template-brief.md` |
| `stages/prd.md` | `skills/method/bmad-agent-pm/SKILL.md`, `customize.toml`; `skills/method/bmod-method/doc-templates/template-prd-epic.md` |
| `stages/ux.md` | `skills/method/bmad-agent-ux-designer/SKILL.md`, `customize.toml`; `skills/method/bmod-method/doc-templates/template-ux-quick.md` |
| `stages/architecture.md` | `skills/method/bmad-agent-architect/SKILL.md`, `customize.toml`; `skills/method/bmod-method/doc-templates/template-arch-epic.md` |
| `stages/stories.md` | `skills/method/bmad-agent-po/workflow.md`, `customize.toml`, `assets/epic-template.md`, `assets/story-template.md`, `assets/tickets-template.toml` |
| `stages/story-plan.md` | `skills/method/bmad-build/step-02-plan.md`, `plan-template.md`; `skills/method/bmad-agent-dev/customize.toml` |
| `stages/build.md` | `skills/method/bmad-build/step-03-implement.md`, `step-05-present.md`; `skills/method/bmad-agent-dev/customize.toml` |
| `stages/review.md` | `skills/method/bmad-code-review/step-02-review.md` to `step-05-present.md`, `customize.toml` |
| `LICENSE` | `LICENSE`, verbatim |
| `repo/_bmad/custom/.gitignore` | `skills/core-tools/bmad/scripts/setup.py:206` (`CUSTOM_GITIGNORE`), byte for byte |
| `repo/_bmad/render/.gitignore` | `skills/core-tools/bmad/scripts/setup.py:209` (`RENDER_GITIGNORE`), byte for byte |
| `repo/_bmad/config.toml` | what `setup.py` writes from `skills/core-tools/bmad/assets/config.template.toml` with the default answers (`design_system = ""`, `repo_topology = "monorepo"`), without the per-folder `project_name` line |

## Files kwant can add to a repo

`method.json`'s `repo_files` lists BMad's own project files that Dev mode can offer to add to a team's linked repo,
as a pull request the person merges: `_bmad/config.toml` and the two `.gitignore` files `bmad setup` writes (165
bytes, from `repo/`). They make the repo a BMad project; BMad's runtime scripts are left out because `bmad setup`
installs the ones that match the person's BMad version. Running `bmad setup` once on the person's machine finishes
the install (it asks nothing and adds `project_name`).

The step order follows each agent's `[skill.help] after` in its `bmod.toml` and
`skills/method/bmod-method/help/routing.toml`. A step's `gate` is `person` where BMad stops for the person's read or
yes. The retrospective (`bmad-retrospective`) is left out: it runs once per epic, not per change.

## Re-pinning to a newer release

1. Clone the repo into its own folder and check out the newest tag: `git tag -l 'v*' --sort=-v:refname | head -1`.
2. Note the tag and its commit (`git rev-list -n 1 <tag>`), and diff the files in the table against the old commit.
3. Carry any change into the stage texts (each stays under 6 KB), keep the order and gates in `method.json` true to
   the `bmod.toml` files, then set `source.version` and `source.commit` and update this README's pin and every
   stage text's last line.
4. Copy the new `LICENSE` verbatim.
   Re-make `repo/_bmad/` by running the new `bmad setup` on an empty folder with the default answers, and keep
   only the files in `repo_files`, dropping `project_name`.
5. Run `kwnt pack check packs/methods/bmad` and the Frameworks tests.

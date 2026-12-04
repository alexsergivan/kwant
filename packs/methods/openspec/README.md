# OpenSpec

Compatible with OpenSpec v2 · by Fission AI · MIT · kwant is not affiliated.

Existing code: one change at a time, proposed before it is built.

Steps: Explore → Propose → Apply → Verify → Archive.
Small changes take the short path: Propose → Apply → Archive.
It writes its files in `openspec/` in your repo: each change in `openspec/changes/<name>/`, the live specs in
`openspec/specs/`, and finished changes in `openspec/changes/archive/YYYY-MM-DD-<name>/`.

## Where it comes from

kwant's own short texts, adapted from OpenSpec by Fission AI (MIT, see `LICENSE`), pinned to:

- Release: `v2.2.0`
- Commit: `f1cd852f4edce22b8df9548a4df889172ca8ff25`
- Repo: https://github.com/Fission-AI/OpenSpec

OpenSpec is made by Fission AI. kwant only says it is compatible; it is not endorsed by or affiliated with Fission AI.

kwant runs none of OpenSpec's commands, installers or `npx`, and makes no network calls for it: the bots write the
files OpenSpec's `openspec` command would write, by hand, from these texts. OpenSpec's own docs name `DO_NOT_TRACK=1`
and `OPENSPEC_TELEMETRY=0` as the switches that turn off its usage counting and its update check if someone runs the
`openspec` command themselves in the same repo; `method.json` lists them in `source.telemetry_off_env`, which
`kwnt pack check` verifies.

| kwant file | Adapted from (at the commit above) |
| --- | --- |
| `stages/explore.md` | `skills/openspec-explore/SKILL.md`; `docs/workflows.md` |
| `stages/propose.md` | `skills/openspec-propose/SKILL.md`; `schemas/spec-driven/schema.yaml`; `schemas/spec-driven/templates/` |
| `stages/apply.md` | `skills/openspec-apply-change/SKILL.md`; `schemas/spec-driven/schema.yaml` (`apply`) |
| `stages/verify.md` | `skills/openspec-verify-change/SKILL.md`; `docs/reviewing-changes.md` |
| `stages/archive.md` | `skills/openspec-archive-change/SKILL.md`, `skills/openspec-sync-specs/SKILL.md`; `src/core/archive.ts`, `src/core/specs-apply.ts` |
| `LICENSE` | `LICENSE`, verbatim |

The step order follows `docs/workflows.md` (explore, then propose, apply, sync and archive in the default profile;
verify from the expanded profile). A step's `gate` is `person` where OpenSpec stops for the person: after explore,
at the planning boundary after propose, after verify (it leaves the call to the person), and at archive's sync
question. Explore and verify are optional in OpenSpec, so the short path leaves them out. OpenSpec's sync step is
folded into archive, as `openspec archive` does it. The other expanded-profile commands (`new`, `continue`, `ff`,
`bulk-archive`, `onboard`) are left out: they split or batch the same steps.

## Re-pinning to a newer release

1. Clone the repo into its own folder and check out the newest tag: `git tag -l 'v*' --sort=-v:refname | head -1`.
2. Note the tag and its commit (`git rev-list -n 1 <tag>`), and diff the files in the table against the old commit.
3. Carry any change into the stage texts (each stays under 6 KB), keep the order and gates in `method.json` true to
   `docs/workflows.md` and the skills, then set `source.version` and `source.commit` and update this README's pin
   and every stage text's last line. Check `src/telemetry/index.ts` and `src/core/version-check.ts` still honour
   `DO_NOT_TRACK` and `OPENSPEC_TELEMETRY`.
4. Copy the new `LICENSE` verbatim.
5. Run `kwnt pack check packs/methods/openspec` and the Frameworks tests.

# Archify Code Analysis (fetched on first use, never vendored)

Structure checks use Archify's Code Analysis (MIT), github.com/tt-a1i/archify; kwant is not affiliated with Archify.

kwant's optional `structure` row on Dev mode's pre-push card (`src/server/dev/structure.rs`) runs Archify's
`modules/code-analysis/bin/check.mjs` on the code before and after a push and shows only what the push adds. Nothing
of Archify is in this repo or in the kwant binary, and there is no `npm install`. Rust, Go, C#, C/C++, PHP and Ruby have
their own reader: `../tree_sitter/README.md`.

## The pin

- Commit `3383334ae2d443457af080e4f611e94c26cf12a6` (tag v3.3.5), fetched from
  `https://raw.githubusercontent.com/tt-a1i/archify/3383334ae2d443457af080e4f611e94c26cf12a6/archify.zip`
  (the release zip checked into the repo at that commit). `KWANT_DEV_ARCHIFY_URL` can point at a mirror; the
  checksums below still apply.
- `archify.zip`: 5,844,944 bytes, sha256 `9bd02384334090925b39bd08475b08853969c123bd8d120e85eefcc11c903277`
  (`structure::ZIP_SHA256`). Anything else is refused before it is unpacked.
- The subset kwant unpacks (`structure::in_subset`): `archify/modules/code-analysis/` without its `docs/`,
  `archify/renderers/shared/` (helpers the analyzer imports), `archify/LICENSE-MIT` and `archify/NOTICE`. That is
  221 files, 17155003 bytes (17.2 MB), regular files only: a symlink or a path that leaves the folder stops the unpack.
- The subset's digest, sha256 over `<path>\n<sha256 of the file>\n` for every file in path order:
  `0664c5f8a0c9b8615153438aa34b599d81aa48f399a5edef124665fa48b095fa` (`structure::SUBSET_SHA256`). kwant checks it
  before every run and fetches again if the folder changed on disk.
- It is saved in `<data_dir>/tools/archify-0664c5f8a0c9/`. A failed fetch is `not_run` ("couldn't fetch the structure
  checker (offline?)") and is tried again on the next push, once.

A test (`the_pinned_archify_download_matches_its_pins`) fetches the zip and checks all four numbers, so moving to a
new Archify is a deliberate change of the commit, both checksums and the counts.

## How it runs

```
node --permission \
  --allow-fs-read=<archify folder> --allow-fs-read=<no-spawn.mjs> --allow-fs-read=<tree> --allow-fs-read=<out> \
  --allow-fs-write=<out> --import=file://<no-spawn.mjs> \
  <archify folder>/archify/modules/code-analysis/bin/check.mjs <tree> --language ts|py|java --out <out> --fail-on never --json
```

with node 22 or newer (`--experimental-permission` on 22.0 to 22.12), an empty environment, no stdin, stderr dropped,
the working folder `<out>`, 90 seconds per tree and 1 MB of stdout. No `--allow-child-process`, `--allow-worker`,
`--allow-addons`, `--allow-wasi` or `--allow-inspector`. A push in several of its languages runs it for each, the most
changed first, 180 seconds in all. kwant writes the two
trees itself with its own git into a private 0700 folder; Archify never runs git. kwant reads `findings.json` and
deletes `<out>` straight away.

**What the permission model forbids, and what kwant did about it.** Archify's `describeRepository` calls
`spawnSync('git', …)` once per run to name the repository. Under `--permission` node refuses it by throwing, which
fails the whole run. kwant did not loosen the sandbox: `no-spawn.mjs` (`structure::NO_SPAWN`), preloaded with
`--import`, replaces `spawnSync` with one that answers "not available" and makes `execFileSync`/`execSync` throw the
same refusal node would. Archify then carries on without a repository name. Spawning stays refused by node either
way, which a test checks with and without the preload.

**What the permission model doesn't forbid.** node 24's permission model has no network permission: a sandboxed
script can still connect, listen, send UDP and look names up (checked on node 24.21). Archify's `check` doesn't use
the network (the 87 files it loads were read for it; the only network module names are in the bundled TypeScript's
list of node built-ins and in the bundled URI parser's scheme table). The same preload shuts it anyway:
`net.Socket.prototype.connect`, `net.connect`, `net.createConnection`, `net.Server.prototype.listen`, UDP `bind`,
`send` and `connect`, `dns.lookup`, `fetch` and `WebSocket` throw `ERR_ACCESS_DENIED`. http, https and tls all go
through the socket's `connect`. A test checks that a sandboxed script with the preload can't reach a local server.

## The tree caps

At most 1000 files and 16 MB per tree (`structure::MAX_TREE_FILES`, `MAX_TREE_BYTES`), each file at most 1 MB; more is
`not_run` with the count. Measured on kwant's own frontend on its 4-core, 4 GB server: `frontend/src` (539 files) takes
23 s and 0.9 GB of memory when the server is quiet and 67 s at load 22; all of `frontend/` with its tests (1168 files)
took 128 s and 2.5 GB, past the 90 second limit. Only the folders of the analysis root that hold changed files are
exported, and tests, dependencies and build output are left out, which keeps a normal push well under the cap.

## Licence

Archify is MIT licensed (`archify/LICENSE-MIT` in the fetched subset, copyright its authors). kwant is not
affiliated with Archify.

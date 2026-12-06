# Hallmark sloplint (vendored)

`sloplint.mjs` is Hallmark's static design linter, copied unchanged from
https://github.com/Nutlope/hallmark at commit `04977e15f3dfd6ee4b74c887dac3eb52665d6c92`
(`skills/hallmark/scripts/sloplint.mjs`, sha256
`23fb94903ae0e3b709019380443163bdc50390a246911e3423b83695e4bc8037`). MIT licence, in `LICENSE` here.

kwant embeds it in the binary (`src/server/dev/design.rs`, which `include_bytes!`s this file) for the optional design row on Dev mode's pre-push card.
It runs static only (never `--render`), under Node's permission model, with read access to itself and the exported
changed files and nothing else. kwant keeps 14 of its gates (`design::GATES`) and only findings on lines the push adds
or changes. A test checks that the embedded bytes match the sha256 above, so an update is a deliberate change of both.

kwant is not affiliated with Together AI or Hallmark.

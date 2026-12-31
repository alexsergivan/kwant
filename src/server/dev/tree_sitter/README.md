# tree-sitter parsers (fetched on first use, never vendored)

Rust, Go, C#, C/C++, PHP and Ruby are read with tree-sitter's parsers as Microsoft packages them (@vscode/tree-sitter-wasm, MIT); kwant is not affiliated with either.

kwant's optional `structure` row on Dev mode's pre-push card has two readers. Archify reads JS/TS, Python and Java
(`../archify/README.md`). This one reads the languages Archify can only read by starting `cargo`, `go` or `clang`,
which kwant's sandbox forbids. `measure.mjs` here is kwant's own script and part of the kwant binary; the parsers are
WebAssembly files from the package below. There is no `npm install`.

## The pin

- `@vscode/tree-sitter-wasm 0.3.1`, fetched from
  `https://registry.npmjs.org/@vscode/tree-sitter-wasm/-/tree-sitter-wasm-0.3.1.tgz`. `KWANT_DEV_TREE_SITTER_URL` can
  point at an npm mirror; the checksums below still apply.
- The package: 2,053,205 bytes, sha256 `985684b2cfbe5e8f90499a9f36e37519887c7d4e2697d0457d0f1e923ce5184c`
  (`reader::TGZ_SHA256`). Anything else is refused before it is unpacked.
- kwant unpacks nine files (`reader::KEPT`): `LICENSE`, `wasm/tree-sitter.js`, `wasm/tree-sitter.wasm` and the
  grammars `rust`, `go`, `c-sharp`, `cpp`, `php` and `ruby`. That is 15369032 bytes (15.4 MB), regular files only.
- Their digest, sha256 over `<path>\n<sha256 of the file>\n` for every file in path order:
  `01627fc4b8409e648dc74d4941e0f2bb94012c7966334dbcd88656bddf0b5e12` (`reader::KEPT_SHA256`). kwant checks it before
  every run and fetches again if the folder changed on disk.
- They are saved in `<data_dir>/tools/tree-sitter-01627fc4b840/`. A failed fetch is `not_run` and is tried again on the
  next push, once. Pushes at the same time share one download, and none waits longer than the 120 seconds its own could
  take. Both readers' downloads and runs together end within 5 minutes (`structure::FINISH_BUDGET`).

A test (`the_pinned_tree_sitter_download_matches_its_pins`) fetches the package and checks all of this.

## How it runs

```
node --permission \
  --allow-fs-read=<package folder> --allow-fs-read=<job> --allow-fs-write=<job>/out --import=file://<job>/no-spawn.mjs \
  <job>/measure.mjs <package folder> <job> <job>/out
```

The same function as Archify's run (`structure::run`), with the same preload, empty environment and 90 seconds, once per
push. No flag was added for WebAssembly. The job holds the changed files as `0.before`, `0.after`, `1.before` and so on:
the script never sees a path of the repo. Only the grammars the push needs are loaded.

## What it counts

Like Archify, so its thresholds (15 branches or 5 levels, then 25 or 6) mean the same: 1 for the function, 1 more for
each if, else-if, loop, catch, conditional expression, case that isn't the default, and `&&`, `||` or `??` used as an
operator. Nesting is the deepest stack of if, loop, switch, try and lock blocks; an else-if stays at its if's depth. The
top of `measure.mjs` has the details. A file is too big from 1500 lines, tests in it included, like Archify's.

- **Not looked for:** import loops and hubs. The row says so.
- **Not counted:** what is inside a macro call (`tokio::select! { … }`), which is plain text to the parser, and Rust's
  `?` and `let … else`.
- **Left out:** test files and folders, generated files (by name, or by a comment at the top such as
  `Code generated … DO NOT EDIT.`), and Rust's `mod tests`, `#[cfg(test)]` and `#[test]` items.
- **Not readable:** a function with a syntax error in it isn't measured. In C, C++ and C# that is mostly macros or `#if`
  lines that cut through a block. When the push changed such a part, the row says how many files. The same goes for a
  function whose old version couldn't be read, or went by another name because of such a line: nobody knows whether the
  push made it worse, so it is never called new (`doubt` in `measure.mjs`).

Checked by reading whole projects with it: all of kwant's own Rust (602 files, 15,291 functions, nothing unreadable), gin,
Laravel and Rails' ActiveRecord (nothing unreadable), Newtonsoft.Json (39 of 500 files with an unreadable part), redis (38 of
172) and leveldb (32 of 131, mostly its test macros).

## The caps

At most 300 changed files and 8 MB for both versions together (`reader::MAX_FILES`, `MAX_BYTES`), each file at most 1 MB.
A bigger file is counted on the row as one that couldn't be checked.
All of kwant's own Rust, 41.6 MB for both versions, took 55 seconds and 434 MB of memory on its busy 4-core server;
Ruby is the slowest to parse, about 8 seconds per MB there. The biggest of kwant's last 400 Rust changes touched 30 files.

## Licence

The package is MIT licensed (`package/LICENSE` in the fetched files, copyright Microsoft Corporation); tree-sitter and
its grammars are MIT licensed by their authors.

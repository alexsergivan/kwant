# Changelog fragments

Each pull request that people will notice adds one file here instead of editing CHANGELOG.md, so two pull requests
never conflict on it. At the release cut, `python3 scripts/changelog_fragments.py --assemble` adds every fragment's
bullets under `## Unreleased` in CHANGELOG.md (in pull-request order) and deletes the fragments.

- Name: `changelog.d/<pr>-<slug>.md`, the pull request's number, a dash, then a short slug of lowercase letters,
  digits and dashes, like `1934-folder-picker-focus.md`.
- Content: one or more `### Added`, `### Changed`, `### Deprecated`, `### Removed`, `### Fixed` or `### Security`
  headings, each followed by `- ` bullets written exactly as they would be in CHANGELOG.md (end a line with the pull
  request number, like `(#1934)`). A long bullet may wrap onto indented lines; it becomes one line in CHANGELOG.md.
  Nothing else goes in the file.

```markdown
### Fixed
- The folder picker keeps keyboard focus, and Esc closes just the picker (#1934)
```

`python3 scripts/changelog_fragments.py --check` checks every fragment (CI runs it), and `--preview` prints the
Unreleased section the fragments would make.

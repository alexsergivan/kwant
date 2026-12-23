title: 5 coding frameworks on 2 real projects: the numbers
description: BMad Method, OpenSpec, Spec Kit, Superpowers and plain kwant on a todo CLI and a dark mode feature, same model and prompt: minutes, dollars, tests, bugs.
date: 2026-12-06
author: Oleksandr Ivanchenko
tags: dev-mode, frameworks, comparison, coding-team, self-hosted
slug: coding-frameworks-compared-in-kwant
card: Same model, same prompt, five frameworks. The numbers.
card_title: 5 frameworks, 2 projects
image: assets/media/fw-notes-all-dark.webp
draft: no
---

Everyone has an opinion about spec-driven development. BMad people swear by the PRD. Spec Kit people swear by the constitution. Superpowers people want a design talk before any code. I wanted numbers instead of opinions, so I took two small projects and built each one five times: once with plain kwant, and once with each of four frameworks that kwant's Dev mode can follow.

Same model, same prompt, same team, same machine. I counted the minutes, the dollars, the tests and the bugs. Here's what happened, warts included.

## The setup

- **kwant 0.11.1**, self-hosted, running on a small Linux box.
- One **Coding team** per run: a Lead, a Frontend bot, a Backend bot and a QA bot. Each team pointed at its own fresh git repo.
- Every bot ran on **Claude Sonnet 5.5** through the Claude Code CLI. Same model for all ten runs, so the framework is the only thing that changes.
- Framework set per team in Dev mode, with **"stop before build"**: the team stops at one review gate before writing code, and I approve it.
- Shell commands that needed permission showed up as approval cards. I approved them all (I wasn't testing my own patience).
- The five setups: **kwant default** (plan, then build), **BMad Method**, **OpenSpec**, **Spec Kit** and **Superpowers**.

A note before anyone asks: kwant isn't affiliated with any of these projects, and it doesn't run their CLIs. Dev mode follows each method's stages and writes its files where the method expects them (`_bmad-output/`, `openspec/`, `specs/`, `docs/superpowers/`). If you want the real tools, go use them, they're all great open-source projects.

## Project 1: a todo CLI

The prompt, word for word, sent to each team's Lead:

> Build a small command-line todo app in this repo. Python 3, standard library only. Commands: `todo add "text" [--tag TAG ...]`, `todo list [--tag TAG]`, `todo done ID`, `todo rm ID`. Save todos in a JSON file (default ~/.todo.json, override with the TODO_FILE env var). Add unit tests with unittest and a short usage section in the README. Keep it small: one module plus tests.

Empty repo, clear spec, nothing to design. This is the "do you over-think a small job" test.

| Setup | Time | Cost | Model calls | Tests | Commits |
|---|---|---|---|---|---|
| kwant default | 6.6 min | $1.07 | 15 | 37 | 6 |
| BMad Method | 8.5 min | $3.34 | 38 | 34 | 5 |
| OpenSpec | 10.9 min (see note) | $0.32 | 4 | 11 | 1 |
| Spec Kit | 8.4 min | $1.33 | 15 | 55 | 10 |
| Superpowers | 8.7 min | $2.04 | 26 | 52 | 7 |

All tests passed in every repo at the end.

Note: OpenSpec stopped twice and waited for me. About 4.9 minutes of that was actual work.

All five todo apps worked. The interesting part is everything around the code.

**kwant default** was the quickest. The plan lived in the chat, not in files. Then the QA bot did something I didn't ask for: it fired 30 `todo add` commands in parallel and checked how many survived. Only 11, 14 and 14 of 30 made it on three tries. Lost updates. The Backend bot fixed it with a file lock, and QA also caught tracebacks on a malformed JSON file.

<div class="frame"><img src="{{root}}assets/media/fw-todo-kwant-qa.webp" width="1440" height="900" loading="lazy" decoding="async" alt="kwant's QA bot verdict on the todo CLI: 30 parallel todo add runs, only 11, 14 and 14 of 30 saved"></div>

**BMad Method** was the most expensive by far: $3.34 and 38 model calls for a todo list. The Lead looked at the job and cut the middle steps itself (UX, architecture and stories were marked skipped), but it still wrote a brief and a PRD, and the review loop ran a lot of commands. QA found a real one: with a read-only data folder, `todo add` crashed with a traceback and still printed "added 1".

<div class="frame"><img src="{{root}}assets/media/fw-todo-bmad-gate.webp" width="1440" height="900" loading="lazy" decoding="async" alt="The BMad team in kwant stopping at the Story plan gate before any code is written"></div>

**OpenSpec** was the cheapest run of the whole experiment: 32 cents, 4 model calls. It left the nicest paper trail too, a proposal, design, spec and task list archived under `openspec/changes/archive/2026-12-06-add-todo-cli/`, plus a living `openspec/specs/todo-cli/spec.md`. The flip side: 11 tests, no QA pass, and the Verify step was skipped. Cheapest, and the least checked. It also asked me a question halfway (archive now, or build first?), which is where most of the wall time went.

<div class="frame"><img src="{{root}}assets/media/fw-todo-openspec-question.webp" width="1440" height="900" loading="lazy" decoding="async" alt="OpenSpec's Lead asking &quot;Build first, then archive?&quot; in a kwant question card"></div>

**Spec Kit** wrote the most tests: 55. QA found two bugs: undecodable command-line bytes crashed it and left a `.tmp` file behind, and `todo list | head -1` threw a BrokenPipe traceback. Both fixed. But here's the honest bit: on this run only the constitution made it to disk. The Lead handed the Specify step to the Backend bot, the middle steps got marked skipped, and the Lead said so plainly.

<div class="frame"><img src="{{root}}assets/media/fw-todo-speckit-nospec.webp" width="1440" height="900" loading="lazy" decoding="async" alt="Spec Kit's Lead reporting that no spec, plan or task files were written to disk on the todo run"></div>

**Superpowers** wrote a design doc first (`docs/superpowers/specs/2026-12-06-todo-cli-design.md`) and 52 tests. QA found two edge cases most people never test: a symlinked data file got replaced by a regular file, and deeply nested JSON blew up with a RecursionError.

## Project 2: dark mode for an existing app

Second project, harder on purpose. I wrote a tiny notes app, "Pocket Notes": an `index.html`, three JS/CSS files and three tests. Then each team got this:

> Add a dark mode to this app, with a Settings page. The Settings page lets me pick the theme: Light, Dark or System (follows the OS). Save the choice in localStorage and apply it on load without a flash of the wrong theme. Link Settings from the header, and keep the existing notes working. Add tests (`npm test`, which runs `node --test`) for the theme logic. No new dependencies.

This one has real design choices: where the theme script goes, how "System" reacts to OS changes, how to avoid the flash.

| Setup | Time (active) | Nudges | Cost | Tests | Lines added |
|---|---|---|---|---|---|
| kwant default | 8.1 min (8.1) | 0 | $1.64 | 28 | +421 in 7 files |
| BMad Method | 40.4 min (31.2) | 5 | $3.85 | 13 | +278 in 8 files |
| OpenSpec | 28.7 min (24.5) | 2 | $1.95 | 17 | +475 in 15 files |
| Spec Kit | 36.1 min (25.4) | 6 | $2.36 | 25 | +830 in 26 files |
| Superpowers | 29.2 min (21.9) | 3 | $2.20 | 31 | +594 in 11 files |

All tests passed in every repo at the end. "Lines added" counts committed code, tests and docs together.

A "nudge" is me typing some version of "looks good, go ahead with your defaults" after a step ended and the team sat waiting. I took the idle minutes before each nudge out of "active" time, so a framework that waits for you more doesn't look slower at the work itself than it is.

All five shipped a working dark mode. I served each built app in headless Chrome and measured when the dark theme got applied: all five set it before `DOMContentLoaded`, so none of them flash. Here are the five results side by side, real screenshots of the real apps:

<div class="frame"><img src="{{root}}assets/media/fw-notes-all-dark.webp" width="1440" height="651" loading="lazy" decoding="async" alt="Pocket Notes in dark mode, built five times: kwant default, BMad Method, OpenSpec, Spec Kit and Superpowers"></div>

<div class="frame"><img src="{{root}}assets/media/fw-notes-all-settings.webp" width="1440" height="651" loading="lazy" decoding="async" alt="The five Settings pages with Light, Dark and System choices, one per framework"></div>

They look nearly identical, which is the point. Same model, same prompt, same result on screen. The differences are in the process and the paper.

**kwant default** did it in 8.1 minutes with zero nudges, the cheapest run on this project. QA found the bug I liked most in the whole experiment: change the theme on Settings, press the browser Back button, and the notes page shows up in the old theme (the browser's back-forward cache restores the stale page). Fixed with a `pageshow` handler.

<div class="frame"><img src="{{root}}assets/media/fw-notes-kwant-qa-back.webp" width="1440" height="900" loading="lazy" decoding="async" alt="kwant's QA bot: not ready for review, pressing Back from Settings shows the notes page in the old theme"></div>

**BMad Method** went all the way this time: brief, PRD, UX (with HTML mockups), architecture, two stories, story plans, build, review. All eight steps done. Its QA wrote a Playwright script and ran 136 of 137 checks green (the one failure was in the seed app, not the new code). It's also the most expensive run again, $3.85, and needed five nudges. It was also the only build without a fix for the Back-button case the other four handled. One more catch: all of `_bmad-output/` stayed untracked in git, so the paperwork doesn't ship with the branch unless you add it.

**OpenSpec** left `openspec/changes/add-dark-mode/` with proposal, design, spec and tasks. The Lead handed the build to the Frontend bot, QA found the Back-button bug too. The change folder didn't get moved to the archive, so you'd archive it yourself.

**Spec Kit** produced the biggest paper trail by a mile: `specs/001-dark-mode-settings/` with spec, plan, research, data model, contracts, quickstart, checklists, tasks and before/after screenshots. 26 files changed, +830 lines. But after the Analyze step the team stopped without building, and I had to tell it "Analyze looks good, go ahead and implement". Once it did, it found the Back-button bug as well.

<div class="frame"><img src="{{root}}assets/media/fw-notes-speckit-settings-dark.webp" width="1440" height="896" loading="lazy" decoding="async" alt="The Settings page built by the Spec Kit team, in dark mode"></div>

**Superpowers** asked me to approve a design before planning (that's the method, and I like it), wrote a design doc and a step-by-step plan into `docs/superpowers/`, and ended with the most tests on this project: 31. QA caught the Back-button bug here too.

<div class="frame"><img src="{{root}}assets/media/fw-notes-superpowers-design.webp" width="1440" height="900" loading="lazy" decoding="async" alt="The Superpowers Lead in kwant asking for approval of the dark mode design before planning"></div>

## What I learned

1. **On small, clear jobs, ceremony costs money.** BMad cost 3x kwant default on the todo app for a similar result. OpenSpec was the cheapest because it did the least, including no QA.
2. **The QA step is where the value is.** Across the ten runs, the QA bot found and the team fixed real bugs: lost writes under parallel adds, crashes on bad files, BrokenPipe, symlinks, RecursionError, and the Back-button theme bug in four of the five dark mode runs. Not one of those was in my prompt.
3. **Same model, same UI.** The five dark modes are almost pixel-identical. Frameworks change the paper and the process, not the taste.
4. **Paperwork only helps if it lands in git.** BMad's whole output folder stayed untracked on project 2. Check `git status` before you merge.
5. **Bigger methods ask more questions.** The heavy frameworks stopped between steps and waited for a person. If you want to walk away, plain plan-then-build is the most hands-off.

## Which one for which job

| You want | Pick | Why (from these runs) |
|---|---|---|
| A small, clear change, fast and cheap, with QA | **kwant default** | Fastest on both projects (6.6 and 8.1 min), zero nudges on dark mode |
| The cheapest run plus a spec that lives on | **OpenSpec** | $0.32 for the todo app and a living `openspec/specs/` file. Add your own QA |
| Product thinking: PRD, UX, architecture, stories | **BMad Method** | Only run with full PRD/UX/architecture docs and mockups. Most expensive both times |
| A full spec folder you can hand to someone | **Spec Kit** | spec, plan, research, data model, contracts, checklists. Most tests on the todo app (55) |
| A design talk first, then a plan, then lots of tests | **Superpowers** | Design approval before planning, most tests on dark mode (31) |

## The cost of all this

Both projects, all five setups: **$20.10** of model usage for the ten finished runs (todo CLI $8.10, dark mode $12.00), measured from kwant's per-bot usage. Sonnet 5.5 everywhere. For context, the most expensive single run (BMad, dark mode) was $3.85 and the cheapest (OpenSpec, todo) was $0.32.

## How to try it

1. Install kwant (open source, AGPL-3.0, runs on your laptop or a VPS): [kwant.si](https://kwant.si).
2. Turn on **Dev mode** for a space, add a **Coding team** and point it at a repo.
3. In the team's settings, pick a framework and where it should stop for review. The [Frameworks docs]({{root}}docs/frameworks.html) list each one's steps, roles and files.
4. Talk to the Lead. Approve the gate. Watch the Dev desk fill up with what landed.

<div class="frame"><img src="{{root}}assets/media/fw-dev-desk.webp" width="1440" height="900" loading="lazy" decoding="async" alt="kwant's Dev desk listing what landed across the runs, with plain-language summaries of each commit"></div>

All raw numbers come from kwant's own usage counters and the git history of each repo, on December 6, 2026. If you run the same prompts and get different results, I'd honestly love to see them.


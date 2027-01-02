# Business (Otto)

A Business space (New space › Business; marked in this browser by `space.ts`, `kwnt.businessSpaces`) opens on the desk with no bot list beside it; the sidebar's Business row shows only in such a space. A desk for starting and running a business with Otto, a lead bot that sets up specialist bots. Frontend only; every bot is an ordinary kwant bot (`POST /api/kwants`, messages via `POST /api/chat/send`), so approvals, routines and the Inbox work as usual.

## Files
- `BusinessView.tsx`: onboarding (4 starts: idea / existing site / find an idea / idea to clarify) and the desk. Layout: a top bar (business switcher, site chip, tool search, language, theme, new business), a dotted desk with the business card, Otto's chat window and a dock of tools in groups, a right rail (status, suggested tasks, activity and team) and the widgets below (drag to reorder, menu to swap). The page scrolls as one and reflows by its own width (container queries in `business.css`): under 1080 px the rail goes under the desk, under 760 px the card sits above Otto's window.
- `DeskParts.tsx`: business card, Otto's window (dragged by its title bar or the grip's arrow keys, double-click puts it back; kept as `ottoPos`), right rail, dock (a dot under a tool whose bot is at work). `Menu.tsx`: the desk's dropdown, in place of native selects. `TaskSheet.tsx`: handing a task to a bot. `Widgets.tsx`: the widgets. `apps.ts`: the dock's tools, shared props, `siteOf` and `suggestions`.
- `otto.ts`: bot specs per tool (`SPECS`), model choice by difficulty (`pickModel`: light → Haiku-class, medium → Sonnet-class (the website too), heavy → Opus-class (Otto and IdeaLab); Fable/Mythos never; falls back to Codex, Grok, local and other connected engines), `modelOptions` / `modelInText` (the task sheet's model menu, and a model named in the task wins over the tier's pick; the bot's `preferred_model` is saved to it), personas, state per space in localStorage (`kwnt.business.<spaceId>`).
- `firstSteps.ts`: the first two steps of a new business, run by the desk (`Business.stage`). Otto's plan is found in his chat by its title line and filed in the space's Documents under a free name (`planDoc`; a file already there is never replaced), then WebBuilder is set up and gets the whole plan (as the person last saved it) with `siteTask`. It files through the person's session, because the server lets no bot write a document. `Launch.tsx`: the steps on the business card, and the sheet for Documents, the plan and the site preview (a sandboxed frame, no scripts, no network).
- `skills.ts`: the specialist skills (website, ads, outreach, leads, pipeline, brand, social, research, idea). Plain strings, because the test bundler can't load `.md?raw`. A bot's persona gets its skill without the front matter; what needs the person's OK is said once, in `SAFETY` (otto.ts), not in every skill. Otto doesn't carry the idea skill: IdeaLab does.
- `styles.ts`: 27 website styles; `pickStyle` matches the brief, the person can override. Adapted from the MIT ui-ux-pro-max catalogue.
- `i18n.ts`: it / en / de, defaulting to the app's own language when one is picked (`kwnt.language`), else the browser's. The page is `translate="no"`, so the app's word swap leaves it to these. Dictation passes `autoLang` so Whisper writes the language spoken, never translated.
- `business.css` (imported in `main.tsx`): kwant's tokens; the page's own theme switch (system / light / dark) sets `data-theme`, which picks look.css's light or dark set.
- `lean.ts`: buttons marked `data-magnetic` lean toward the mouse; `data-progress` fills a button while it works (`business.css`).
- `art.ts`: the app tiles' colours. Art like `OttoMark.tsx` and `styles.ts`, so all three are palette files in `tests/lookBudget.test.mjs`.

## Rules that must stay
- Spending, sending email or messages, publishing and accepting terms always wait for the person's approval.
- The website is built without asking, never published: `siteTask` and `SAFETY` keep that for the person.
- A cost warning shows before a second bot starts while others are working (counted as "got a task in the last 30 min").
- Colours stay in kwant's palette (`tests/kwantLook.test.mjs`); no bare "kwant"/"agent" in visible text (`tests/wording.test.mjs`).

## Known gaps / next steps
- The step from plan to website runs in the browser, so the desk has to be open for it; it picks up where it was the next time it opens.
- Businesses, and which spaces are Business spaces, live in the browser (localStorage), not on the server.
- Leads, website visits and campaigns widgets show labelled sample data; they need real sources (connectors, analytics).
- Otto doesn't create bots from chat by himself: he proposes them through kwant's hiring; the app creates them when a tool is opened.
- Effort can't be set per bot in kwant; only the model is chosen.

Checks: `npx tsc --noEmit -p .` and `npm test` in `frontend`.

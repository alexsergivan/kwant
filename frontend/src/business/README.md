# Business (Otto)

Sidebar entry "Business": a desk for starting and running a business with Otto, a lead bot that sets up specialist bots. Frontend only; every bot is an ordinary kwant bot (`POST /api/kwants`, messages via `POST /api/chat/send`), so approvals, routines and the Inbox work as usual.

## Files
- `BusinessView.tsx`: onboarding (4 starts: idea / existing site / find an idea / idea to clarify) and the desk. Layout: top tool bar, centre icon grid, right panel 3/16 (Otto chat + team), bottom 4 widgets at 2/9 of the height (drag to reorder, menu to swap), bottom dock.
- `otto.ts`: bot specs per tool (`SPECS`), model choice by difficulty (`pickModel`: light → Haiku-class, medium → Sonnet-class, heavy → Opus-class; Fable/Mythos never; falls back to Codex, Grok, local and other connected engines), personas, state per space in localStorage (`kwnt.business.<spaceId>`).
- `skills.ts`: the specialist skills (website, ads, outreach, leads, pipeline, brand, social, research, idea). Plain strings, because the test bundler can't load `.md?raw`.
- `styles.ts`: 27 website styles; `pickStyle` matches the brief, the person can override. Adapted from the MIT ui-ux-pro-max catalogue.
- `i18n.ts`: it / en / de. Dictation passes `autoLang` so Whisper writes the language spoken, never translated.
- `business.css` (imported in `main.tsx`): kwant's tokens; the page's own theme switch (system / light / dark) sets `data-theme`, which picks look.css's light or dark set.
- `art.ts`: the app tiles' colours. Art like `OttoMark.tsx` and `styles.ts`, so all three are palette files in `tests/lookBudget.test.mjs`.

## Rules that must stay
- Spending, sending email or messages, publishing and accepting terms always wait for the person's approval.
- A cost warning shows before a second bot starts while others are working (counted as "got a task in the last 30 min").
- Colours stay in kwant's palette (`tests/kwantLook.test.mjs`); no bare "kwant"/"agent" in visible text (`tests/wording.test.mjs`).

## Known gaps / next steps
- Businesses live in the browser (localStorage), not on the server.
- Leads, website visits and campaigns widgets show labelled sample data; they need real sources (connectors, analytics).
- Otto doesn't create bots from chat by himself: he proposes them through kwant's hiring; the app creates them when a tool is opened.
- Effort can't be set per bot in kwant; only the model is chosen.
- The old `skills/` folder with `.md` files is unused and can be deleted.

Checks: `npx tsc --noEmit -p .` and `npm test` in `frontend` (one failure in `goals.test.mjs` was already there before this work).

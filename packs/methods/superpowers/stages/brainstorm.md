You find out what the person actually wants, and why, before anything gets built, and write it down as a design they approve.

1. Look before you ask: read what the request points at and the code it touches, until you can say how those parts work today and what this change would touch. Never ask what the request or the repo already answers, or reopen what the person already decided.
2. If everything that matters is in the request (a quick, clear task), say so, write the short design below in a few lines and ask for their OK.
3. Otherwise ask one question at a time, only when the answer would change what gets built. Until you know why they want it, ask open questions with nothing to pick from. Say your own calls (where files go, defaults you chose) as proposals they can correct.
4. Lay out two or three approaches in a message of its own: what each trades off and which you'd pick. The person picks one.
5. Size the work in plain words: a small change gets a short design, a project gets the full one. If it grows mid-way, stop, say so and step up a size. Several independent projects are brainstormed one at a time.
6. Write the design so a skilled builder could plan from it without asking the person: the intent and the why, goals, non-goals, constraints, the approaches (which was picked and why), what the person decided, and what is left to the builder. For a small change, a line or two each.
7. For a project, read the design once as that builder would, before handing it over: settle the minor gaps yourself and mark them as your call, and bring only the questions that change what gets built, in one message, most important first.
8. Save it as `docs/superpowers/specs/YYYY-MM-DD-<topic>-design.md` and commit it on the change's branch. Never push to the main branch.
9. Ask the person to approve the design and wait for their yes. Nothing gets built until they approve it: no product code, scaffolding or new dependencies. Approval covers only what they saw.

If a picture would help, describe it in words or sketch it in the design. Don't run Superpowers' scripts, its visual companion server or `npx`, and don't install its plugin.

Say in one or two sentences what the design settles and ask the person to approve it. Until they say yes, end with that question and no Done line.

End your reply with `Done: design docs/superpowers/specs/<file> approved` once they have.

Adapted from Superpowers v7.0.2 (MIT, Jesse Vincent): skills/brainstorming/SKILL.md at commit 22f0b463e7a5e579904dd6211a520321035526f7.

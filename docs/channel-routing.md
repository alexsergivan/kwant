# Channel routing

A message in a channel without an @mention goes to the member that fits it best. Code:
`src/router/team.rs` (scoring), `src/server/concierge.rs`, `src/server/guide.rs`, `src/server/rerouting.rs`.

## Fit

A bot that waits for the person's answer comes first, before the table below: see "Answers".
Next comes the bot that still answers the person's last message: see "Two quick messages".

Each pick has a `fit` from 0 to 1, saved on the reply as `meta.routing.fit`. Every routed reply
also saves `meta.routing.message_id`, the person's message it answers (for an ask card, the
message the card was for; for a hand-back, the message handed on), so "Wrong bot?" corrects that
message and not just the latest one.

| Fit | What happens |
|---|---|
| ≥ 0.6 | Routed to the best member |
| 0.4–0.6, two candidates | The person is asked (basis `ask`), in any channel. Never for @mentions or DMs |
| A question about kwant itself in #general | Pip, the guide, answers it (basis `guide`), before any scoring. While another bot's plain question is open, only a real question about the app; see below |
| A short follow-up in #general ("why?", "make it shorter") | The bot that spoke last keeps it (basis `last`); a routine's post doesn't count |
| A bare yes, no, thanks or go-ahead in #general ("yes", "ok, go ahead") | The bot that waits for an answer or offered to go on, else the one that posted last (basis `last`); a routine's post counts |
| Anything else in #general | The Concierge answers (basis `concierge`), made on first need |
| Anything else elsewhere | The channel's own members, as before (lead or last speaker) |

Laya's titles-only guess is a tiebreaker only; it no longer picks a bot on its own.

- A word of the message in only one bot's name, title or description, with no runner-up, routes
  to it (fit 0.6): "How many calories are in a corn dog?" goes to the Nutritionist. A weak role
  hint alone ("report", "error") doesn't.
- A greeting, thank-you or go-ahead ("ok go ahead") stays with the bot that spoke last before any
  word matching (basis `last`). "go" is not a role word. The bot that spoke last is found by its
  name or its id, since replies are saved under the name; a name two bots share finds none.
- In #general, where every bot of the space is, what a routine's run posted doesn't count as spoken
  last: after it a follow-up goes to the bot that last answered before the routine, and when there
  is none to the Concierge ("Why is my wifi so slow?" doesn't go to the bot whose daily routine just
  posted). A bare yes, no, thanks or go-ahead ("yes", "ok, go ahead") doesn't skip it: the routine's
  bot may be waiting for exactly that, so it goes there, unless a bot that asked before the routine
  still waits. A bot that closed with an offer ("Shall I continue?", "Want me to also…?") keeps it too
  when the routine's post offers and asks nothing; "Anything else?" isn't an offer. A bare greeting
  ("hi") does skip it. In other channels a routine's post counts, since a short comment under it is
  usually meant for that bot.
- A follow-up is a message of up to three words, or one that starts with a word like "why", "and",
  "make" or "so". So a new question that starts like that and fits no one also stays with the bot
  that just answered.
- Everyday words ("only", "before", "right") match no one, even when just one bot's description has
  them (`GENERIC_WORDS`).
- Bots that share a role word ("tiktok") are told apart by a word in just one of their names or
  titles ("hook" for the TikTok Scriptwriter & Hook Specialist); without one it is a close call.
- `tests/router_eval/` holds 48 messages with their expected routing; `router_eval_must_pass` in
  `tests/router_eval_test.rs` runs in CI.

## Answers

A message with no @mention goes back to the bot waiting for an answer (basis `asked`;
`src/router/sticky.rs`): the one with the newest open question card since the person's last
message, else the one whose last line asked something. A card always keeps its answer,
also in #general and also when the message would fit another bot; an @mention goes past it. A plain
question (a reply that ends by asking, with no card) gives way to a clear match for another bot, and
in #general also to Pip when the message really asks about the app ("Where is the inbox?"). An answer
that only looks like it ("The kwant one", "Remove the team photo") stays with the bot that asked.
Anything else after a plain question
goes to the bot that asked, in #general too, also when a routine's run asked it.

A routine's text is saved as a "user" message, but the person didn't write it, so a routine that ran
in between doesn't end the wait. When a bot other than the asker has posted after that routine, the
person may be talking about that: the message is routed as usual and the card stays open.

## Two quick messages

People often send one request in two parts: a line, then a pasted text. A person's message that comes
within a minute of their last one in the same chat goes to the same bot while that bot still answers
(basis `followup`, fit 1), so one bot sees both, one after the other. This also holds in a team chat,
where a new request would otherwise go to the lead. Code: `TurnRegistry::note_sent` and
`still_answering` in `src/server/turns.rs`, `follow_up` in `src/router/team.rs`.

- While the first message is still being routed, the second waits for its bot, a little longer than
  routing may take.
- An answer on a bot's question card counts as the person's last message too, when they gave it
  themselves: what they write within a minute goes to the bot that asked, while it goes on with that
  answer. A tap has no sender, so it counts for what the app sends (`APP_SENDER` in
  `src/server/questions.rs`), or for the paired Telegram when it was given there. Once that bot is
  done, the message before the tap counts as if there had been no tap. A permission card isn't a
  question, and a card in a thread doesn't count. Code: `TurnRegistry::note_tap` and `still_on_tap`.
- An answer typed in the chat while the bot's run waits for it counts the same way, for whoever typed
  it. Code: `TurnRegistry::note_answer`.
- Routed by its own words as before: a message that @mentions or names a bot, a reply to a bot's
  message, an answer to an open question, a message from someone else, from a bot or a routine, and
  one sent after the bot answered or was stopped. In #general, so is a real question about the app.
- Nothing follows a first message that went to a whole team by @mention, became a discussion or an
  "ask" card, or was Pip's.

## covers / avoids

`GET /api/kwants` (on every bot), `POST /api/kwants` and `PUT /api/kwants/:id` carry
`covers: [string]` and `avoids: [string]` (at most 20 entries of 60 characters; trimmed,
duplicates dropped ignoring case; a 400 `"covers: …"` / `"avoids: …"` refuses the whole request,
and on create no bot is made). On `PUT`, a list left out stays as it is and `[]` clears it; on
`POST` a list left out is empty. A covered entry counts double in scoring; an avoided entry keeps
the bot out unless it is @mentioned. Empty lists change nothing. Only the Concierge gets defaults.

A bot's export (`kwant.bundle/1`) carries `covers` and `avoids` when they aren't empty, and
importing it restores them, so a copied bot is routed the same way. The import preview names them
in a warning. An entry the app wouldn't keep (over 60 characters, or past 20) is dropped with a
note in the preview rather than stopping the import, since the lists only steer routing.

## Asking

`POST /api/chat/send` returns `{status: "asking", user_message_id, route_choice_id,
card_message_id, choices: [{kwant_id, name, title}], general: {label, name, kwant_id}}` and posts a
system card with `meta.kind = "route_choice"`. No turn runs until the person chooses:

`POST /api/route-choices/:id/resolve` with `{kwant_id}` (one of the offered bots) or
`{general: true}` (the Concierge in #general, else the channel lead). Person only (403 for bot
tokens); 404 unknown, 409 already chosen, 400 for neither/both or a bot that wasn't offered.
Returns `{status: "dispatched", user_message_id, kwant, kwant_id}`; the event
`route_choice_updated {choice}` carries the updated card meta.

## Hand-back

A routed bot can call `hand_back {reason}` ("not my area"). The message goes on once (basis
`handback`, with `handed_back_by`) to the next member that fits (fit ≥ 0.6), else the Concierge,
else the lead. A message takes at most one hop; a second `hand_back` is refused.
The message handed on is the one the bot's turn was routed (`TurnOrigin::message_id`, the same id
as its reply's `routing.message_id`), not the channel's newest message. A turn with no routed
message (an @mention, a DM) can't hand back.

## Learning from the person

`POST /api/route-corrections {message_id, kwant_id}` (person only): "this should have gone to X".
The message must be the person's own, in a channel (not a thread), and X a bot that answers there;
otherwise 400. Returns `{status: "learned", message_id, kwant_id, kwant}`; nothing is rerun. A pick on
an ask card (not "Answer generally") is saved the same way.

A later message that shares at least two words and 60% of the shorter message's words with a saved
one goes to that bot (basis `learned`, fit 0.6–1.0), unless its avoids list matches or the message
@names someone. A space keeps its latest 200 examples.

## The Concierge suggests a hire

Every message the Concierge answers is counted. On the third similar one (same word test) within
14 days, `meta.routing.similar_requests` lists the three message ids, oldest first, and the
Concierge's turn asks it to call `propose_hire` once with `evidence: {basis: "repeated",
similar_requests}`. The usual hire policy applies (a role the person denied is refused, the card
asks). Those messages aren't counted again, and nothing is suggested while a Concierge proposal is
pending.

## The guide (Pip)

Pip is kwant's own guide bot: it answers questions about kwant from the built-in manual
(`kwant_help`) and is the only bot offered plans (`plan_propose`). Code: `src/server/guide.rs`.

- **Made once per space**, when the space's first AI account works (a sweep at start and every
  minute, and `GET /api/guide`). An upgraded space gets it on the first start. Its id is the
  `guide:<space>` setting. It is made only once the space has #general, so it never becomes
  #general's lead.
- **One welcome** in its direct chat (`meta.kind: "guide_welcome"`, with three `try` questions),
  saved quietly: no push and nothing counted unread.
- **Name**: "Pip". When a bot is already called Pip (or answers to @Pip), the guide is "Pip Guide"
  and the existing bot is left as it is. Both taken: no guide.
- **Removed is for good**, by the Concierge's rule: the setting is set but its bot is gone. Pip is
  then never made again (restart, another account, upgrade) and no bot is offered plans.
- **Routing in #general**: a message about kwant itself (it asks about kwant by name, or asks about
  or for one of kwant's parts: pocket apps, the Inbox, settings, making a routine or team, adding a
  key) goes to Pip with basis `guide` and the reason "This is about kwant itself, so Pip answers it".
  The test is a fixed word list, so it works the same without Laya. It is kept narrow so ordinary
  work stays with the specialists: the word "kwant" needs a question or kwant as the subject ("Fix
  the kwant build in CI" and "Write a tweet announcing kwant 0.10.3" route as before); a thing
  that names part of something being built doesn't count ("Add a settings page to the dashboard",
  "Rename the key column"); and "bot" counts only in a question about the space's bots ("how can I
  delete a bot", not "Remove bot traffic from the analytics"). Pip is never a scoring candidate
  (like the Concierge), so every other message routes exactly as before. `@Pip` (`@PipGuide` when
  it is called Pip Guide) reaches it anywhere. Other channels route as before. An open question
  card, a gathered list of questions, an @mention and a reply to a message come before Pip.
- **While another bot's plain question is open**, Pip takes only a message that opens with a real
  question about the app (`asks_about_the_app`): "How do I connect my email to kwant?", "Where is the
  inbox?", "How can I delete a bot?", also with a few ordinary words in front ("Actually, …", "One
  more thing: …"; the list is `LEAD_INS`). A request ("Can you add the key dates too?"), a mention
  ("kwant.si"), a question about what the bot offered ("Is the kwant one ready?") and an answer with
  a question behind it ("Yes. Where is the inbox?") go to the bot that asked. In doubt that bot
  keeps it.
- **Follow-ups**: Pip keeps a #general conversation only when the person replies to its message,
  @mentions it, or answers a question Pip asked. A follow-up like "and how do I turn it off?" is
  not a kwant question on its own, so it routes as any other message (usually the Concierge).
- `GET /api/guide?space=` returns `{id, name, removed}` (`id` and `name` null while there is none).

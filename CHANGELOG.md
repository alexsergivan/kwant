# Changelog

Notable changes to kwant, newest first. Version numbers follow the Mac app releases
([GitHub releases](https://github.com/alexsergivan/kwant/releases)). The server (`kwnt`) and the web
app ship from `main`, so changes under **Unreleased** are already on `main` but not yet in a Mac download.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## Unreleased

## [Mac 0.12.52] - 2027-01-02

kwant 0.12.52: a button that opens a bot's web page inside kwant and a chat line that says, on Linux, when kwant probably restarted because the computer ran out of memory.

### Added
- A web page a bot shares can be looked at inside kwant: press View page on its card. The page runs no scripts and loads nothing from outside (#3749)
- On Linux, when the computer runs out of memory, kwant now says so. If that is probably why kwant restarted, the chat tells you. If a program was stopped while a Claude bot's command ran, the bot is told and asked to start fewer programs at once (#3763)

### Changed
- kwant answers its own page. Another website, or a page on another port of this computer, is refused, except where a sign-in comes back. A link to a file in kwant on another website may no longer open: paste its address into the address bar (#3752)
- Codex bots use the apps you connect in kwant, under Plugins & MCPs. Apps connected only in ChatGPT, and Codex's own plugins, are off in kwant. Codex bots answer again when a plugin in your Codex brings its own server; before, each turn stopped at the start (#3769)

### Fixed
- In Chrome and Edge, a quick click or tap on a button in a chat could get lost, a click could land on the button next to it, and the chat could jump as the pointer crossed it. That no longer happens (#3736)
- When kwant asks you something itself, such as whether to go ahead with a plan, only you can dismiss the question (#3739)
- Before a bot clicks or presses Enter, kwant reads the widgets on a page more carefully, and asks you first when it may be a payment (#3743)
- When you have just answered a teammate's question, the team's lead no longer asks you for the same thing while the teammate goes on with your answer (#3765)
- A message that waits for you to sign in again still gets its answer when a routine runs in the same chat first (#3756)
- When a step waits for your OK, a routine that runs in the same chat doesn't count as your answer (#3758)

## [Mac 0.12.51] - 2027-01-02

kwant 0.12.51: payment cards that show much more of what is being paid, on a phone with the keyboard open, a lasting rule from a team's chat that counts for every bot in that team, with Undo, a chat that says which day your bots can answer again when every AI account is out for days and tools that finish installing by themselves, also when you close the window.

### Added
- A lasting rule you give a team in its chat counts for every bot in that team, once the bot that answers has saved it. One line in the chat shows the rule, with Undo, and the Memory tab lists the team's rules. Approval cards stay as they are (#3718)

### Changed
- Before a bot adds a file to a page, kwant looks at the page, and some uploads ask for your OK first (#3697)
- On a small phone with the keyboard open, the message box takes one row instead of two while a bot waits for your OK, so you see more of what it asks. The card stays where it is when you start typing, and a longer message gets its second row back. With the Large text size on a very narrow phone, the box keeps its two rows (#3727)

### Fixed
- On Linux, kwant installed with the one-line installer keeps running when memory runs out and the system ends a program a bot started. Before, the whole kwant service was stopped and started again. Run the one-line installer once more to get this. If you wrote the service file yourself, add `OOMPolicy=continue` to its `[Service]` part (#3703)
- After an upload or a push that failed, a bot says your work is live only once a real one has run, not after a step that only names it, such as one with `--dry-run` (#3704)
- A bot still finds a page's buttons, such as "Save", when the page has many fields with nothing to name them, and a dropdown with nothing picked yet goes by its label (#3706)
- On a phone with the keyboard open, a payment card shows much more of what is being paid above its buttons, and the card for a long command now usually shows the start of the command (#3708)
- When you tap a quote and then send a message, the chat stays with your new message. On a slow phone, opening a card from Needs you takes you to its message in the other chat. Tapping a quote while a reply is being written takes you to the quoted message. On a slow computer, the message you tapped in Needs you gets its ring, and the chat no longer jumps back to it after you scroll away (#3710, #3720)
- More fields turn red when their value is wrong: the link of your server in "Move", your calendar link, an amount in a letter's list and the branch a new worktree starts from. When a value is fine and only sending it failed, the field stays plain and the words say what went wrong, as with Composio's key, "Repo to watch", Claude's sign-in code and Telegram's bot token. When a suggested tool couldn't be installed, its card says what went wrong (#3639)
- When all your AI accounts are out of usage until another day, the chat names that day, such as "Mon 4 Jan, 15:00 CET", not only the time. When the wait is six hours or longer, it also says how to get new messages answered sooner. If a routine is due again before then, the run that met the limit is skipped, not kept for later, unless a webhook or an email started it (#3715)
- When a suggested tool can't be installed and another try can't help, its card says why and leaves out "Try again". If the bot that suggested it was deleted, the card closes and says so. If you installed it or said no to it in another window, the card shows that at once. When "Not now" or giving Composio to your bots didn't work, you are back on the button you pressed. If you add Composio on its tile and it was already added, the tile says so and lets you change it there (#3641)
- A tool you just installed in another window shows as ready at once, or says that you need to sign in, also in a chat that already shows an installed tool. If you delete a bot while its suggested tool is being installed, the tool and the key you typed are removed too (#3643)
- If you close or reload the window while a suggested tool is being installed, the install finishes by itself, and its card in the chat says how it went. If kwant stops during such an install, the half-installed tool and the key you typed are removed at the next start, and you can press Install again. A tool from "Find a tool" finishes its test by itself too: if it doesn't start, it is removed again with the key you typed (#3645, #3647)
- When you delete a tool in the tools window, its card in the open chat says "Removed in Settings" as soon as you close the window (#3713)
- Only your own message answers a question that waits for you, not one a bot posts in the chat. After a bot's post, the card's buttons answer it. Behind a proxy with its own password prompt, kwant's buttons work and your messages count as yours (#3722)
- While all your AI accounts are out of usage, a chat keeps every message and one-time routine it says it will answer later, not only the first. Once an account is back, the bot is asked to answer each of them. A message you send twice is kept once. If a message can't be kept, for example because something else already waits in that chat, the chat doesn't say that it will answer later (#3725)
- A message that waits for you to sign in again isn't given up after a day while your next one is still on its way. If that one has to wait too, both are kept for another day (#3728)

## [Mac 0.12.50] - 2027-01-01

kwant 0.12.50: sheets you can pull down to close on a phone, reviews that open the right task and approval cards that say what "Always allow" covers and how long it lasts.

### Changed
- "Ask only when risky" asks before git throws away unsaved changes outside the bot's own folder (#3678)
- "Ask only when risky" and the check for production steps read more closely which program a command runs (#3679)
- "Ask only when risky" keeps better track of the folder a command works in (#3680)
- "Ask only when risky" and the check for production steps know more ways a command can change the folder it works in (#3681)
- On a phone, every sheet with a handle slides down to close (#3688)
- The "Always this session" button on approval cards is now called "Always allow" and says what it covers in that chat: any command, any file or one tool. A line on the card says how long it lasts. Writing and editing files are one answer now; if you allowed only one of them before, that still covers only that one. On a phone with the keyboard open, more of the command stays in view above the buttons, also on an iPhone with iOS 27.2 or older (#3582, #3634, #3675, #3690)
- A bot's key press in kwant's browser is sent by the key's name (#3695)

### Fixed
- In Docker, when memory runs out, the system now stops what a bot started and kwant keeps running. Before, kwant itself could be stopped (#3654)
- kwant asks you about a command less often when the only reason is a search pattern in it (#3663)
- Your 👍 on a party or results card stays in the open chat when the guests' names are deleted (#3665)
- When you answer on a bot's question card and write again within a minute, your next message goes to that bot while it is still at work, unless you name another bot (#3667)
- When you type an answer to a bot's question and write again within a minute, your next message goes to that bot while it is still at work, unless you name another bot (#3668)
- A Framework step whose result you haven't seen stays open, also when the team's lead had to wait before its summary because of a usage limit, its budget, a restart or a busy browser (#3671)
- When a team's lead had to wait because of a usage limit, its budget, a restart or a busy browser, the teammates it then @mentions start working (#3672)
- "Review in Inbox" opens the task you pressed it on, also when it is among the older results, and says so if the Inbox doesn't have it. An opened card in Review says what the card on the Mission board says (#3686)

## [Mac 0.12.49] - 2026-12-31

kwant 0.12.49: teams of bots that keep moving when one ends with a question, a card that says when a bot wants to start several helpers at once and less clutter from bots' working files.

### Added
- When the bots' working files from one chat take up more than 5 GB, or the disk is almost full and clearing them would help, Needs you says so. One button clears them, right away or once the bot has finished. Your own files stay (#3608)

### Changed
- "Ask only when risky" reads more kinds of commands (#3583)
- An "Always allow" for a production step covers that step alone (#3601)
- A warning about a spending jump or a burst of messages leaves Needs you a day after it happened. Warnings about a key, or about a message a bot sent right after it read text with orders in it, stay until you dismiss them. A sentence like "The checks pass: the page opens" doesn't raise a warning (#3610)
- When a Claude bot wants to start several helpers at once, the card tells you that, and that each helper uses your Claude plan or credit. Unless approvals are off, it asks every time (#3604)
- Each chat's bots get a temp folder of their own for downloads, renders and other working files. kwant clears it about six hours after the chat's last turn, once no work there is open (#3606)
- With Claude, a bot that only reads (a ticket's brief, a project map or a dry run) is told no for a few more commands, such as `docker ps` (#3617)
- A bot's click by number and the look before it use one list of the page's controls (#3624)
- Before a bot's step in the browser, kwant looks through the page part by part (#3626)
- "Run Claude inside the VM" now uses Claude Code 2.1.358. After the update kwant sets that VM up once more: the first message to a Claude bot there starts it, which can take a few minutes. Press Retry when it's done (#3430)

### Fixed
- When a bot says a site is live but hasn't looked at it since its last change, kwant adds a note. Asking for a text and a pull request, or for text that the product itself shows, counts as asking for a change to the project (#3354)
- When a bot finishes its part and ends with a question to you, the next bot's task starts instead of ending as failed (#3600)
- A question you answer the moment it appears no longer stays open on its card (#3597)
- In Needs you, the reason in a stuck row has room for three lines, so a longer bot name no longer cuts it off (#3560)
- In a long chat, a bot that runs on an API key gets your newest message once in each request (#3377)
- Work you hand to a bot while kwant is still starting runs once (#3613)
- A bot also gets an answer from web pages with unusual scripts (#3619)
- A Grok bot can edit files in a folder with a comma or square brackets in its name (#3628)
- A bot that puts something out with the project's own upload or publish script, or after your yes on its card, tells you once that it's live (#3630)
- When a message didn't go through and you send it again, a bot answers it, also when another bot wrote in the chat in the meantime (#3632)
- A bot can keep using a browser tab after a page there took too long to read (#3622)
- When you move through kwant with the Tab key, you now also see when a switch that is on, a ticked box or the chosen tab has the focus: in Appearance, Skills, Routines, the Jira setup and the calendar link help, and on New worktree and Create worktree (#3636)

## [Mac 0.12.48] - 2026-12-31

kwant 0.12.48: one yes that holds for updates to the same public page, buttons that fit small phones when a bot needs you, code structure checks for six more languages, red buttons that are easy to read in the light look, a clear ring in more places when you use the Tab key and quiz results that add up on every screen.

### Added
- Dev mode: the Code structure check on the card before a push now reads Rust, Go, C#, C/C++, PHP and Ruby too: functions that got more tangled and files that grew too big. A push in several languages is checked in each, and the row says what wasn't checked. On first use it downloads tree-sitter's parsers (2 MB). The check of JS/TS, Python and Java also works when the temp folder is behind a link, as on a Mac (#3483)
- After you've said yes twice to updating the same public game, website or page, the question offers "Yes, and don't ask again". For 30 days, and at most 5 times a day, the chat then shows one line instead of a card, with "See the question" and Take back beside it. You're still asked when the bot says that a test failed, that it costs money or that it can't be undone (#3421)

### Changed
- Adding a Telegram bot or a calendar link offers the same choice of where to keep it as GitHub and Jira do (#3462)
- When Claude starts helpers for a bot, their commands run in the bot's own folder too (#3477)
- When a bot wants to change a file that sets what its tools may do in its folder (Claude's settings, hooks, skills, commands and agents, or Codex's config, hooks and rules), kwant asks you first, in every approvals mode (#3440)
- A Grok bot can't change the files that set what its tools may do in its folder: the step is refused, and the bot is told so (#3447)
- Approval cards name each part of a call, and Always allow covers the action named on the card (#3555)
- With Claude, kwant asks about payments, production steps, locks and changes to a bot's tool settings (#3445)
- Bots on a kwant server are told which programs bots have installed there, so a later task doesn't have to search for them (#3578)
- kwant.si: a new "Watch the demo" video, 1:18, of kwant 0.12.44 with one continuous voiceover and matching captions (#3219)

### Fixed
- With reduced motion on, the tooltip of a bot's row in the sidebar opens with its words in it right away (#3394)
- Open a card on the Needs you page, and the box above the message box now starts with that question. When a bot has several open questions, its row in the sidebar and that box name the same one (#3321, #3329)
- On a narrow phone, Mark handled is easy to read beside "Answer" and the bot's name, and a long name ends in "…" inside its button (#3363)
- On phones, when Stop is there too, the main button of the box that says a bot needs you has a row of its own, with Mark handled and Stop below it (#3370)
- Press Allow, Deny or Push anyway on a card, and the chat stays where it is while the card leaves (#3381)
- With the Tab and arrow keys, you now see where you are in more places, such as search, the "+" menu, the browser switcher, the bars of a chart and a field with a mistake in it. Most of them show kwant's violet ring. In New bot, controls no longer hide behind Cancel and Create bot. In the light theme, the errors under "Repo to watch" are easy to read (#3411)
- When what you typed or picked is wrong, these fields now have a red border, not only the words below them: Composio's link, a repo or branch in Dev mode, a token limit, a name for a trip, the access token, an idea that is too long, a letter's fields, a note about a tool and the backup command. When only saving or sending one of them failed, it stays as it was. In more fields the red border is solid, and with the Tab key you still see where you are: a space's or a goal's name, a scenario, the phone webhook and Telegram's bot token. On a phone, "Repo to watch" is as high as Save beside it and the "Team" picker above it (#3425)
- The shield beside a bot's name keeps its color when that bot is selected in the sidebar: amber for "Approvals off", green for "Asks before acting". It also lines up with the name now (#3403)
- On a phone, slide What's new down to close it (#3450)
- When you move through kwant with the Tab key, you now see when a violet button has the focus, such as Save, Add or Connect, also on the cards that ask where to keep a login or token (#3486)
- The end of a quiz looks and reads right: the Winners sticker on the big screen keeps its round edge in Chrome, and one player "wins" while a team "win" (#3503)
- When nobody scored in a quiz, the results card says "Final scores" like the big screen, instead of naming a winner with 0 points (#3521)
- When nobody scored in a quiz, the host's phone promises the final scores instead of winners, and on the results card a tie shows every winner (#3525)
- When nobody scored in a quiz, the players' phones name no winner, and equal scores share a place in the results: 1, 1, 3 (#3529)
- In the light look, "Undo team" can be read again when you remove a ready-made team. It was white on pale pink and looked switched off (#3512)
- In the light look, red buttons such as "Delete" and "Revoke" stay easy to read with the mouse on them. They get a red edge instead of a darker red (#3522)
- In the light look, more red buttons are easy to read, for example "Stop" in a chat, "Delete Team" and "Remove" on an AI account (#3526)
- "Stop" on a task card stays easy to read right after you jump to it in the light look. On a phone, "Stop" on a task, in a thread and in a team chat, "Remove" on an AI account and "Delete Team" are easier to tap (#3531)
- On a phone, the bar over a thread shows the thread's name and whether it is working, above "Stop" and "Archive". On a narrow phone, "Keep" on an AI account and "Save Changes" in Manage team are no longer cut off (#3535)
- On a phone, one tap on "Stop", "Archive" or "Direct chat" is enough while you rename a thread: the name is saved and the button works (#3537)
- Move through Pip's menu, or the menu of a note from a bot, with the keyboard, and your place stays when a bot starts or finishes meanwhile (#3540)
- A bot's click or key waits until kwant has read the page (#3432)
- kwant reads the page once for each click or key a bot makes in the browser (#3434)
- After a restart, a bot's click or key picks up the page that was still open (#3442)
- If Continue couldn't send every waiting task, you can press it again, and it sends only the missing ones (#3325)
- When a model on an API key declines a request, kwant's own follow-ups stop there: no continuation for a missing picture, no "keep going" turn, no retry for a busy browser page and no second try at a Dev mode card. A routine or hand-off whose reply broke off midway counts as failed, with the reason, and so does a hand-off whose automatic continuation ended in an error (#3359)
- When a team's change is stuck, the line that says why is now in plain words and tells you how to go on: write in the chat. When a model on an API key declines a step, the change shows Stuck right away, says why, and goes on when you write in the chat (#3416)
- A bot gets the text and title of more pages (#3405)
- When Claude is asked too often for a moment, your bots no longer stop for an hour. kwant took that short limit for a used-up account (#3501)
- When Claude refuses your sign-in, the chat says you are signed out and where to sign in again, or your bot answers from your next account (#3499)
- Asking for a dinner idea, a gift or a name gets you a plain answer, without mockups or a second reply. Ideas for a page, a feature, an app or a logo still come with a picture (#3505)
- When a bot finishes something and asks how it looks, sounds or works for you, you get its answer right away (#3496)
- A bot's fetch from GitHub works however it writes the command, and gets only what is new (#3517)
- When a bot's teammate asks you something in the team chat while it works on a task, the task waits for your answer before it is reviewed (#3475)
- After a reconnect, the live view shows the window that is in front, also when another window opened it (#3515)
- A table in a bot's reply stays in the open chat when the work is marked done. Your 👍 and the message it replies to stay too (#3491)
- When a bot has answered a wrong review finding before a push, the reviews of its next pushes of that branch know the answer, so the same finding comes back less often (#3459)
- A bot on Claude no longer tries a page reader that Claude Code doesn't offer it before it opens a web page (#3485)
- After a bot pushes to GitHub, kwant tells it the whole commit id, so merging that commit works the first time (#3493)
- If none of the tasks in a lead's reply can go to a teammate, the lead hears it right away, once per message, and can do the work itself, pick someone else or tell you (#3399)
- A Grok bot no longer stops in the middle of its work when it tries Grok's own scheduler (#3478)
- When a teammate is already working on something in the team chat, the lead knows, and new work it hands them waits until that is done (#3472)
- Seven ready-made teams, like Online shop and Inbox: "Connect email" now asks for your Gmail or Outlook app and gets its tick only when the team's bots can use it (#3507)
- When a bot suggests a fact while the Mission board is off, Needs you shows it once, and says "Confirmed" after you confirm it (#3497)
- When you answer a bot's question after its turn has ended, the bot goes on with a model at least as strong as the one that asked. After a longer wait it first checks what has changed (#3406)
- When the browser is busy, a routine, a hand-off or a board task tries again by itself only when that is safe (#3533)
- kwant starts a failed board task again by itself only when that is safe; otherwise the task waits and says what to check first (#3542)
- After you stop a lead's review of a result, it stays stopped: no new review, and the lead hands on no further work. The task's card says so too. When a lead gets stuck while it sums up its team's results, the results are still reviewed (#3435)
- Ready-made teams like Online shop now list every routine they add, all counts are right, and a simple schedule reads "Weekdays at 8:00 AM" (#3510)
- When a routine runs at one time on some weekdays, its Inbox item names the days. The setup card of a ready-made team is right once you turned a routine on, and "Undo team" says that it removes the team and what its bots have (#3544)
- Docs: the approvals pages say what runs without a card under "Ask only when risky". A bot may add packages to its project without asking; choose "Ask before running commands" to see new packages first (#3572)
- On a phone, the switch that turns a whole AI on or off, like Claude Code, is as easy to tap as the switches of its accounts: a tap just above or below it counts too (#3558)
- A message you send again after a lost connection arrives only once. Once kwant has your message, the bot answers it, even if your connection drops right then. For the API: a `client_message_id` counts for 24 hours in its chat, also after a restart and also when the text is different, so give every new message an id of its own (#3568, #3570)
- When the browser was too busy to say whether a click went through, two different clicks, such as Send and then Pay, are now two questions to check instead of one, and each says which click it means (#3574)
- When kwant restarts before a bot could start on your answer to its question, the chat says so and asks you to write it again (#3576)
- Turn your phone while a bot needs you, and the box above the message box stays on the question you were on. If Mark handled had just failed, it still says so (#3581)
- Close the menu of a note from a bot with Escape, copy its text, or cancel deleting it, and the keyboard is back on that note's "⋯" button (#3562)
- When you write to a bot that is still answering you, its next answer knows which message you replied to, which screen you asked Pip from and what you want to get back. A change you ask a busy lead for starts at its Framework's first step (#3352)

## [Mac 0.12.47] - 2026-12-30

kwant 0.12.47: quick follow-ups that go to the bot still answering you, Claude keeping its reasoning from step to step, switches that are easy to tap on a phone and deleting that clears up more.

### Changed
- kwant's libraries are updated to their newest compatible versions (#3320)
- In Routines, a routine that waits for a sign-in or a new key now says Waiting, and a one-time one says when it will run (#3290)
- When a bot asks you to check something, its row can now say what to look for, such as a Slack message or an email (#3286)
- When the browser is busy, the chat tells you in plain words, and in your own time, when your bot tries again (#3305)
- When a second bot checks a task, the evidence it reads is tidied up the same way as the reply (#3323)
- Deleting a guest's chat stays quick with many saved approvals. On a very large database, the first start after this update can take longer, once (#3380)
- On Telegram, a question without choices now says how to answer it: reply to its message. "kwant couldn't save your answer" is now a reply to the question, so one tap takes you to it (#3385)
- The install page on kwant.si explains how kwant gets HTTPS by itself on a Linux server, how much disk and memory the images need, and how to see what setup would do without installing anything (#3395)
- Claude's own background watches are off in kwant, like its own scheduler: a bot uses kwant's routines and follow-ups instead (#3452)
- On Windows, Claude runs its commands in Git's bash, as kwant itself does. Without Git for Windows, Claude can read and write files again, and the bot can tell you how to install Git when a step needs a command. On Windows this needs Claude Code 2.1.139 or later (#3460)

### Fixed
- Ask a bot to just write instructions or a summary in the chat, and you get that, without a code change; and a bot that has checked that something is live can keep saying so (#3296)
- If a sign-in to an MCP server runs out while a bot works, kwant can often renew it right away and repeat the call. With Claude Code, this doesn't work yet in the Mac app or on Windows (#3264)
- A routine that ends in an error now counts as failed instead of done, and kwant runs it again by itself only when that is safe (#3516)
- When a model on an API key declines a request, the bot says so in one line that names the model and what you can do next. A reply cut off at its output limit now says so too (#3341)
- A bot on an Anthropic API key now keeps Claude's reasoning while it works through several tool steps, instead of starting to think again after each one (#3343)
- The chat says so when a bot can't start on your answer, and asks you to write it again (#3202)
- A task held up by a bot's question to you can start once that bot finishes newer work from the same lead, and gets both results (#3258)
- When a newer message in a chat replaces one that kwant promised to retry after a usage limit, the chat says so once, so you know to ask again if you still need it (#3262)
- When a bot goes back to an earlier message and a newer one isn't tried again by itself, the chat says so once, so you know to ask again if you still need it (#3338)
- While your message waits for a sign-in, its card also says if today's spending stop, the bot's budget or a move of the space holds it, and the notification says what the bot waits for. A message that met a rejected API key can wait too, until you replace the key. After 24 hours without an answer, Needs you asks you to send it again (#3284)
- When you send a second message within a minute, it goes to the bot still answering your first, unless you name another bot (#3294)
- A bot that hands work to teammates now carries on more reliably once they finish (#3233)
- When an item above the message box was already handled, Retry says so and sends nothing (#3225)
- When a bot's Claude reply ends, Claude Code's own copy of the chat on disk is deleted, after Stop or an error too. Your own Claude Code sessions stay (#3367)
- Deleting a guest's chat also deletes what kwant kept from it: its summary, the bot's questions and prompts held for a retry. What earlier deletions left is removed at the first start (#3361)
- Deleting a bot also deletes what kwant kept about its chats: browser steps it asked you for, its to-do lists, notes on your answers and warnings about it. A browser it was holding for you is free again (#3383)
- On a phone held sideways, the heading and buttons of the box that says a bot needs you stay in view (#3248)
- When a bot needs you, one quick scroll down now takes you all the way to its chat's newest message (#3260)
- The line that says a bot also needs you somewhere else stays in view while you look at its question here (#3220)
- When a push waits for your OK, one scroll down reaches the chat's newest message more reliably (#3307)
- If Mark handled, Retry or another button in the box that says a bot needs you fails, someone using the keyboard stays on that button (#3311)
- "Now", "After" and the new value in a proposed change to a task are easier to read (#3332)
- On a phone, the switch that turns an AI account on or off is at the right edge and easier to hit (#3365)
- On a phone, the last small switches are easy to hit: in Settings, in a new space, for skills and tool servers, and for a bot's tools. A tap just beside one counts too (#3374)
- Approval cards can now list each step a command takes, so you see more before you allow it (#3309)
- A goal's timeline can now tell you why no new fix starts, and it names the other goal when it waits for that goal's fix or was broken by it (#3376)
- When a bot asks you to do a step, the task another bot gave it can wait for your Done or Skip (#3277)
- In Apps & accounts, a bot that picks its AI automatically is listed under an account that can run it, not under one that has no key (#3270)
- The list of buttons and fields a bot gets is complete on more pages (#3387)
- Ordinary words in chats and records are hidden by mistake less often (#3390)
- In the dark theme, a bot's status icon in the selected sidebar row has the same color as its word, like amber for "Waiting for you" and green for "Done" (#3392)
- Loose ends now closes a GitHub case by itself once its issue or pull request is closed or merged, and keeps quiet ones up to date (#3401)
- When a team's change is stuck, its chat now says "Stuck" and why, instead of "Approval", and "Mark handled" is the only button. The same goes for a hand-off that has been running for over 30 minutes. In Needs you, the reason has room for two lines (#3397)
- On a Linux server with your own domain, running the one-line installer again with the same version keeps kwnt's right to use ports 80 and 443, so you don't run `setcap` again. When kwant can't use those ports yet, the installer says what is enough: with a service you run `setcap` and kwant starts by itself, otherwise you run the installer again (#3409)
- Secrets are hidden in more cases, and the text you see while a bot works hides them where the saved text does (#3419)
- When a bot finishes something and asks you to try it and say what is still wrong, you get its answer right away (#3454)
- A comment in a command ends with its line (#3467)

## [Mac 0.12.46] - 2026-12-28

kwant 0.12.46: chats that stay at the newest message when you turn your phone, answers that come one after the other and checks that can read the answer they judge.

### Changed
- When a routine has to wait because its AI account is signed out or its key no longer works, its notice says it will run when you sign in again or update the key, and its History says what that run waited for (#3242)
- When a model's account has no key, the chat's model picker links straight to that account in Settings (#3269)
- Internal (docs only, no change in the app): the README on GitHub is about half as long, with new pictures and a new demo loop from 0.12.44; the long self-hosting details have a guide of their own (#3231)

### Fixed
- Turning your phone keeps a chat at its newest message. With Reduce motion on, kwant follows at once when you resize the window, turn your phone or open its keyboard (#3192)
- When a second bot checks a task that was done in a chat, it can now read what the first bot answered there, not only its notes (#3187)
- When you rename a bot, only its own past messages get the new name. Messages from a bot with the same name in another space keep theirs (#3211)
- When a bot makes a choice itself before it answers you, a message you send meanwhile waits for that answer first (#3217)
- When a bot can't start a task it was handed, the chat says so more clearly, with less repetition (#3190)
- A goal that needs fixing keeps your other goals waiting less often (#3193)
- When a bot hands work to its teammates, it keeps better track of who is still busy in that chat (#3197)
- When a bot asks you to check something, Needs you makes it easier to see what to do (#3199)
- When a bot stops a chat, a message of yours that waits there for a sign-in keeps waiting for its answer. Your own Stop still ends it (#3222)
- A team that works on by itself is clearer about which earlier browser step to check first (#3213)
- Secrets in chats and records are hidden in a few more cases (#3173)
- Secrets in the commands that kwant shows after a failure are hidden in a few more rare cases (#3227)
- Bots skip an OpenRouter or NVIDIA account without an API key when they can use another one. If kwant can't read your saved keys for a moment, an open accounts page keeps its list (#3204)
- After you press Stop, a team on a Framework doesn't start its next step until you write again (#3236)
- After the last review round, a bot can answer a question or a "wait" from you first, while the card waits for your choice (#3183)
- When an AI account needs an API key and has none, Add key is the main button on its card. When no account is ready, the page says each one shows what it needs (#3229)
- A bot can look around first and then fetch from GitHub in the same command with your connected GitHub account (#3215)
- Changing a bot's MCP servers while it works is now handled more reliably (#3207)
- Point at a bot that waits for you in the sidebar, or Tab to it, and you can read its whole sentence on top of the chat. The tooltip closes when you scroll the list or open a menu, and phones don't show it (#3241)
- If kwant can't save your answer in Telegram, by email or on the question card, it says so and the question stays open (#3239)
- A bot set to a model by name also runs on that model when it uses a space's own API key, if the provider lists it (#3250)
- After the pause at 64 hand-offs, you can press Continue again if kwant restarts before all the waiting ones were sent (#3256)
- When a line in a code review or on a What landed card is a bit too long, kwant shortens it and keeps the rest (#3254)
- A few lines you can see after a restart or a stop now spell kwant's name right (#3267)
- When the only API key your bots can use was rejected, kwant tells you to replace that key (#3252)
- An error above the message box now stays with the question it belongs to when you step to another (#3167)
- In a team chat, a longer request that matches a bot by only one everyday word, such as "do research, then build it", now goes to the team's lead (#3274)
- Saving changes to an MCP server while a bot or a test uses it is now handled more reliably (#3288)
- On the Routines page, what you type in the add box stays when you turn your phone or resize the window (#3299)
- When a second bot checks something a bot worked ahead on, it can read the post the bot made about it (#3301)
- If the browser stops answering while a bot presses Enter, kwant can ask you to check what happened (#3275)
- When you write in a task's thread, the bot that handed the task out can read your words and the answer in its next reply (#3279, #3336)
- The fainter text in a stopped reply, a paused budget and a proposed change is now easier to read, above all in the light theme (#3315)
- kwant hides secrets in chats and in its own records in one more rare case (#3313)
- kwant asks you before a bot pays on a website in one more case (#3334)
- When the browser stops answering while a bot clicks, kwant can ask you to check what happened in a few more cases (#3327)
- On a phone, an AI account's name has the full width in Settings, with its status and switch below it. An account with a rejected key has one main button, Replace key (#3348)
- kwant checks payment pages more carefully before a bot acts on them (#3358)

## [Mac 0.12.45] - 2026-12-27

kwant 0.12.45: a line that says what waits in another chat, replies that catch up after a stall, goals that say what happened to their fix and reviews that read more of big pushes.

### Changed
- When a bot waits for you in another chat, the line that leads there says what waits, in the same words as the bot's row in the sidebar. It takes one line, or up to two on a phone, and Open is never cut. In a team chat, a member with something here and something newer elsewhere gets the line too (#3140)
- The review before a push now reads up to four times as much of a big push, when the reviewer's model has room for it (#3120)

### Fixed
- When live updates stall during a reply, the chat usually catches up by itself, without a reload. That also helps when kwant runs behind two nginx proxies, where a long reply could leave the chat on "Working". It can take about 45 seconds (#3156)
- A goal says whether its look or fix was cancelled, stopped or put off, and then shows Failing, not Fixing or Active. When a goal is looked into again, its open view follows the new look, not the older one's result (#3142)
- When a provider rejects an account's API key, the AI's card in Settings says "Key rejected" and asks for a new key, not "Ready". The settings of a bot that needs that key usually say which account to fix, and the sidebar doesn't show the account as signed in (#3171, #3158)
- When a bot can't use its model because an API key is missing, the chat's model picker now says so, on a phone too. The bot's settings also say it when no model is chosen, and no longer name another account beside "Custom API" (#3163)
- When a reply can't start in Claude's sealed box, the notice in the chat says so once, with one Retry. Scroll away from it, and the box above the message box says it (#3148)
- When you send a message while your AI account is signed out and then another one in the same chat, both wait, and one answer covers both once you sign in again (#3175)
- Search (Ctrl K) shows the bot's name on mission lines and on suggested MCP servers, and the filter for one bot finds those lines in channels too (#3180)
- When a bot replies in Telegram, the message starts with that bot's name (#3185)
- On a small phone, the box for adding a routine no longer shows a cut-off text, and Run now keeps its room with larger text. (#3161)
- In Dev mode, kwant asks less often about deleting data when a bot clears its own test files. Database files in the bot's folder still ask (#3138)
- In Dev mode, kwant is better at telling which branch a push goes to when a bot works in another folder, so its question about main fits the push more often (#3144)
- After the pause at 64 hand-offs, Continue also starts a bot whose teammate finished in the meantime, with that teammate's result. A bot that is still on an older task of its own gets the result it was told to wait for, too (#3165)
- A goal that fails again waits for you while its last task still needs your check. It goes on once you put that task back and it ends, or when you cancel it (#3169)
- Your other chats keep going while kwant packs a large space for its move to another computer (#3147)
- When a project map or a Jira ticket can't run, kwant more often tells you the right thing to fix: the account that is signed out or out of usage, or the AI your team lead uses (#3151)

## [Mac 0.12.44] - 2026-12-27

kwant 0.12.44: buttons that stay in view under a long question, accounts without a key under Not used, waiting tasks that go on by themselves and critical review findings that reach you.

### Changed
- When a push is too long for its review to read whole, the review reads code first, then tests, docs and data. The push card says how many files it read, and your bot is told which code it didn't read (#3118)

### Fixed
- Only your own Stop in a chat keeps a routine or a goal's step from being tried again (#3063)
- In Settings, an account that needs an API key and has none now sits under "Not used" with Add key, instead of among the accounts your bots use (#3068)
- A task that waits for a teammate's result goes on by itself once everything it needs can be read again, without a restart. If that takes more than a few minutes, the chat says so once, and a task that waits for one that no longer exists ends with the reason (#3071)
- When kwant can't look up a bot's hand-offs for a moment, a team lead isn't pushed on while its team may still be working or a question is open, and its job isn't listed as done in the Inbox too early. If a task can't be handed over in that moment, whoever sent it hears so and can try again (#3078)
- A routine that comes due after kwant's own check found your AI account signed out now waits too, and runs after you sign in again. Before, it waited only after a reply had already failed. (#3085)
- When a bot asks you to check whether a step already went out, Retry above the message box is no longer the filled button, and the line under the question says when to mark it handled and when to retry (#3086)
- When a bot was cut off at a step that may already have gone out, Retry above the message box asks you to check it first, then sends your message again if you say so; it used to say "Couldn't retry" (#3089)
- When a bot's question above the message box is long, only its text scrolls: who it is from and the buttons stay in view, also after an error (#3098)
- On a Framework team that never stops for you, a critical finding left after the last review round now reaches you in more of the ways a reviewer writes its count, like "critical: 1" or "one critical". Spec Kit's last check also says how many of the tasks it added are critical, so kwant asks you about those too (#3091)
- Hiding of secrets in chats and records is more thorough (#3100)
- When you pick a model, an account that needs an API key and has none no longer offers its models. Add the key and they come back. A bot already set to one of them says in its settings that the key is missing, and the Custom API card says "No key" instead of "Ready" when that is its only account (#3096)
- A notice title sent to a webhook is now also plain text that any app can show when a name in it has a curly apostrophe or a long dash, such as "Ann's list needs you", unless something else in it isn't plain, like emoji or non-English letters. It then has ' or - where the app shows the other sign, so if you filter webhook titles on that sign, look for the plain one too (#3106)
- On a task, Retry, Try again and Unblock ask you to check its last step first when a bot stopped in the middle of it, the same as Retry in a chat (#3103)
- The Running now list opens inside the chat, also next to the sidebar or with the Panel open, and gets narrower when the chat is narrow (#3114)
- When you approve a bot's `git push origin main`, kwant sends it with your connected GitHub account. Before, it failed on a server whose git has no login of its own. If you chose Always allow for pushes to main, they now go through without a question (#3113)
- In Settings, a coding agent's row shows the right "Last used" time once you open its Recent activity. Before, it could still say "Never" for one that had just been used (#3126)
- When an old session ends just as you sign in again, kwant opens or offers Try again instead of showing an empty sign-in form. Pressing Continue while a sign-in link still waits for its answer shows one "hasn't answered yet" sentence, not two (#3131)
- On a phone, the play icon on a routine's Run now button is its full size again. On very narrow phones, a routine's four buttons show only their words (#3133)
- A chat's name gets more room in the header when the window is narrow or the Panel is open: the buttons, the repo and "N working" get shorter first (#3122)
- When a bot stops without pushing a fix for a push kwant held, kwant asks it again, at most twice. Then the card says the bot stopped and the push waits for you. The card also catches up when you come back to the window (#3110, #3108)

## [Mac 0.12.43] - 2026-12-26

kwant 0.12.43: a sign-in form that keeps your place, a sign-in page that says when it gets no answer and Draw and Start that name the account that needs you.

### Fixed
- Tidier hiding of secrets in failure lines (#3012)
- The watchdog warns less often about an ordinary sentence that mentions a Bearer header (#3018)
- kwant is more careful after a browser click that didn't get an answer (#2927)
- Pressing Draw on a project map, or Start on a Jira ticket, a second time now names the account that is signed out or out of usage (#3024)
- When kwant doesn't answer for a moment while you sign in, the sign-in form stays with what you pasted and the code you're waiting on, instead of going back to the start screen. A sign-in link that was refused in that tab now says so on the form (#3026)
- When a routine stops after a browser step, its row in Routines now says what to check before you run it again, also with History closed (#3028)
- When a bot has asked you to check whether a step already went out, Retry on something that failed later shows you that question first, with Send again and Not now (#3022)
- With Reduce motion on, a bot's row in the sidebar no longer goes blank for a moment when it starts to wait for you (#3038)
- When kwant doesn't answer a sign-in link or Continue for 15 seconds, the page says so, and you can try again or sign in another way. A late answer still signs you in, and without a connection the form says so in every browser (#3041)
- A routine run you stop right after a send says to check whether it went through (#3036)
- In Settings, an account whose API key was refused now says "Key rejected" and offers Replace key, instead of asking you to sign in (#3050)
- When a Framework's code review still finds something after three rounds, the team fixes it once more and carries on, or asks you to pick "Fix it" or "Don't fix it" (#3033)
- When a team lead's message hands work to four teammates who wait for each other, all four are asked, and each starts after the one it waits for. Before, one could be left out, or get the result of an older task (#3044)
- In light mode, the words on amber buttons and in amber notes are darker and easier to read, also under the mouse (#3046)
- After a space moves to another computer, budget notices, suggested connections and tool lists keep their details, and a chat there asks you to add an account when that computer has never had a sign-in (#3049)
- When a bot needs you in another chat, the line that takes you there now also shows when something else from that bot waits in the chat you are in (#3058)
- When you remove an account's API key and no other account can answer, the chat asks you to add an account instead of saying that the key stopped working. A new API key for this computer also clears the "Needs sign-in" that its old key left in a bot's account list (#3057)
- A routine that waits for you to sign in again no longer looks like a failed one: its notice and its reason in History aren't red, and "Open routine" goes to that routine. With several spaces, "Open routine" now also finds a routine that failed (#3062)
- A message you send while kwant is signed out of its AI account is no longer lost: it is kept for a day, and the bot answers it by itself when you sign in again. If you write in that chat again first, the bot answers your new message instead (#3055)
- When a bot was cut off while sending something and asks you to check, its row in the sidebar starts with what to check, and the note in its chat shows the whole explanation (#3064)
- A Docker image built with `KWNT_CLIS` no longer prints a Codex PATH warning, and a CLI that hangs stops the build after a minute (#3045)
- A task that waits for a teammate's result keeps waiting when the result, the teammate's open question or a bot can't be read; it used to start without the result or end (#3061)

## [Mac 0.12.42] - 2026-12-26

kwant 0.12.42: a heads-up before a Claude sign-in ends, a sidebar that says what a bot waits for and an app that stays open when you change networks.

### Added
- kwant tells you some days before a Claude sign-in ends, in Settings and in Needs you, so you can sign in again before your bots stop (#2980)

### Changed
- In the sidebar, a bot that waits for you now says what for on a line of its own, below "Waiting for you" (#2972)

### Fixed
- Board tasks are more careful after a browser step (#2921)
- When kwant runs a failed routine again by itself, the bot now knows why the last run failed and what the earlier runs already did (#2982)
- On a Framework team, the next step also goes on when you check a browser step more than a day later, for up to a week (#2984)
- A Framework bot that carries on with a step is reminded to check its earlier browser step first (#2988)
- When a bot has more than one thing waiting for you, its row now shows the question you need to check first (#2990)
- When something between you and kwant holds back live updates, you can still send messages. kwant says "Replies show a few seconds late" instead of "Offline" (#2962)
- When kwant doesn't answer for a moment, for example right after you change networks, the open app stays open with what you typed, instead of going back to the start screen (#2974)
- When a routine stops after a browser step, its History in Routines now says what to check before you run it again, and then why it stopped (#2969)
- When your bots can't work because an account is signed out, the sidebar now says which one and takes you to it, so you can sign in again (#2993)
- A routine that comes due while your AI account is signed out now waits and runs after you sign in again, one-time routines too. One-time routines that waited for a bot's monthly budget now run as well (#2995)
- A routine or a goal's step that went quiet stays stopped when you press Stop in the bot's chat (#2999)
- When a newer message in a chat replaces a promised retry of a busy browser step, the chat says so once, so you know to ask again if you still need it (#3000)
- When kwant can't look up the task a teammate should wait for, it no longer gives that teammate the work too early. The chat says it wasn't sent, so you can ask again (#3006)
- With two or more spaces, a notice title sent to a webhook is now plain text that any app can show, such as "Home - Writer needs your approval", unless a name in it has special signs or non-English letters. It has "-" where the app shows "·", so if you filter webhook titles on " · ", look for " - " too (#3007)
- When your bots can't work because an account is signed out, the chat now names that account and offers to sign in again (#3002)
- When kwant can't look up what a team lead already handed on in a chat, the lead no longer hands on new work too early. The chat says who wasn't sent it, so you can ask the lead again (#3010)
- A routine or a goal's step that runs in a thread stays stopped when you press Stop there (#3015)
- Node and Codex start again in a Docker image built with `KWNT_CLIS` (#3016)

## [Mac 0.12.41] - 2026-12-25

kwant 0.12.41: bots that can change filled-in fields.

### Added
- Bots can replace the text in a filled field, not only add to it (#2870)

### Fixed
- In the bot list, a bot with more than one thing waiting for you shows the oldest one first (#2930)
- When kwant doesn't answer at all, the start screen says so after 15 seconds and offers Try again (#2944)
- After the connection drops, chats start updating again by themselves even when kwant doesn't answer the sign-in check, instead of staying at "Offline · reconnecting…" until you reload (#2947)
- Behind a proxy that waits for the first bytes, live updates now connect right away instead of after 15 seconds. If two nginx proxies sit in a row, set `proxy_buffering off` in the outer one (#2958)
- When the connection for live updates gets no answer while it opens, kwant says "Offline · reconnecting…" and tries again by itself, instead of showing no new messages until you reload (#2953)
- Pasting a repo before GitHub is connected now says to connect GitHub, on the Dev mode card and on the desk's Link a repo, with a button that opens the form in place. The card used to say "Saved". Once you connect from the card, it watches the repo you pasted (#2942)
- When a routine stops after a browser step, its line in the Inbox and in Needs you now says what to check before you run it again (#2951)
- When a routine stops after a browser step, Needs you in the chat now also says what to check before you run it again, and the Inbox gives that sentence its own line (#2960)
- After a browser step that got no answer, bots are more careful in a few more places about carrying on by themselves (#2898)
- When a bot asks you to check something in a chat first, that question now stays in Needs you until you write there or dismiss it (#2902)
- Replies kwant continues by itself are more careful after a browser step (#2906)
- When a teammate can't finish after your late answer, the ones waiting for its result no longer start. They end as not started, and the lead hears both in one turn. (#2911)
- When a teammate hits a usage limit right after your late answer, its task now waits for the reset and goes on with your answer. What waits for its result keeps waiting, and the lead hears once, when it is done. (#2925)
- A task handed to another bot that waits for an earlier one still waits for it when kwant restarts right as it is handed over; before, it could start without the earlier result (#2964)
- When a teammate's work gets stuck and kwant stops it, the hand-off now ends as failed instead of "stopped by the user". If its last browser step may have sent something, it names that step and says to check it first, also for a reply in your own chat. (#2938)
- When a routine run gets stuck and kwant stops it, the run now says it got stuck instead of "stopped by the user". If its last browser step may have sent something, it names that step and says to check it first. (#2949)
- When your Claude sign-in runs out, your next account answers. With no other account, the chat tells you and shows a **Sign in again** button (#2934)
- When your project map can't be drawn, it can now tell you why: which account to sign in to again and where, that every model is out for now, or that This machine is off (#2956)
- When no account can look at an idea, read a Jira ticket or write a skill from Show it once, kwant can now tell you why: for example, which account to sign in to again, and where (#2967)
- Turns kwant starts by itself are more careful after a browser step (#2928)
- On a Framework team, the next step waits until you have checked the browser step kwant asked you about (#2940)

## [Mac 0.12.40] - 2026-12-25

kwant 0.12.40: more web forms your bots can fill in and stopped work that stays stopped.

### Changed
- kwant's icons come from the latest Lucide set, so many are redrawn a little: the key, the megaphone, play, links and message bubbles among them. Icons that only decorate are now always hidden from screen readers (#2818)
- A team's repo link is shown in its plain form (#2894)

### Fixed
- When a board task, a handed-over task or a routine fails after a browser step that may have sent something, kwant now asks you to check first in more cases and gives the reason too; and the reason a goal, skill or routine draft failed now reads like a failed chat reply (#2830)
- When a reply in your chat fails after a browser step that may have sent something, the chat and Needs you now ask you to check first in more cases (#2844)
- After a restart, kwant is more careful about continuing a reply that was in the middle of a browser step (#2862)
- Work that runs by itself is more careful about starting again after a browser step (#2872)
- Bots are more careful after a browser step that got no answer (#2879)
- With ntfy, a notice's title shows names in Ukrainian or German, or with an emoji, instead of question marks. A receiver that doesn't decode RFC 2047, such as an ntfy server older than 2.4.0, shows such a title in its encoded form (#2888)
- A stopped routine's notice says what to do first (#2881)
- Board tasks are more careful about starting again after a browser step (#2884)
- A mission's watching bot is more careful after a browser step (#2886)
- A board task or a routine run you stop now stays stopped until you start it again: AutoFix and the mission no longer pick it up by themselves, and nothing asks or notifies you about it (#2849)
- When a board task stops after its last attempt, the chat now says what went wrong, for example that Claude couldn't be started, instead of only "no review after its last attempt" (#2852)
- When a board task stops after its last attempt, the reason in the chat is easier to read: it is one tidy line, names a denied tool once, and gives the cause of an error even when that is on the second line (#2868)
- A goal's fix you stop stays stopped: the goal no longer opens another attempt by itself or asks you about it. Press Try again on its task to start it again (#2877)
- After you cancel a goal's look into a problem, it no longer starts another one by itself (#2897)
- Goals are more careful after a browser step (#2905)
- Goals start nothing new while their history can't be read (#2910)
- Bots can now fill in text editors, tag boxes and dropdowns that a website gave no name. Typing into a listed control now follows the same rules as clicking it (#2841, #2842)
- A form's address is read from the form itself (#2847)
- Archived spaces says when the list doesn't load, and offers Retry, instead of loading forever (#2819)
- Long HTML mails are read faster (#2826)
- Text after an @ stays plain text for Claude and Grok in two more cases (#2820)
- "While you were away" runs only in your own chats: a Telegram customer's or a front desk guest's chat is skipped and doesn't use up the day's limit. When you stop everything a bot handed to teammates for a customer or a guest, they're told once that a person will reply (#2833)
- After you let a bot's push go, its card says "Pushed" only once the push has gone. Until then it says "Needs you", "Not pushed yet" or "Not pushed", and "Maybe pushed" when GitHub didn't answer in time (#2836)
- With Dev mode on, a bot that says an episode or a post is live is no longer sent back to prove a deploy (#2839)
- On a phone, the menu behind + in the message box no longer runs off the right edge of the screen, so "New pocket app" is never cut off (#2856)
- When a model fails while a bot works in the background, its error is no longer posted as the bot's answer (#2858)
- In the light theme, some labels on solid purple were almost black and hard to read: Pip's send arrow, Got it in the guided tour, the count when you drop files, the Dev desk count and the chosen Perch setting. They are white now (#2860)
- When you book a time from a bot's page in light Telegram, the day you chose was almost black on purple and hard to read. It is white now, and so is the Telegram icon in the share sheet (#2866)
- In #general, a question about kwant that starts with a few extra words ("Actually, how do I delete a bot?") goes to Pip, and a "yes" goes to the bot that offered to go on, also when a routine posted in between (#2864)
- When kwant stops answering while the app opens, the app says so after 15 seconds and opens by itself once kwant answers, instead of loading forever (#2832)

## [Mac 0.12.39] - 2026-12-24

kwant 0.12.39: a Helm chart for Kubernetes and one yes for merging that counts in every chat.

### Added
- Helm chart: run kwant on your own Kubernetes cluster with `helm install kwant oci://ghcr.io/alexsergivan/charts/kwant --namespace kwant --create-namespace`. It is published with each release from now on; the install page has the settings for an Ingress, updates and Argo CD (#2767)
- kwant.si has a FAQ page at /faq, with common questions about the open-source, self-hosted agent team, and /llms-full.txt for assistants (#2773)
- Home page JSON-LD and llms.txt link the kwant Wikidata item, Q142910925 (#2773)

### Changed
- On kwant Cloud the bar under a chat, a reply's Details and the hover on a bot say "kwant AI" instead of an internal model name, and Mission board › Performance always shows by bot. Your own kwant is unchanged (#2761)
- In Pip's help panel, the suggested questions sit in a strip above the box. Tapping one shows your question at the bottom at once, a question you already asked isn't offered again, and the suggestions hide while Pip answers (#2789)
- On kwant Cloud a finished task's review card says it was checked on "kwant AI" instead of an internal model name. Your own kwant is unchanged (#2804)
- When a board task fails because Claude, Codex or Grok couldn't be started, kwant now waits 1 minute, then 5, before it tries again, and the board shows when. Before, it tried again at once, and only once (#2811)
- The Frameworks "Never" card, Dev mode's "Production floor" text and the Production tick on the Plugins page now say when kwant asks: before production steps such as deploys, unless you pressed Always allow for that kind of step. A team on Never now reads "Builds without stopping" (#2775)
- Building kwant from source now asks for Node.js 22.22 or newer (before: 20). The apps and the finished binary don't need Node.js, so nothing changes there (#2822)

### Fixed
- Always allow on merging now counts in ordinary chats, hand-offs and routines too, not only during a Framework change, and also for the bots of the ready-made coding team: a bot is told it may merge the pull request it made for you once its checks pass. A merge rule you wrote yourself, in the bot's, its team's or the channel's instructions, still comes first. You can take Always allow back in the bot's settings, under Allowed without asking (#2762, #2752)
- In #general, a question about kwant itself now goes to Pip, even when another bot has just asked you something. A new question there no longer goes to a bot only because its routine just posted. An open question card still keeps its answer (#2759)
- In #general, your answer to a bot's question goes to the bot that asked, even when it mentions kwant. A "yes" or "go ahead" after a routine's post goes to that routine's bot (#2770)
- After you let a bot's push go, its card no longer says "Pushes like this always ask, every time." when the approval it still needs offers Always allow. Payments keep that line (#2776)
- After you let a held push go, its card no longer says the push still needs your OK when what is waiting is a deploy, a deletion or a payment by the same bot. The card links only to an approval for a push (#2777)
- When a bot asks something new after a reminder you didn't answer, the new question gets its own reminder (#2768)
- Connecting a coding agent with "Only the bots I pick": when a space's bots can't be loaded, the form says so and offers Retry, instead of saying the space has no bots yet (#2781)
- A Claude reply's details now name the model that really wrote it, also after an upgrade, a model switch or a fallback. Older replies that didn't save it say only "Claude Opus" or "Claude Sonnet", with no version. With "Run Claude inside the VM" on, "Opus" and "Sonnet" are named after the Claude Code in the VM. Letters and documents read with a Claude API key and no model picked now use Sonnet 5.6 (#2745)
- When the model fails while a bot works on a board task, drafts a goal or drafts a skill, you now see the model's error as the reason, and a board task waits before it tries again after a passing error (#2788)
- When Claude, Codex or Grok can't be started, the bot's reply is now marked as failed, with Retry and a plain sentence that says to check it's installed. Before, the system's error was saved as the bot's answer, and a hand-off or routine went on as if the work was done (#2784)
- Settings › Coding agents: while your spaces load, or when they can't be loaded, a connection says how many spaces it reaches instead of "a removed space" (#2793)
- In Pip's help panel, a question that couldn't be sent keeps the box and Send again in view on a short screen, the cursor returns to the box after Send again on a computer, and a question still being typed isn't lost when an earlier one fails (#2797)
- A bot whose sign-in card nobody answered can use its browser again: if the card is at least 30 minutes old when the bot next needs the browser, kwant closes it, says so in the chat and lets the bot carry on. If the site still needs you to sign in, the bot asks again with a new card, but sends no second notification about that site within 12 hours. Pressing Done or Skip on an old "needs you" card now makes the bot carry on with the newest job the card was blocking (#2782)
- A Grok bot answers in a very long chat again. On Linux, a long enough chat stopped Grok from starting, so the bot couldn't reply. Grok also gets the whole chat now, where it could be given only parts of a long one (#2794)
- An @ in a message stays plain text for Claude and Grok (#2796)
- If the disk filled up while you saved your settings, kwant could say "saved" and keep the old value. Now it names the setting it couldn't save and tells you to check free disk space. A bot that could save only some of the settings it changed says which one it couldn't, and gives you Undo for the rest (#2791, #2809)
- After a full disk, saving works again as soon as there is space, without a restart. New teams and bots could keep failing with "database error", and some changes that looked saved were gone after a restart. A save that failed while the disk was full has to be done again (#2824)
- A reply that kwant runs again keeps the options it started with (#2800)
- When a bot needs you to do a step in its browser, such as signing in, kwant and the bot now call the buttons on the card by their real names, Done and Skip. Some texts told you to press Decline, which the card doesn't have (#2803)
- Settings › Coding agents: a connection that reaches an archived space now shows the space's name, for example "Home (archived)" (#2802)
- More names after an @ stay plain text for Claude and Grok (#2805)
- Settings › Coding agents says when a list doesn't load, and offers Retry, instead of loading forever (#2807)
- The line above the message box and the Browser docs page now say Skip for a browser step, the button its card has. They still said "decline" (#2813)
- Follow-up work keeps the options of the chat it came from (#2814)
- A sign-in form's address is read from the form itself (#2854)

## [Mac 0.12.38] - 2026-12-24

kwant 0.12.38: Claude Opus 5.6 and Sonnet 5.6, time limits that really stop the work and @names with accents that reach their team.

### Added
- Claude Opus 5.6 and Sonnet 5.6, with their names, context sizes and prices, in the model picker, the model chip and Settings. "Opus" and "Sonnet" read as 5.6 with Claude Code 2.1.354 or later (5.5 before that, because that is what older Claude Code runs). With a Claude API key and no model picked, high-effort turns now run Opus 5.6, or the newest Opus the account can use (#2743)
- **kwant Cloud only: "Open my kwant".** A signed-in kwant.si account can open its own kwant with a ticket that works once, for a minute. A browser that is already signed in stays one entry in the list of signed-in devices. It needs `KWNT_CLOUD_HANDOFF_PUBKEY`; without it nothing changes (#2693)

### Changed
- On kwant Cloud, Pip suggests questions about apps and skills instead of AI accounts and models, and a bot's tools list no longer talks about AI engines (#2737)
- On kwant Cloud, the bar at the bottom of a chat says "kwant AI" instead of "Auto", and Pip no longer says the manual is on your computer (#2754)

### Fixed
- When a job runs into its time limit, the bot's program now stops too. Before, it went on in the background, used your AI account and could still change files. Work that hits a limit now counts toward the daily spending stop and the bot's budget, so either can be reached a little earlier (#2731)
- A team whose name has accents, like Équipe, now gets the message when you type @équipe, and of two bots called Zoe and Zoë, the one you name answers (#2681)
- The "N working" count at the top of a chat now leaves out bots that are only waiting for their usage limit to reset (#2589)
- A message from another bot, an outside agent or a customer can no longer pass off its own words as yours in a long chat's summary or in a quoted reply (#2668)
- When you type @José with the accent, the list of bots stays open, the whole name is coloured, and the line under the message box names the bot or team that will answer (#2679)
- On kwant Cloud, a large photo of a letter is made smaller so kwant AI can read it, and when the AI is off or paused for everyone, kwant says exactly that (#2691)
- After you leave kwant Cloud, your own kwant no longer keeps a "kwant AI" account that can't answer, and a space moved away from Cloud no longer takes it along (#2735)
- Pressing Approve or Check again just as kwant finishes re-checking a changed result no longer starts a second re-check: the fresh result stays, and no extra AI turn is spent (#2740)
- Your answer in a channel goes to the bot that asked you, also when that bot's daily routine posted something in between. "Ok, go ahead" goes to the bot that spoke last, and an everyday word like "only" no longer picks a bot (#2748)
- A bot's next question in a chat now gets its own reminder, even if you never answered the question card it last reminded you of there. Before, that open card kept the new question quiet (#2756)
- Connecting a coding agent right after opening Settings works: the form says your spaces are loading, ticks the current one when they arrive, and offers Retry if they can't be loaded (#2758)

## [Mac 0.12.37] - 2026-12-23

kwant 0.12.37: honest status while a bot waits.

### Changed
- The Linux app's notifications now run on the newest version of the D-Bus library behind them (zbus 6); they look and click the same (#2722)

### Fixed
- A bot waiting for its usage limit to reset, with nothing for you to look at, now says Standing by in the sidebar, as its chat header does, instead of Working (#2581)
- On kwant Cloud, when the AI can't be reached the chat says so in one plain sentence, not with an internal server address (#2629)
- When a bot replies to a message through the chat API, the bot that gets it is now told which bot wrote the reply instead of that it came from you (#2644)

## [Mac 0.12.36] - 2026-12-23

kwant 0.12.36: search that takes you to the answer, names with accents that find their bot, a What's new that's easier to scan and clearer help for Ollama models.

### Added
- When Ollama reads less than your bot sends, so the start of the chat can get lost, the chat now tells you once and names the setting to raise (#2598)

### Changed
- Math and diagrams in replies use the latest KaTeX 0.19 and Mermaid 13. Some diagrams look a little different: straighter arrows, mind maps that branch out to both sides, dates along a Gantt chart, and timelines that show every item. Math looks the same (#2527)
- What's new is easier to scan: each highlight has its own icon, and the smaller changes are grouped by area (#2654)

### Fixed
- When a bot's tools fail to start or a connection stops working, the bot now reads kwant's line about it as a notice from kwant, not as something it said itself (#2566)
- A bot waiting for its usage limit to reset now shows in the sidebar and in its chat header when it's stuck, has something for you to review or has finished, instead of saying Working. A bot whose model stopped answering now shows when it's stuck (#2568)
- After you restore an archived channel, a question the archive closed still says "Closed when the channel was archived", instead of saying you skipped it. Questions an archive closed before this update still read as skipped (#2570)
- A key-number tile in a reply now shows its whole label, on a phone too: a long label wraps instead of being cut off with "…" (#2578)
- On kwant Cloud, a kwant you bring along answers right away, even if its "kwant AI" account or its Custom API engine was switched off before the move (#2585)
- Copying a result as Markdown or CSV, and Show as text, now keep file names, paths, commands and links exactly as the card shows them, so "my_file_name.txt" is no longer copied as "myfilename.txt" (#2592)
- A Custom API bot's streamed replies now record the token counts your server reports, instead of a guess (#2614)
- On kwant Cloud, "Suggest a team from your words" works right away in a new space, with no AI account to add first (#2608)
- In Japanese, Chinese and Korean, the Enter that confirms a word no longer sends a guest's half-typed message, claims a gift or takes a place in the queue on pages you share, or skips ahead from a new bot's name, and Escape no longer closes the form (#2631)
- When one bot writes to another in a chat, summaries and quoted replies now name that bot instead of saying the message came from you, and quoted replies name a customer or an outside agent the same way (#2633)
- A bot can write a package name like `@types/node` without the chat saying it was not sent to anyone (#2642)
- A bot whose name has accents, like José or Zoë, now gets the message when you type @José with the accent (#2658)
- Picking an answer in search now brings the question card it was given on into view and lights it up, and a jump to a message far up the chat no longer stops short of it (#2648)
- Building kwant from source, as Homebrew does, no longer stops with an error on PCs with a recent Intel or AMD processor (#2675)
- Bots work ahead in a quiet chat only after you write there, once per message, so a daily routine sets off no extra runs, and a question a bot asks both in a reply and with a card gets one reminder (#2677)
- Every Copy button in the app now works when you open kwant at a plain http address, such as your computer's address on your home network, and says "Copied" only when the text was copied (#2665)
- When "Approve all" in the Inbox finishes, its card leaves the list right away, so a second press can't send the same approvals again; what failed or was stopped is still offered (#2685)

## [Mac 0.12.35] - 2026-12-22

kwant 0.12.35: typing in Japanese, Chinese and Korean, long answers that arrive whole and drafts that stay in their own chat.

### Changed
- kwant's libraries are updated to their newest compatible versions (#2520)
- The Mac and Linux app moved to Tauri 2.13 and WebKitGTK bindings 3 (#2519)
- The web app is now built with Vite 8, the latest version of the tool that builds it (#2526)
- The tip on a bot's avatar and on its row in the bot list now names its model the way the Model chip does: "Runs on Claude Haiku 5.5", not "Runs on Claude · Haiku" (#2541)
- When the browser is nearly empty, opening a page in it no longer waits about a second first (#2546)

### Fixed
- A space's 60 minutes a day of video transcripts no longer start over when kwant restarts, and reading the same part of a video again (read_attachment, then watch_video) doesn't send its sound or count it twice (#2522)
- Long chats on API-key models no longer turn a guess the bot made into something you decided: the summary of older messages keeps what you said apart from what the bot assumed or suggested (#2529)
- Editing a bot whose old name is over 40 characters: if you change it and it is still over 40, Save now shows kwant's own message, "Use 40 or fewer characters.", and not the browser's pop-up bubble. An old long name you leave alone still saves (#2535)
- On a quiz's results card, if deleting it failed, choosing Keep until then no longer leaves "Couldn't delete it" on the card (#2537)
- On a Framework set to never stop, a yes to a card about another action (like "OK to delete the old migrations?") no longer counts as approving the step (#2539)
- On a quiz you haven't opened yet, the From anywhere tab now says "The from-anywhere link is made when you open the quiz." instead of "Same Wi-Fi works now" (#2544)
- On your own pull request or issue that nobody else has written on, Loose ends now says it has had no activity, not that you wrote to someone and got no reply (#2549)
- A gathering's reminder whose wording starts with the price no longer begins with a space when there's no price (#2552)
- When a hand-off's result can't be posted in the chat it came from, the Inbox now says so and points you to the hand-off's thread; before, only the server log did (#2555)
- While a space moves to your server, Stop and Move now show that they're working, and say why when they fail; before, a failed press showed nothing (#2558)
- While a space waits to move to your server, the window now names the bots that are still finishing a task, instead of "[object Object]". If kwant no longer knows the move, the window goes back to its first step, so you can close it (#2560)
- When git can't list a linked repo's files, the reply after the project map is drawn now says so: none of that repo was read, so its files and links are missing from the map. Before, it said nothing (#2562)
- The card with a task's checks now names each kind of check in words, like "File exists" or "Command", instead of codes like "file_exists" (#2564)
- When git can't list a linked repo's files, the Map tab now says that none of it was read. Before, it said only part of it was read and that its parts would show after the next drawing (#2576)
- When you copy a task's checks as Markdown or CSV, or show them as text, each check now reads in the same words as on the card, like "File exists", instead of "file_exists" (#2583)
- As soon as a letter shows as read, you can add the next one, instead of sometimes being told that another letter is still being read (#2587)
- On a phone, the "Running now" list opens fully on screen, so each bot's face and name are no longer cut off (#2595)
- A long answer you type to a bot's question, in the chat or from Telegram, now reaches the bot whole instead of only its first 2,000 characters (#2600)
- When a bot's Ollama model can't use tools, the reply now says to pick a model that supports them, not only the raw error (#2602)
- A half-typed message and its files stay in the chat you typed them in, instead of following you to the next bot or getting lost when you open another page (#2606)
- In Japanese, Chinese and Korean, the Enter that confirms a word no longer sends your half-typed message, in the chat or to a guest (#2612)
- A very long email answer to a bot's question no longer keeps the bot from carrying on: it gets the first part, with a line that says the rest was cut (#2617)
- A long answer typed or pasted into a bot's question stays whole in the box, and over 2,000 characters the card shows the count and holds Send instead of cutting it without a word (#2621)
- In Japanese, Chinese and Korean, the Enter that confirms a word no longer picks a search result, adds a half-typed tag or name, or sends a login (#2625)
- A message with an @name that no bot or team has, like `npm i @types/node`, is now answered instead of refused (#2623)
- When kwant can't save an API key, the Ollama address or a usage limit, for example because the disk is full, Settings now says so instead of showing it as saved (#2627)
- A long answer you send from Telegram or email now shows whole on the question card, folded with Show all, instead of stopping after 2,000 characters. Answers cut before this update stay cut (#2635)
- A bot on Claude or Codex now still answers on Linux when the chat has grown very long, instead of failing to start. With "Protect your keys from tricked Claude bots" on, Stop also ends that reply's own process when the bot has another reply running (#2637)
- Copy in chats, on result cards and in Pip now works when you open kwant at a plain `http://` address, such as your server's IP, instead of saying "Couldn't copy" (#2639)

## [Mac 0.12.34] - 2026-12-22

kwant 0.12.34: smaller changes and fixes.

### Changed
- In a browser, the app no longer downloads the Move space dialog in the background, and the Dev desk Map is fetched in the background only when Dev mode may be on; hovering or focusing the Map tab still fetches it (#2516)

### Fixed
- When the browser is full, a job's live view now says so in one plain line instead of the bots' "kept retrying this step" text (#2508)
- The tool directory's background sync stops after five empty pages in a row instead of asking a misbehaving registry for up to 5,000 empty pages (#2512)
- On a phone, a Pros or Cons cell that says "None.", "N/A." or "n/a." no longer gets a red or green mark, the same as "None" without the full stop (#2515)

## [Mac 0.12.33] - 2026-12-22

kwant 0.12.33: smaller changes and fixes.

### Fixed
- Asking a bot to "commit the changes and open the PR" now opens the PR and shows its link, instead of only pushing (#2494)
- A bot kept to `localhost` can open its own app in the browser, and a `localhost` entry in blocked sites matches again (#2496)
- After a Dev repo is re-keyed, Redraw refreshes its repo copies again, and its map no longer offers to add a repo it already copied (#2498)
- On the Goals strip, "That goal was deleted.", "That goal was already deleted." and "is already being fixed" now show in a neutral colour instead of success green, since you didn't do them (#2503)
- The Inbox's "Needs you" heading is no longer amber when nothing needs you (#2504)

## [Mac 0.12.32] - 2026-12-21

kwant 0.12.32: smaller changes and fixes.

### Changed
- Ctrl K then Enter on an empty search box now goes to the chat you had open before, not the one you are already in (#2485)

## [Mac 0.12.31] - 2026-12-21

kwant 0.12.31: smaller changes and fixes.

### Fixed
- A task that is working again or verified no longer says "What went wrong" over its old failure: the box now says "Last failure", and a verified task's failure badge is muted (#2468)
- When a linked folder was too big to read in full, the Map tab now says so in one line under that folder, with the reason (#2470)

## [Mac 0.12.30] - 2026-12-21

kwant 0.12.30: smaller changes and fixes.

### Fixed
- When kwant can't compare a push with where it branched off its base branch, the pre-push check card now says in one line how it compared instead (#2463)

## [Mac 0.12.29] - 2026-12-20

kwant 0.12.29: smaller changes and fixes.

### Fixed
- When a Dev repo is renamed or re-keyed, the folders linked to it now move with it, so its project map keeps their parts instead of losing them (#2456)
- When kwant's push for a bot fails (turned down, no write access or GitHub unreachable), your Push anyway is kept for the bot's retry and the card no longer says Pushed (#2458)
- On a Mac, a private GitHub repo's pre-push check now fetches with the bot's GitHub connection, so the card lists only what the push changes instead of every file (#2461)

## [Mac 0.12.28] - 2026-12-20

kwant 0.12.28: smaller changes and fixes.

### Changed
- While a bot works, its card now counts "10 calls" instead of "Steps 10", and counts only real tool calls, so it no longer reads like the plan's "Step 4 of 7"; before the first call it says "Details". On a phone the Work button in the chat header now shows the word "Work" under its icon, like Edit and Browser beside it (#2445)
- The lead's check of a finished hand-off now shows on its result card as Passed or Sent back, with a short note, instead of as a second message in the chat. A send-back still adds one short line to the chat (#2440)

### Fixed
- Saving the project map now says when a linked folder was too big to read in full: the reply to the bot that draws the map names the folder and why (listing ran out of time, or it has more files than kwant lists), and the stored map records it (#2426)
- Done items you already opened stay read after you reload the page: kwant now remembers in this browser, for 7 days, when you last opened each bot's chat (#2428)
- An app's file tool can no longer change code while a plan waits for your OK just by naming its file filePath, target_file, relative_path or oldPath: kwant now reads the file argument whatever its spelling, and planning documents stay writable (#2431)
- The "secret leaving" Needs-you card no longer shows the key in its evidence when the key sits inside a long template value that closes on the same line, such as `{{ default "…" .Values.token }}` or `${{ … }}`: the whole value is hidden and the text after it stays readable. Which calls raise a card doesn't change (#2432)
- A one-line command step no longer repeats its command under a "Show command" button when the call's Input already shows it, so with Show more detail on the command appears once instead of twice. A step with no recorded call keeps its button (#2435)
- The Move to my own server dialog now accepts the start-up lines your server printed when they are pasted together, the listening address and the 🔒 sign-in link: kwant uses the first link that carries a sign-in code. A link that still says `<this-host>` needs your server's address put in first, as the server's own output says (#2437)
- A tags, base or mode value that holds only a word like "published" or "self-publishing" no longer gets the "This pushes code" card, so tagging a note Published in Notion or Airtable goes ahead without asking. A version tag such as `v1.2` and the plain words release, merge and deploy still ask (#2443)
- The card about a secret leaving no longer shows up for a README example with a JSON header like `{"Authorization": "Bearer <token>"}`: a placeholder after Bearer, Basic, Digest or Token is now read as a placeholder. A real key after the word still raises the card, even inside brackets, and stays out of its evidence (#2447)
- When a lead checks several finished hand-offs at once and sends one back, its chat line now names each card it sent back, with the reason, so it can't read as if everything passed. After a results turn that failed or came back empty, the lead's check now keeps its whole chat line instead of going silent (#2444)
- A hand-off card now shows the lead's check after the live connection drops and comes back, for example a phone that fell asleep, without a reload, when the hand-off ended in the last 10 minutes (#2446)
- Alerts from your other spaces, and the live picture on a bot's sandbox page, keep coming after kwant restarts behind a proxy, without a reload. Before, the browser gave up for good after the proxy answered with an error, and they stayed silent until you reloaded the page (#2450)
- A bot fixing a broken goal is no longer told about an older incident's failed attempt. If the first look at this break failed, the next attempt now hears why (#2454)

## [Mac 0.12.27] - 2026-12-20

kwant 0.12.27: a Work tab that shows the bot's plan as it works.

### Added
- A Work tab, first in the Panel and a full-height sheet on the phone, shows the bot's own plan: what is done, what it is doing now and what comes next, "Step N of M", and an honest line when the bot wrote no plan (#2411)
- While a bot works through a plan, the strip above the composer says which step it is on and what comes next ("Step 4 of 7 | Next: run the checkout tests") with a See plan button, and a reply that had a plan says how many steps were planned (#2409)
- A bot's own plan now travels with its activity: Claude's to-do list and Codex's plan reach the chat live, stay after a reload and keep their ticks across turns, titles only and masked like steps; Codex plan updates no longer arrive empty (#2410)
- Claude bots that keep a task list (TaskCreate, TaskUpdate, TaskList) now show that plan too, the same way as TodoWrite and Codex, titles only and masked; a helper's own list never replaces the bot's (#2412)

### Changed
- While a bot works, its name shows once: the reply header says who, and the working scene and the "Sent to" line say what ("Getting started", "Sent to the team lead"). Screen readers still hear the name (#2414)

### Fixed
- When a bot asks whether to let a push kwant held go through and you say yes, the push now goes ahead for that commit, as Push anyway does (a rebased or squashed commit is still checked again); a new test that only skips when a tool is missing or on another platform no longer blocks a push (#2402)
- The watchdog no longer flags a lower-case path, URL or email written in a placeholder after a credential name as a secret leaving (#2416)
- Search (Ctrl K) now finds a channel whose name starts with team- when no team owns it, as the sidebar lists it; a team's own chat still shows only under Bots & teams (#2419)
- The pre-push check now notices push words in other forms in a command's arguments, such as `heroku releases` or text saying a branch was pushed, merged or tagged, and asks before it runs, as `heroku release` already did (#2421)

## [Mac 0.12.26] - 2026-12-19

kwant 0.12.26: smaller changes and fixes.

### Fixed
- The watchdog now spots a real key written inside a placeholder when it is a UUID or has `/`, `+` or `=` in it (#2396)
- A check result card's Passed/Failed chip is now the same height as the other chips in results (#2398)
- While a plan waits for approval, an app tool that takes a command or runs code now follows the same rules as Bash, whatever its name; tools that take a `command` action, such as Notion's page update, also wait until the plan is approved (#2393)
- A bot waiting on you now looks it everywhere: its face and ring match the Needs you list, and on a team's home its card says "Waiting for you" and the top line counts it as needing you. In Dev mode, a bot fixing its own held push isn't shown as waiting for you (#2400)
- In the usage trend, a day with AI use but no reported cost now has its own brighter line that lights up when you point at it, instead of looking like a day without AI use (#2403)
- Bots writing their own reminder wording for a gathering are now told they can use `{price}`, which stays empty when there's no price (#2406)
- Asking a team to push or merge everything no longer starts a new piece of work or asks you what to plan; the lead just lands it, or says there's nothing left to push (#2397)
- In This week on the Mission board, values line up across the row when a label wraps to two lines (#2407)

## [Mac 0.12.25] - 2026-12-19

kwant 0.12.25: smaller changes and fixes.

### Fixed
- Two check fields with similar names no longer show the same label in a draft goal. (#2389)
- `ansible-playbook` with flags before the playbook file (`-i prod deploy.yml`) now asks like any other deploy (#2381)
- Suggest a team tries the space's next account when the first can't run without tools, instead of failing (#2383)
- Pasting the whole line `kwnt signin-link` prints, not just the link, now works when moving to your own server (#2384)
- On Windows, closing kwant by force no longer leaves an engine check (such as `claude --version`) running (#2386)
- A goal's timeline now shows the bot's report under a "the fix didn't work" line (#2390)

## [Mac 0.12.24] - 2026-12-19

kwant 0.12.24: smaller changes and fixes.

### Fixed
- A goal a bot proposes with an unusual check field no longer stops its draft from opening (#2375)
- Bots see the 500-character limit for saved notes up front, so they no longer retry rewrites that are too long; a note that is still too long is refused with its length and a hint to save the rest as a second note (#2376)
- kwant's local Chrome gets 45 seconds, not 20, to open its debugging port on a cold start, so a slow first launch (several bots' browsers starting at once, or a slower disk) no longer fails as "did not open its debugging port in time" (#2377)
- When a bot's browser runs in its own container (kwant in Docker), a localhost address the bot opens now reaches the app it started in its workspace, and the bot is told the address it really opened; if nothing answers there, it hears which port to start instead of "check the address" (#2378)
- The watchdog no longer flags `Bearer <token>` in escaped text or a plain number such as `token = 40 ms` as a key (#2380)

## [Mac 0.12.23] - 2026-12-18

kwant 0.12.23: smaller changes and fixes.

### Changed
- kwant's encryption libraries (the RustCrypto set: AES, SHA-2, Argon2 and the rest) are updated to their latest versions (#2301)

### Fixed
- When you've pressed Always allow on merging for a bot or a team, a coding step now merges its pull request itself once the tests and checks pass, instead of waiting for you; a standing rule such as "always merge your code" no longer opens a new change; and when a change closes, kwant stops reminding you about what its steps were waiting on (#2368)
- Bots can now fetch from GitHub with your connected account, so they start new branches from the latest main instead of asking you to add a token (#2369)
- The browser pane's header chip no longer draws the saved mode as in use when it can't run: VM without Docker now shows neutral, with "VM needs Docker on this computer. Install it, or use Local." (#1799, #2371)

## [Mac 0.12.22] - 2026-12-18

kwant 0.12.22: smaller changes and fixes.

### Changed
- The server's Docker images now use Debian 13, Node 26 LTS and Python 3.15 (#2298)
- kwant now closes database connections it hasn't used for 10 seconds, and every database connection writes with SQLite's `synchronous = NORMAL`: an app crash still loses nothing, and a power cut or OS crash can lose only the last few changes, never corrupt the database (#2347)
- Pocket apps' background check every 5 s now reads the database on one connection instead of one per read, and the Ollama check every 15 s does the same, so database connections left unused can close while kwant is idle (#2356)

### Fixed
- When a Framework change is set to stop before the build, bots on Codex, grok and API engines now also stay on planning documents until you approve the plan, as Claude bots already did, even with their own tools off, instead of writing or committing code early; other engines wait for your approval (#2324)
- A bot's question about a blocked push now closes once you settle that push's card (Push anyway, Run the checks again, or a later clear check of the same branch), so kwant no longer reminds you about it (#2364)

## [Mac 0.12.21] - 2026-12-18

kwant 0.12.21: smaller changes and fixes.

### Added
- A hosted kwant runs every bot on its own "kwant AI" account, keeps the cost the gateway reports for each call, and keeps each call under its size limit by compacting long conversations and tool results first; when this month's AI is used up, a message is still too long or the AI is unavailable, it shows a plain sentence instead of an error (#2200, #2202)
- Each bot has a Browser switch under More options: with it off, the bot gets no browser tools and no browser section in its prompt, so each of its messages costs about 2,000 fewer tokens, and a browser call it still makes is refused (#2302)
- When kwant loses its live connection, a quiet "Offline · reconnecting…" line shows after a few seconds, Send waits and keeps your text, and "Back online" shows once it reconnects; a bot's Working clock also keeps counting from the start of its turn after you refresh the page (#2321)
- Search (Ctrl K) now finds your bots, teams, channels and pages such as Settings, Routines and the Mission board, shown above the chat results; with the box empty it lists the chats you opened last, and Enter opens the first hit (#2328)

### Changed
- kwant's libraries, build tools and pinned Rust toolchain are updated to their newest compatible versions (#2297)
- A tool call's time now reads the same in a reply's Details, its tool list and the Tools panel ("8.4 s", "1 m 15 s"), instead of "8.4s" in Details and "75.0 s" in the panel (#2334)
- kwant uses less memory at idle: the connections for push notifications, Find a tool, Composio, MCP sign-in, Bitwarden and agents in a VM are set up the first time they are needed, not at start (#2342)
- A reply's finished "Worked" time now reads like its tool times ("Worked 1 m 25 s", not "1:25"), and screen readers say these times in minutes and seconds ("1 minute 25 seconds") instead of "1 m 25 s" (#2358)

### Fixed
- The Computer card in Settings never shows a mode you can't use as selected; when VM needs Docker it says so in one plain line with the install command to copy, and a bot's browser call no longer says Docker needs installing when Docker is running but one of its commands failed (#1799, #2304)
- Settings, Search, New bot and the other panels that load when you first open them open right away again, instead of about 0.2 s late (#2322)
- The watchdog no longer flags placeholders such as `<your token>` as keys, and doesn't repeat the same alert (#2315)
- When Push anyway can't push a bot's commit, for example because GitHub already has newer commits on that branch, the card now says why in plain words and the bot is told to rebase or push to a new branch instead of running the same push again; a push of the same commit from another checkout of the same repo now uses your Push anyway too (#2333)
- Removing a watched repo in Dev mode now also removes its project map, and a repo moved to GitHub Enterprise keeps its map (#2337)
- "New" stickers tell the truth: a fresh install shows none, and later at most one shows, the newest, on the sidebar or tab it points to. The sticker next to "For example" / "Try asking" is gone, and Pip's phone welcome says where Pip really is (#2336)
- Telegram approval requests no longer show kwant's internal tool server name (#2340)
- A reply's "Used N tools" time is now how long the tools took, not the sum of calls that ran at the same time (#2344)
- A guest or Telegram customer now gets the reply when you allow or retry their bot's tool call after the request timed out (#2355)

## [Mac 0.12.20] - 2026-12-17

kwant 0.12.20: smaller changes and fixes.

### Fixed
- kwant's pre-push check now refuses a bot's `git -C` with `..` and an absolute `cd` with `..`: through a symlink, either could run git in another repo while it looked like a push from the bot's own folder (#2310)
- The browser no longer tells a bot it's full while it still has room: kwant now checks how much the browser really runs before refusing a page, and closes a team's long-idle page to make room when it's truly full, so routines that use the browser stop failing on it (#2294)
- Bots now also wait out Claude's other usage limits, such as a model's own limit, a spend limit, a shared team budget or running out of usage credits, and carry on at the reset time Claude gives, or after an hour when it gives none, instead of posting the message as their answer (#2318)
- The status bar under a bot's chat now says what its sidebar row and chat header say: "Waiting for you" when the bot waits on you and "Working" when it works in another chat, instead of "Standing by" (#2327)
- A push from a shallow clone, a folder without the base branch or an orphan branch is now checked instead of failing with a no-shared-history error: kwant fetches the base itself, and a push it still can't check waits for you, says plainly why and never promises a re-run (#2329)
- When the browser really is full, kwant keeps closing pages and retrying a step on its own for a few minutes before giving up, and never tells a job to close a page or say "continue" itself (#2294)

## [Mac 0.12.19] - 2026-12-17

kwant 0.12.19: smaller changes and fixes.

### Added
- A team's Framework now carries on by itself after each step: it loops review and fix until the review is clean, gives a step that sits idle a nudge, and shows a change that stays stuck as Stuck in Needs attention; on a Framework set to never stop, bots decide and go on instead of waiting for you (#2287)

### Changed
- Always allow on a card in a team chat now covers every bot in that team, also bots added later, so you answer it once per team instead of once per bot (#2290)
- Tool lists in a reply now show how long the tools took and how many failed or were denied, and each tool's input and result has a copy button (#2295)
- kwant's app now runs on React 19.3, the latest React (#2313)
- Documented the offline MCP echo server's JSON-RPC flow, test entry points and distinction from the OAuth mock server (#1754)

### Fixed
- Clicking a bot in the sidebar always opens its chat, even when it is waiting for you: what it waits on is one click away above the message box, and a bot with a result to review says "To review" instead of "Waiting for you" (#2288)
- A bot's chat header now says the same as its row in the sidebar, so a bot waiting for you no longer says "Standing by" at the top of its chat, and a bot whose work just finished shows "Finished" with Open in its chat (#2299)
- Bots can push with a full path to their own folder or after a short wait: kwant waits for its pre-push check instead of telling them to try again, and Push anyway on a bot's git push now pushes that commit right away (#2292)
- When Claude says you've hit your 5-hour limit (or another usage window), bots now wait and carry on at the reset time instead of posting that message as their answer or failing a hand-off (#2312)
- The Docker image now includes python3, so bots' quick scripts no longer fail with "python3: command not found" (#2316)

## [Mac 0.12.18] - 2026-12-16

kwant 0.12.18: smaller changes and fixes.

### Added
- Plugins & MCPs has its own page, one click from the bottom of the sidebar (on a phone, in More). Connect apps, MCP servers and Telegram there, see which bots use each one and fix what needs you. Settings › Apps & accounts keeps your AI accounts and dictation. (#2215)

### Changed
- On a computer, Pip is its own face in the rail, where the "?" was, and a small dot shows when it is working, needs you or is done; it opens Pip's panel. The Pip card at the bottom of the sidebar is gone. Phones are unchanged (#2282)

### Fixed
- In Needs you, the same watchdog alert for the same bot shows as one card that says how many times it happened, and Dismiss clears them all at once (#2283)

## [Mac 0.12.17] - 2026-12-16

kwant 0.12.17: smaller changes and fixes.

### Added
- On kwant Cloud, the app no longer asks you to set up AI: Settings › All spaces shows a "kwant AI" page that explains how the included AI works, each bot's Engine reads "kwant AI · Automatic", first run goes straight to Pip's first answer, and server settings (Docker host, updates, model server, API keys, moving a space) say "Managed by kwant Cloud" or are left out. Your own kwant is unchanged. (#2194)
- While a reply runs on desktop, the bar at the bottom shows how close the bot is to its nearest limit next to the cost, like "≈ $0.42 · 80% of this month", from 50% and in the warning colour from 80%. Hover it, focus it or open the bar to see what was spent of the limit and when it starts over (#2274)

### Changed
- Dollar limits now count bots on an API key, at list price. If you set a daily or monthly dollar limit, those bots now pause when they reach it. (#2228)

### Fixed
- Undo on a bot's edit of another bot puts back only what that edit changed; instructions, memory, model or tools you changed since then stay (#2248)
- When your bots fail to load, Settings › Bots and the Connect-app sheet say so instead of "No bots yet" (#2238)
- In an Arabic or Hebrew list, the bullets and numbers now sit on the right, next to the text (#2242)
- With "Show more detail" on, a reply's steps open with each tool call's input and result already showing (#2233)
- In a team chat on a phone, the Answers chip shows just who leads ("Answers: Otto leads") instead of cutting off both names (#2234)
- When a team lead hands work on with an @mention after you answer its question, or while it keeps going by itself, the notification says who got the task instead of "replied" (#2251)
- A guest can no longer join a pocket as a second copy of a name, or slip out of an app's keep-apart pair, by adding an invisible character; a name made only of blank-looking characters is refused like an empty one (#2258)
- kwant's own web fetches (outcome checks, the fetch tool, quiz source checks, the sandbox browser) now treat multicast, reserved and a few more local address ranges as not public (#2254)
- The live steps list you opened stays open when words start and when the reply lands, and keyboard focus stays on it (#2257)
- A queue's title, line and host name, a host's pause and close text and a guest's name now refuse every invisible character, not just the common ones; emoji like ❤️ still work (#2263)
- On desktop, pressing Esc in the Skills popover puts keyboard focus back on the Skills chip, and Tab stays inside the popover while it is open (#2265)
- A folder a task contract must not change now covers the files inside it even when it is written without a trailing slash (src/screen as well as src/screen/), so changes there are flagged instead of shown as met; a file like src/screenshot.rs still isn't covered (#2267)
- Moving or exporting a space no longer copies the fingerprint of a routine's webhook secret; a moved routine still needs a new webhook, as before (#2271)
- kwant now catches a bot that says it muted, raised, lowered, activated or toggled something in your home when no Home Assistant step did it, the same way it already catches a false lock or unlock (#2269)
- On a phone, the Skills and Model chips under the message box are now the same height as the Answers and Steps chips beside them, and still easy to tap (#2273)
- On the Mission board, the buttons on a card (Review, Dismiss, Try again, and Send back and Cancel in the Send back form) now leave a small gap between their keyboard focus ring and the button, so you can see which one is focused (#2276)

## [Mac 0.12.16] - 2026-12-16

kwant 0.12.16: smaller changes and fixes.

### Added
- Hosted mode for kwant Cloud: a kwant started with `KWNT_HOSTED=1` refuses to add AI accounts or keys, sign engines in or out, switch engines, change a bot's engine, model or account, or change the server's own settings, answering 403 `hosted_locked`, and `GET /api/hosted` tells whether it's on. Nothing changes on a kwant you run yourself, where it stays off (#2179)

### Fixed
- An archived channel is now quiet. When you delete a team, its chat moves to a closed Archived list in the sidebar and opens read-only: its routines pause, and no bot, routine or reminder posts or starts anything there. Restore brings the chat back with the routines the archive paused. Chats archived before this update go quiet too (#2187, #2188)
- In a bot's chat, a message from another bot shows that bot's avatar and colour, and a message avatar's working ring is no longer cut off at the top and left (#2189)
- Mission Board: action buttons such as Approve mission, Retry now and Restore show a keyboard focus ring you can see, with a gap from the fill (#2199)
- The bar at the bottom of a chat now names the AI your bot is set to. After you switched a bot from Grok to Claude it still said Grok until the next reply; now it changes as you pick, and the last reply's AI shows only where it says "last reply" (#2207)
- A model now has one name in a bot's Settings, on the model button under the message box and in the bar at the bottom of a chat ("Claude Opus 5.5"), while it runs and at rest, without first opening the model list (#2211)
- A reply's Details now names its model the same way as the model button and the bar at the bottom of a chat, for example "Ran on Claude Opus 5.5, on this machine" (#2217)
- `GET /api/ready` no longer reports a copy started with `KWNT_SCHEDULER=off` as not ready: its `scheduler` check passes and says `"off": true` instead of failing with "the scheduler is not running" (#2222)
- In the Inbox's Done list, a failed hand-off marked Worked later now sorts by when the later try finished, not by when it first failed (#2224)
- In a chat reply, a sequence diagram's text is now the same size as the rest of the reply, and a note's text stays inside its box (#2221)
- Push notifications that ask for your approval, and notes in the chat, no longer show kwant's internal name "(kwnt_tools)" after one of kwant's own tools (#2230)

## [Mac 0.12.15] - 2026-12-15

kwant 0.12.15: bots that clear their own held pushes, Always allow for production steps in Dev mode and a Notes switch to turn a bot's notes off.

### Added
- A bot's notes can be turned off with the new Notes switch on the bot form, under More options, right after Short prompt. An off bot gets no note tools, sees none of its notes and is not asked to save any, on every engine; facts accepted for its team or space still show. Nothing is deleted, and turning Notes back on shows them again. It is on by default, and also works through the API (`memory_mode`) and moves with the bot in exports, imports and space moves (#2171, #2174)
- When a bot's Notes are off, its Memory tab says so: the bot can't see or add to these notes, and you can still edit them. The tab then leaves out the nightly tidy, Tidy now and "Keep this always?" (#2176)
- A readiness check for health checks and uptime monitors: `GET /api/ready` answers 200 only when the database takes writes, the scheduler is running, saved passwords open and, when `KWNT_EXPECT_VERSION` is set, the version matches it (the bare version, such as `0.12.15`). Otherwise it answers 503 naming what failed. Like `/api/health`, which is unchanged, it needs no login (#2169)
- `kwnt snapshot --out <file>` writes everything kwant keeps into one file while it runs, and `kwnt restore <file>` puts it back into an empty folder. The file isn't encrypted and holds your saved passwords and keys, so keep it private. `KWNT_SCHEDULER=off` starts a restored copy that does nothing by itself, so you can look at it next to the original (#2185)

### Changed
- When a pre-push check holds a bot's push, the bot now clears it by itself: kwant gives it the findings, it fixes them or answers one that doesn't apply in its commit message for another bot to judge, and pushes again, up to 5 checks. The check card shows which check the bot is on and its answers, and no longer asks you to have the bot try again or to run the checks again. Push anyway… stays as a quiet option, and Needs you shows only once the bots stop trying (#2154, #2156)
- In Dev mode, a production step no longer waits for a backup. Every card that suggests one also offers Allow without a backup, behind one confirm, and Always allow lets one bot take one kind of production step in one space without asking again, until you take it back in the bot's settings. Payments still always ask. A `rm -rf *` right after a `cd` into /tmp, or into a folder the same command just made, no longer asks (#2150)

### Fixed
- In Dev mode, a bot's `git push` to GitHub now goes with the GitHub account connected in Apps & accounts, after its one pre-push card, so bots no longer ask you to add a token to git on the server or push file by file. A server whose own git already has a GitHub login pushes as before (#2153)
- In a space that moved off this computer, a bot's or channel's start page no longer shows starter cards that did nothing when you clicked them (#2167)
- Screen readers now say that a deleted bot's message box belongs to a bot that was deleted, instead of offering to message it. On phones, the note in a space that moved to another computer now wraps to two lines instead of cutting off after one (#2173)

## [Mac 0.12.14] - 2026-12-15

kwant 0.12.14: a light rail and Places picker in the light theme.

### Added
- Dev mode's pre-push card has an optional Code structure tile: it lists only the structure problems a push adds (a new import cycle, a dependency loop between folders, a new hub, a new big file or a function that got harder to follow), each with a fix in plain words, and never holds the push. It covers JS/TS, Python and Java, using Archify's Code Analysis (MIT), fetched once from a pinned, checksummed copy (#2107)

### Changed
- In the light theme, the left rail and the Mac app's Places picker are now light, to match the rest of the window. The dark theme is unchanged (#2130)

### Fixed
- Deleting a bot now ends its pocket apps, so an app whose bot is gone no longer shows under Running now. Apps left behind by bots deleted earlier end on their own (#2129)
- Choose bots on an added tool server, such as GitHub, now opens a list where you tick the bots that can use it, in Apps & accounts and in Find a tool. Before, it only scrolled the page (#2149)
- The pre-push check no longer calls a package such as `@types/react` "one letter off" a popular name like preact, so it no longer holds a bot's push for that. Real look-alike names still get flagged (#2151)

## [Mac 0.12.13] - 2026-12-14

kwant 0.12.13: a new look for the sidebar, panes rounded at every corner and a short prompt for small models.

### Added
- Short prompt for a bot: turn it on under More options and kwant sends only the bot's own instructions, notes and teammates plus kwant's safety rules, so small and local models answer faster. It is off by default, and it never changes what a bot may do (#2106, #2103)

### Changed
- A new look for the sidebar: it reads Pinned, Channels and Bots, with counts on the right for open missions, active routines, unread channel messages and team size. Hide sidebar sits next to the space's settings, and kwant remembers it (#2080)
- The page you're on shows as a raised row in the sidebar, and the Panel tabs, Mission board's view switches and the Needs you tabs show the chosen one raised in a sunken bar; on a phone the tab bar's tabs are raised too (#2082)
- Routines is a page of its own: open it from the sidebar or Settings › Routines. Type what a routine should do in its add row, like "every Monday at 9 sum up the week", and press Enter to start a new routine with those words (#2085)
- Routines, Mission board, Dev desk, Idea jar and Needs you open under a large title with one line on what the page is for, and their contents start on one left edge (#2094)

### Fixed
- The sidebar, the chat and the Panel are rounded at all four corners again, with Dev mode on or off; in Dev mode the blueprint grid stays inside the chat (#2099)
- A webhook call to a routine in a space that moved to another server is now refused like one in an archived space, instead of recording a run that can't start, and the bot mailbox no longer reads mail for that space's routines (#2111)
- A long code line's right-edge fade no longer covers the horizontal scrollbar when scroll bars are always shown, so the scrollbar stays solid to its end (#2113)
- The fresh-eyes review and other checks that must run with tools off now run on another engine you're signed in to, instead of stopping with "its engine can't review with tools off" (#2102)

## [Mac 0.12.12] - 2026-12-14

kwant 0.12.12: spaces that keep running on your own server while your Mac is off and a slimmer space rail.

### Added
- Move a space to your own kwant server from the space menu, so its bots and routines keep working while your Mac is off (#1728)

### Changed
- The space rail is now a slim floating capsule: each space keeps its own icon, the current one is lifted with a ring, a small count shows when a space needs you, and Help and Settings sit together at the bottom. Help in the rail opens the guide for the view you're on (#2079)
- A refused memory tidy Undo names the note it is about: the 409 now carries `note_id` next to the same reason (#2093)

### Fixed
- A formula on its own line can now be reached with Tab and is read out as "Formula", like code blocks, with a visible focus ring (#2087)
- When a teammate picks a task back up after your late answer and the AI provider fails, the chat now says the task couldn't be finished instead of posting the raw error as the result (#2091)
- A bot's reply in its direct chat or a channel's main chat no longer clears a failed run of a routine that posts in one of its threads from Away; that run clears when the bot replies in the thread itself (#2088)
- Open in Telegram on a pocket app's share sheet now opens the app in Telegram directly, and Send in Telegram drafts the invite with the sentence first and the link last (#2096)

## [Mac 0.12.11] - 2026-12-14

kwant 0.12.11: smaller changes and fixes.

### Added
- Send in WhatsApp in the Share sheet and on the trip, Secret Santa and Gather cards: one tap opens WhatsApp's chat picker with the invite and the from-anywhere link. Shown only when the pocket has a from-anywhere https address. The Quiz, Front desk and booking desk cards now say "this computer" instead of "this Mac" on Linux, Windows or a server (#2026)
- Each channel now reports how many bot replies the person hasn't read yet, and the Mission board reports how many missions are still open, so the sidebar can show real counts (#2064)
- Routines can be drafted from one sentence: the server turns "every weekday at 9 check my inbox" into a routine's name, instructions and schedule on the person's clock, without saving anything until the person adds it (#2076)

### Changed
- The desktop app now floats its rail, sidebar, main view and Panel as rounded sheets on a soft canvas, and the status bar sits at the bottom of the main view on every page (#2068)
- From 768 to 1279 px wide the sidebar folds away to make room: opening the Panel at 1024 to 1279 keeps it beside the chat instead of squeezing it, and under 1024 the Panel floats over the chat as a sheet. Show sidebar, the first button in the header, opens the sidebar as a drawer (#2069).

### Fixed
- Find a tool no longer shows the wrong MCP server when its saved copy of the registry gets overwritten on disk by another entry's data; it searches the registry directly and rebuilds the copy on its next sync (#2033)
- A Ready quiz with no box yet no longer offers Big screen or Stop, which could not work yet (#2053)
- Copying code from a long message no longer unfolds the whole message (#2059)
- A guest whose name looks like HTML can make a Secret Santa again; it just shows no host name (#2051)
- A failed routine that posts in a thread now clears from the Inbox once its bot replies in that thread (#2058)
- A moved space keeps your approvals choice, so the one-time approvals tip doesn't come back (#2067)
- The watchdog no longer flags a message as steered just because the bot read its own notes or tasks first (#2071)
- A long line in a code block now shows a fade at the right edge, like wide tables do (#2073)
- A linked copy whose name holds `.part-` is no longer mistaken for a half copy after a crash, so Dev mode puts its moved-aside copy back instead of sweeping it away (#2075)

## [Mac 0.12.10] - 2026-12-13

kwant 0.12.10: smaller changes and fixes.

### Added
- Groundwork for moving a space's saved keys to your own kwant server: the server now has its own move key, and keys sent with a move are locked with it, so only that server can open them and the move file never holds them in the clear. Sign-ins and Telegram links still stay behind. The choice to send them comes in a later release (#1753)
- A bot's Memory tab shows its last overnight tidy: which notes merged, which went and which disagree, with Undo and Tidy now (#1907)

### Changed
- The chat messages and the floating composer now share one centred column on wide windows, and a reply's wide table or code block can grow to about 1100 px (#2043)

### Fixed
- Framework steps: when a bot ends a step with `Done:` (or you approve it), the next step now starts by itself instead of waiting for you to nudge the team. Its own bot starts it, or the lead hands it on; nothing starts while a card waits for you, a hand-off is still running, or after you wrote or pressed Stop (#1842)
- Trip split, Gather, Secret Santa, queue and front desk cards now carry the "Open in Telegram" link, like bot-made pocket apps, and the bot's reply names the same link (#2025)
- The trip, Secret Santa and Gather cards show Send in Telegram when the box has a lasting https address, a short reason when the card is Wi-Fi only, and say "this computer" instead of "this Mac" on boxes that aren't Macs. The trip and Gather guest pages show the pocket's name in the browser tab and in Telegram, not "Join the quiz" (#2024)
- The Mission Board's "This week" labels wrap to two lines instead of cutting off when the AutoFix tile is shown (#2023)
- A pocket app link pasted into WhatsApp, Telegram or iMessage now shows the app's own title, a line about it and a picture, instead of "Join the quiz" for every app. Guests' names and amounts never appear in the preview (#2027)
- Two kwnts on one data folder no longer wipe each other's MCP directory rows (#2028)
- When the person does a delegated step after the delegation ended, the lead bot is told the teammate got the person's reply, not "an answer to its question" (#2021)
- A space move cut off by a restart no longer leaves its upload file on your server (#2039)
- A ready quiz that hasn't been opened yet says its Wi-Fi address shows "when you open the quiz", instead of "as soon as it does" (#2035)
- A wrong xAI key is now refused when you add it, instead of being saved as not checked (#2040)
- Messages and bot guides now point to Settings › This space › Apps & accounts, the page's real name (#2047)
- Landed cards now ask the next bot when one can't write the summary, and never show an engine's raw error (#2049)
- A code edit could slip through before the plan was approved, if it came before the turn's permission session was set up: the plan lock is now held first (#2005)

## [Mac 0.12.9] - 2026-12-13

kwant 0.12.9: a status bar on the desktop and a model picker with prices.

### Added
- A status bar along the bottom of the desktop window: the bot, its model, what it's doing, and while it replies its tools, speed, tokens, how full its context is, the cost and the running time. Click it or press Enter for the details; Esc closes them, and each device remembers which you like. Engines that don't report numbers (Codex CLI, Grok CLI) show the model, what the bot is doing and the time. "Update available" now sits at the right of the bar instead of across the top of the window (#1608)
- Chat with a bot: Skills and Model chips sit under the message box. The model picker has search, All, Cloud and Local, and Price, Context and Speed columns from the server's model catalog (blank, never guessed, when the server has none), with Auto first. The Skills sheet keeps favourites, and / jumps to its search (#1655)
- Groundwork for moving a space to your own kwant server: the Mac app can sign in to the server, pause a space here and move it there, checking the counts on the server. The button comes in a later release (#1727)

### Changed
- A team's lead plans on the deepest model and its teammates do the planned parts on smaller ones, with the effort the lead names for each (a planned part with no name runs on the balanced model; a model you pinned on a bot still wins). Accounts with a Claude, OpenAI, xAI or OpenRouter key now get the effort kwant picks, not only a longer or shorter reply. Without a Claude key for the analyzer, a lead plans every message of more than 12 words that isn't a question, so team chats on API accounts can cost more than before. Your own Ollama models can be named per effort in OLLAMA_MODEL_FAST and OLLAMA_MODEL_DEEP (#1637)
- Hard work, greetings and go-aheads are recognized in Italian and German too, and a message of 30 words no longer counts as hard work for its length alone (from 120 words it still does) (#1968)
- A bot that goes round in circles is stopped: on an API account or your own model server, a bot whose last 3 steps brought nothing new is told to try another way, and after 6 it says what it did and what is missing, and its reply says it was stopped (#1630)
- Results that are only for your information (nothing to decide: no required checks, nothing held, not sent back, not high risk, no pull request) leave Needs you 24 hours after they finish and move to Done for 7 days. While still in Needs you their row says "For your information · moves to Done at …", and in Done it reads "Finished · for your information". Nothing is approved or deleted, and the task's state doesn't change (#1988, #1990)
- A fact waiting in Needs you says who it is for ("For your team" or "For everyone"), and the Mission Board's "False successes" tile now reads "Said done, check failed" (#2016)
- Accounts with an OpenAI, xAI or OpenRouter key now get the effort kwant picked too, as newer Claude models already did, and Claude Opus 4.5, Opus 4.6 and Sonnet 4.6 get the nearest level they take. A provider that refuses the effort gets the request again without it (#1637)
- Needs you lets go of results that only inform: a review with nothing to decide (no checks, nothing held, never sent back, risk not high), like a worked-ahead result, moves to Done a day after it finished and stops counting in the Needs you number. The task itself isn't approved or changed (#1988)
- A result that only tells you something says "For your information · moves to Done" with the time in Needs you, and reads "Finished · for your information" once it's in Done (#1990)

### Fixed
- The first screen tells the truth once, where it concerns: when kwant finds an account already signed in it says "Claude is ready" instead of a nagging "Nothing to do"; the sticky setup banner hides while the Get started card already says the same thing; without a working account, the header, composer and status line say "needs an account" instead of promising replies that can't happen yet; What's New now checks this install's own first version before showing or hiding itself, instead of guessing from one browser's storage (#1829)
- AI accounts: "This machine" shows Ready ("API key on this computer") when an API key in Settings or the environment runs its turns, even with the CLI not installed; AIs that aren't installed wait folded under "Not set up" and no longer count as "needs you". A new or changed API key is checked with its provider before it's saved: a refused key says so and nothing is saved; a key that couldn't be checked (no connection) is saved as "Not checked", never Ready, and kwant checks it again by itself. When every account gives up, the notice names the AI ("The Claude account"), no longer counts accounts you can't see, points to Settings › This space › Apps & accounts, and offers Update key (or Sign in again) before Retry; the Needs-you strip doesn't repeat it, and the "can't answer yet" card offers Send again once an account works (#1833)
- A question, or a turn that changed no files, no longer gets an automatic second reply asking for a pull request or branch link, and a reply kwant's delivery check adds now names the reply it continues and why (#1875)
- When the Dev desk can't find what it was loading, the header Refresh stays so the page is never a dead end (#2006)
- A pre-push card whose review couldn't run says a failed "Run the checks again" inside its one red block, with its one button, instead of adding a second red block under it (#2009)
- Share on a ready quiz that hasn't opened yet says the link is made when you open it, instead of "Couldn't read the link from your box." (#2011)
- Find a tool's leftover cache files (up to ~40 MB each) are removed when kwnt starts, instead of piling up after kwnt was killed or crashed (#2014)
- Signing in to one site on a shared host (`a.github.io`, `shop.vercel.app`, `netlify.app`, `pages.dev`, `herokuapp.com`, `web.app`, `firebaseapp.com`, and `co.za` addresses) no longer closes another site's sign-in step there; the "While you were away" list moves a failed hand-off that was dealt with later to Finished, as the Inbox does; and a retried board task counts as dealing with a failure only when it got to review after it (#2012)
- A code edit could slip through before the plan was approved, if it came before the turn's permission session was set up: the plan lock is now held first (#2005)
- Signing in in the browser panel now closes the bot's "sign in" ask by itself once you hand the browser back or open that page again, even if you never press Done: the card says "Closed: the sign-in page is gone in <bot>'s browser" and the bot carries on (#2007)
- Opening a front desk guest's thread no longer shows the bot's "Try asking" home above "Reply to …" while its messages load. On the Dev desk's What landed tab, a failed load no longer shows "Cards show up once there's a repo." or "Nothing new on main" under the error (#2018)

## [Mac 0.12.8] - 2026-12-13

kwant 0.12.8: a floating message box and fewer approval cards.

### Added
- Watchdog: kwant now keeps a note when a bot sends a key or password, sends right after reading text that tried to give it orders, sends 10 or more messages in 10 minutes, or spends five times its usual amount in an hour. It never blocks anything. Only you can read the notes, for now through kwant's API, and the `watchdog` setting turns it off (#1766)
- Needs you now shows what the watchdog noticed: when a bot sent a key or password, sent right after reading text that tried to give it orders, sent a burst of messages or spent far more than usual, a row says so in one plain sentence with keys hidden, and lets you open the chat, dismiss it, mute that rule for the bot or stop the bot (#1779)
- A bot with 60 or more memories tidies them overnight while it's idle: one quiet call to its own engine merges duplicates and removes finished one-offs, never touches pinned notes or yours, turns notes that disagree into a dispute for you to settle, keeps a list of every change, and lets you undo the whole tidy. Turn it off with the `memory_tidy` setting (#1772)
- Every pocket app with a join-from-anywhere address can open in Telegram: Send in Telegram in its share sheet opens Telegram's chat picker with the invite, and guests who tap it get the app inside Telegram with their name filled in, through the shared kwant bot and kwant.si/tg; nothing to set up, and Settings › Pocket apps can turn it off or use your own bot (#1941, #1947, #1942)
- A routine can start when new mail reaches its space's shared bot mailbox, optionally only when the subject contains a word you pick; the mail goes to the bot as data, never as instructions (no panel yet) (#1774)
- Doc comments for 15 server route handlers (always-allow answers, a bot's memories, conversations and hand-offs), and the routing rules written out where they run: how a bot is picked by words, and how Laya picks the model and effort (#1668, #1675)

### Changed
- Chat: the message box floats over the conversation as one frosted card, with 16 px text. With the Panel open on desktop, Hide chat (in the Panel's header) gives it the whole width while you keep typing; the newest reply peeks above the box, and each space remembers the choice. A reply's "Used N tools" list, its reasoning and its Details stay folded unless Settings › Appearance › Show more detail is on (a list with a failed or denied tool starts open) (#1642)
- Ask only when risky asks less: a card comes only for steps that act in your name toward others, cost money or can't be undone. Reading (except secret places such as SSH keys, .env files and kwant's own data), web pages and downloads, any work inside the space, project installs, git clone, fetch and pull, kwant's own tools and connected apps' look-up tools run without one. An OK covers the same step for the rest of that turn; a card nobody answers in 2 minutes lets the bot carry on and end with "Waiting for your OK", and Allow still runs it for 24 hours. "Always allow" on a site, a program or an app's tool now counts in every chat and routine with that bot, and Bot settings › Always allowed takes it back (#1712, #1707)
- An empty Mission board no longer shows a wall of zeros: until your team has a task it shows No tasks yet and one Give your team a task button, which opens your first team's chat (#1888)
- Bot, team and channel names are at most 40 characters, and the New bot, New team and New channel forms count as you type; a longer name saved before keeps working until you change it. A bot's @handle is now plain letters and digits, at most 24 characters ("Customer Success & Ops 🚀" is @CustomerSuccessOps), and its old handle still reaches it. A new bot left without a title takes it from its job's first line, or stays untitled, instead of "AI Specialist" (#1887)

### Fixed
- Dev mode: when the bot picked for a push's fresh-eyes review can't run it, kwant hands the review to the next bot in the space instead of holding the push. If no bot here can run it, the pre-push card says the check couldn't run, names the reviewers kwant tried (their reasons behind Show) and offers Run the checks again or Push anyway. It doesn't use up the bot's tries, and it no longer says the bot "is fixing them". A grok review turn switches off grok's own MCP servers first (#1828, #1822)
- Frameworks: a hand-off or a teammate's turn no longer marks steps nobody ran as skipped. A hand-off to a bot whose step comes later is held with the step that comes first, Apply is no longer marked done before its builder works on it, and the lead's `Done:` on a step it stood in for (like Spec Kit's Analyze) finishes that step instead of ending the change (#1792)
- When a bot's browser stops answering, its routine runs wait quietly: the bot's row and the routine's row say Waiting for the browser, and nothing is added to Needs you or its count. Once the browser is back, a run that didn't finish shows once as Stopped, says it stopped while the browser was down, and offers Run again (#1846)
- Frameworks: when a change stops before the build, a Claude bot in that team chat can no longer edit code or commit until you approve the plan; it may still write the Framework's own planning files (Spec Kit's `specs/`, OpenSpec's `openspec/` and the like). Bots on Codex, Grok or an API model aren't held this way yet (#1823)
- If a bot is deleted while its chat is open (say, in another tab), it leaves the lists in your other tabs at once, the chat shows one calm line saying it was deleted, and the box turns read-only with your text kept so you can copy it. Sending to it saves nothing, and kwant no longer says the bot replied unless a reply arrived. API: sending to a deleted bot's chat answers 404 with code `bot_removed`, and deleting or changing a bot sends `bot_removed` or `bot_updated` to that space's tabs (#1859)
- When several bots work in one chat, each now gets its own row with what it's on, a timer and its own Stop, instead of one working card for all of them, and the composer offers Stop all. A guess a draft marks [check] shows as a small Guess chip (#1877)
- A reply with no words no longer shows as an empty bubble: the chat says the model returned an empty reply and offers Retry. At low effort an API reply is no longer cut off at 512 tokens (now up to 4,096), and the Stopped line no longer offers 👍/👎 or Copy (#1873)
- A sign-in card that closed because someone signed in to the same site for another bot now says who it was signed in for and when, instead of looking as if you pressed Done (#1913)
- A task with more than 20 checks still shows its "N of M checks passed" proof in chat; the newest 20 are listed (#1970)
- Dictation writes what you say in the language you say it, never a translation: pick the language in Settings › This space › Apps & accounts › Dictation, or leave it to Whisper, which keeps the language it is sure it heard. On kwant's computer it no longer makes up words in silence or loses sentences in long recordings; install it again to leave out the silence (#1623)
- Find a tool no longer comes back empty when its saved copy of the MCP registry gets damaged on disk; it searches the registry directly and rebuilds the copy on its next sync (#1981)
- `pm2 deploy` and `ansible-playbook deploy.yml` typed into a tool's text now ask for the full approval, like other deploy commands (#1986)
- Usage history's day chart says "no cost reported" for a day whose AI use reported no cost, instead of "$0" (#1989)
- In a made app, a cost a guest sends again after a dropped connection or a second tap is added once, not twice (#1991)
- A slow tool approved after a wait gets its full run time: Claude Code, Codex and Grok now wait for the approval and the tool's own limit together (#1993)

## [Mac 0.12.7] - 2026-12-12

kwant 0.12.7: smaller changes and fixes.

### Added
- When a bot's reply says it deployed something or that it is live, but no deploy step in that reply worked, the bot gets one automatic continuation to run the deploy or correct itself; if it still has no proof, kwant adds one line under the reply saying it isn't confirmed live (#1922)
- Linux app: the AppImage adds itself to your app menu with its icon at first start, and again when you move it; only your own entry in ~/.local/share is written (#1966)

### Changed
- On a Claude API account, each turn now runs at the effort kwant picks for it (low, medium or high), as it already did with a Claude sign-in; a reply cut at the output limit or declined by the model now says so, and a lead reviewing a long delegated result is told how much it sees and where the rest is (#1914)
- A bot that plans has room to think: on an API account or your own model server it gets at least 10,000 tokens for thinking and its reply, and kwant waits longer for it, so a local model no longer runs out mid-thought and sends an empty reply. At low effort a reply is no longer cut off at 512 tokens (#1636)
- `kwnt setup --help` says the command works on Windows too, where the Grok CLI isn't available yet (#1961)
- `kwnt doctor` and `kwnt setup` say Docker is optional (only VM mode needs it), and when setup can't install a part it says what most likely went wrong and what to try: no connection, a name that couldn't be looked up, a missing program, npm not allowed to write its folder, or a full disk (#1964)

### Fixed
- When a bot's browser stops answering, its view no longer shows a red error banner: after about 10 seconds it shows the bot's picture and one calm line saying the browser stopped answering and that kwant is starting it again by itself. Short blips don't flip it back and forth, and the phone shows the same (#1851)
- Dev mode: when asking a bot to try again or Push anyway fails, the card shows one plain message, with the raw error only behind Show details. A failed Mark handled, Retry, Continue or Run again in Needs you says what went wrong in plain words, and the strip's own button stays the way to retry. When the Dev desk can't load, it shows one message with its own Try again; while kwant restarts it says so calmly and reloads by itself, then offers Try again if kwant doesn't come back (#1838)
- A message that fails to send keeps your text, files and reply in the box, with one line above it saying it wasn't sent, why, and one Send again; Pip does the same. Approve all in the Inbox says once how many weren't approved, keeps them waiting and offers to try them all again, and never shows a green result when none went through. Save errors in a bot's settings and in Manage team sit right above Save, with one Save again (#1848)
- A team's "N needs you" in the sidebar now opens the ask itself (the one waiting longest) instead of the team chat; a team chat says when a member needs you in another chat, thread or the browser, with an Open button; and the bot's browser shows Take over and Done for an open sign-in step instead of Finished (#1902)
- Needs you is one number again: the sidebar, the phone tab, the tab title and the app badge count only what waits on you (questions, sign-ins, approvals, held pushes and failures that still matter), so they match the page's "N waiting on you" instead of saying 99+. The New tab counts unread rows only. Results to check are listed for 14 days; older ones fold into one Older results to check row that opens in place, and none is approved or deleted. A failed hand-off moves to Done as Worked later once the same bot has finished that work (#1904, #1905)
- Turning a routine's webhook on or off now says in plain words why it failed, instead of a bare error, and a failed change keeps the old secret (#1895)
- Signing in once in a team's bot browser now answers every bot that asked for that site there: when you press Done on one sign-in, the other open sign-in asks for the same site in the same browser close too, each says who it was signed in for, and their bots carry on. Asks an older version left open after such a sign-in close by themselves when kwant starts, so a stale "needs you" goes away (#1901)
- Chat: after a moment offline, formulas and diagrams in replies draw again once kwant can load their code, instead of staying plain text and "Couldn't draw" until you reload (#1923)
- Votes: a long option name now wraps onto a second line on a phone instead of being cut off (#1952)
- Front desk: while a guest's conversation loads, the reply box waits quietly instead of flashing a "Replies open once…" note (#1953)
- Secret Santa: a host name that looks like HTML is refused when the Santa is made, so guests never see tag text after "Hosted by" (#1956)
- Teams: when a bot carries on after a sign-in or CAPTCHA step and hands work to a teammate, the teammate's task gets a plain title, never the bot's internal note (#1949)
- Linux app: an AppImage that can't play sound turns sound, video and dictation off and says so in the log, instead of the window going blank at the first sound; the NVIDIA fix for Wayland is no longer set on X11 (#1967)
- In a computer-in-a-box turn, kwnt's credential broker now waits on kwnt's own tool connection as long as an MCP server may take (up to 30 minutes, plus the wait for your approval) instead of cutting it off after 10 minutes (#1974)
- Deploy and publish commands for more tools (flyctl, podman, gcloud, heroku, gem, poetry and others) typed into a tool's text now ask for the full approval, like docker push already did (#1975)
- A misbehaving MCP registry no longer makes Find a tool's background sync read and store thousands of pages it then throws away; the sync stops at its 400,000-entry limit or when the registry repeats itself (#1979)
- On a phone, a goal timeline step with an Open task link keeps its dot level with its text (#1973)

## [Mac 0.12.6] - 2026-12-12

kwant 0.12.6: smaller changes and fixes.

### Added
- With Dev mode on, the project map also lists what the folders you linked depend on, read from their own manifests (Cargo.toml, package.json and the like) without running anything, and a linked folder's parts get the same sign-in, payment, database and deploy marks as the repo's (server and API) (#1599)
- Pocket apps you make: money and people fields, and a money block that shows the total, balances and who pays whom, with Mark paid and Undo on your own lines (behind Make your own) (#1603)
- A routine can start from a webhook: a new secret URL call starts it and passes the request body to the bot as data, never as instructions (API only for now; no panel yet) (#1764)
- Guest pages of pocket apps, such as santa.kwant.si, can open inside Telegram as a Mini App: the box names its Telegram bot in the new `pocket_telegram_bot` setting (off by default), the page takes Telegram's colours and buttons, and Send in Telegram shares the link in a chat. Nothing else may frame guest pages (#1911, #1912)

### Changed
- Needs you: the spending stop, fact and budget rows now look like every other row, with a face or tile, the name, one short status line ("Limit reached", "Fact to confirm", "Paused · monthly budget") and their buttons under the text. A review that failed its last round says the round once (#1677)

### Fixed
- Project map: kwant deletes a public repo's copy once no project links it any more, instead of keeping it on disk (#1604)
- Project map: a repo copy that fails to refresh never damages the copy kwant already had (#1610)
- While the bot list can't load, the New team dialog says "Couldn't load bots" with a Retry button instead of "No bots to add yet" (#1738)
- Errors are said once, in plain words: a problem shows as one message with at most one action, raw server text becomes a short reason (kwant's database was busy, kwant is restarting, kwant needs your access token again, this one is gone, or kwant didn't answer) with the raw text kept behind Show details or in the console, and the same failure no longer stacks pop-ups: it updates the one already shown, each stack keeps at most 3, and each pop-up's icon matches what happened (#1835)
- The bot browser now closes pages and contexts an earlier kwant process left open in a shared browser sidecar, so they don't pile up across restarts; a browser kwant can't reach tells the bot kwant is bringing its own browser back rather than asking anyone to fix Docker or the host; and pressing Restart now re-dials even when cleaning up the old session fails. The VM browser container now restarts itself when Chromium and its 9222 bridge are both still up but a fork is silently refused by the container's pids cap (the zygote unable to start a new tab's renderer), instead of staying "Up" and unreachable to new pages until someone restarts it by hand. The browser status/screenshot/restart endpoints Oleks's own screen reads now show the calm "this browser stopped answering" text when the browser is unreachable, instead of the wording meant for a bot ("retry this step... or end your turn"); on a Mac running locally, that text instead stays whatever Chrome setup actually failed with. The 60s orphan-page sweep no longer closes a sign-in popup (or a popup of a popup) opened from a page kwant is still using. A VM sidecar's Chromium restart no longer signs bots back out of sites, like RSS.com, whose sign-in lives in a session cookie (#1853)
- Accessibility: the sidebar's Edit and Remove buttons are bigger (24 px), touch tablets get the ⋯ menu for a bot, the message box is named for screen readers, focus rings match, and with Dev mode off its Turn on button no longer looks like a second main button (#1892)
- Stopping a turn of an API bot now also tells its tool servers which calls to cancel (#1656)
- In Dev mode, uploading files to a server now always shows the production approval card, with the server in its Where row: lftp put and mirror -R, git ftp push, phploy, Deployer dep deploy and rollback, scp and rsync to another machine, ncftpput and curl -T to an FTP or SFTP address. Before, these could run without asking. Passwords never show on the card (#1910)
- A new quiz's Ready card in chat no longer says it was deleted before the quiz opens (#1621)
- A slow MCP tool that reports progress now keeps running past its "Give up after" time, up to 30 minutes in total, instead of failing while it still works (#1919)
- A criterion that needs a check's output is no longer counted as proven by the output of a check that failed, errored or is still waiting: only a passing check backs it (#1920)
- The New channel and edit-bots dialog keeps Tab inside it, and Escape or Cancel gives focus back to the button that opened it (#1924)
- Money apps you make take an id with each new cost, so the same cost sent again by the same person, say from a phone that slept mid-send, is counted once (#1927)
- Memory: a search you typed no longer comes back by itself after the note count drops to 8 and climbs back, so a new note isn't hidden (#1929)
- Smart results: on a phone, a Pros or Cons cell that only says "—", "n/a" or "None" no longer gets a + or − in front of it (#1930)
- Pocket: a queue whose title, line or host name looks like HTML is now refused in words when it's made, instead of being made and then never showing its card in chat (#1932)
- Pocket: a front desk whose title, place or host name looks like HTML is now refused in words when it's made, instead of being made and then never showing its card in chat (#1934)
- Pocket: an RSVP, sign-up or vote whose title looks like HTML is now refused in words when it's made, instead of being made and then never showing its card in chat (#1938)
- Teams: when you answer a teammate's sign-in or other browser step after the task its lead handed it had already ended, the teammate's new result now goes back to the lead, instead of the task stalling in the teammate's thread (#1940)
- Trip split: a cost someone deleted stays deleted, even when a phone that was offline sends it again later (#1946)
- Booking Desk: a guest's plain yes/no request, such as "can I come 10 minutes late?", now gets a one-tap Yes, as on a Guide desk; a request that names a time still offers Book a time (#1951)

## [Mac 0.12.5] - 2026-12-11

kwant 0.12.5: one Needs you list.

### Added
- Internal (no visible change yet): a model catalog with sources and dates for every model kwant offers (`GET /api/models/catalog`, with model speed measured on this server) and live per-turn numbers for the coming status bar (the `turn_usage` event) (#1585)

### Changed
- Inbox › New is now Needs you: one list of cards, with everything waiting on you on top (questions, approvals, failures, reviews, and the pushes, spending stop, goals, facts and budgets that used to sit above it as strips) and what finished while you were away below. Every row shows its bot, what it's doing and one plain sentence of what it needs, with its buttons kept (#1634)
- Result cards in chat (tables, charts, comparisons, findings, numbers, steps, checks and files) sit on the same calm cards as the rest of kwant, with quiet buttons and one shared menu style. Only a fully verified result keeps its Verified stamp and only a comparison's pick keeps its Pick sticker (#1639)
- Project map: Redraw first refreshes the public repos the map copied, with the same rules as adding them; if that runs out of time, the map says so and asks you to Redraw (#1605)
- BMad Method pack follows v7.2.1: its steps write requirements as numbered REQ lines in BMad's EARS form, with INV invariants, story checks and the plan's traced ids, so BMad's own ticket and spec checks pass on what kwant writes (#1898)

### Fixed
- Routines: when the bot browser is down and stops a run, the run is marked as stopped by the browser the moment it ends, instead of showing for an instant as failed with no reason (#1936)

### Security
- A pocket app you make can no longer add a hidden link from its script to reach another site, so it can't send what a guest sees out of the app that way; the app stops instead (#1649)

## [Mac 0.12.4] - 2026-12-10

kwant 0.12.4: folders you add from the Map tab.

### Added
- Groundwork for moving a space to your own kwant server: the server takes a space in from the Mac under fresh ids, and keys stay behind, listed by name. The button comes in a later release (#1715)
- With Dev mode on, a project map can link a local folder your project depends on, such as a library beside it. Only you can link one, and kwant refuses system, home and other spaces' folders. Bots on Claude Code and Codex can then read and search it, but can't change files there (server and API; the Map tab shows them in a later release) (#1590)
- With Dev mode on, a project map can also add a public git repo your project depends on: kwant copies it into a folder of its own without running anything from it, and links the copy like a local folder, so bots on Claude Code and Codex can read it. Removing it deletes only kwant's copy (server and API; the Map tab shows them in a later release) (#1598)
- With Dev mode on, add a folder your project uses from the Map tab: the team's bots on Claude Code and Codex can read it in the same turns, it shows as its own region on the map (Redraw the map fills it in), and Remove (with Undo) takes it off again without deleting anything (#1595)
- Pocket apps you make: whoever marked a payment paid, or the host, can undo it (behind Make your own) (#1597)

### Changed
- A team's home now says why a teammate is Stuck, or what it just finished, in the same words as its row in the Sidebar. Before, its card said only "Stuck" or "Done" (#1758)
- kwant.si reads more plainly: fewer labels, dots and arrows, no em dashes in the Home Assistant post, a fixed blog byline and FAQ headings (#1635)

### Fixed
- Linux app: dictation can use the microphone, the AppImage plays sounds without GStreamer errors, and with an NVIDIA card on Wayland the app no longer closes at start on a recent WebKitGTK ("Error 71") (#1624)
- Pocket apps made by a bot: if an app sends its frame to another page, that page is closed before anything it sends reaches the pocket. When an app can't load, guests now see "Couldn't load the app." with a Try now button, and kwant tries again by itself, instead of a blank frame. Another guest on the same phone gets a fresh copy of the app, and screen readers say that an app imported from a file came from an app file, not from the host's bot (#1644)
- Docker: the kwnt image no longer piles up leftover processes until the server starts answering 500 and teams vanish from the sidebar; tini now runs first in the image, and the shipped Compose, CasaOS and Coolify files turn on Docker's init too (#1733)
- When the bot list can't load, the home screen no longer shows the first-run "Add your bots" card or says #general has "0 bots" (#1737)
- Run details list each tool call once, inside its step: a tool step opens to its Input and Result with one status word and one time, instead of a second "Used N tools" list under the steps, and kwant's own tools no longer show "kwnt_tools" (#1863)

## [Mac 0.12.3] - 2026-12-09

kwant 0.12.3: passwords imported from your browser.

### Added
- With Dev mode on, review, landed and pre-push cards say which parts of the project map a change touches and which of them its plan named, and a review card says when the change no longer matches the map. When a change lands, kwant adds the parts and arrows it brings to the map, with an Undo for you, and redraws the whole map after every third landed change (server and API; the cards come next) (#1594)
- Pocket apps you make can now count money: a custom app can have money and people fields and a shared-costs list, where guests add what they paid and kwant works out the balances and who pays whom, the same way as the Split kit (behind Make your own) (#1593)
- Saved passwords: import the logins a browser exported (Chrome, Edge, Brave, Opera, Vivaldi, Firefox or Safari). kwant reads the CSV file on the page and never uploads it, shows which sites and usernames it will add, skips logins already saved, and adds the rest to this server or your Bitwarden (#1770)

### Changed
- The Dev desk on the new cards: one quiet header line, tabs as one segmented control with plain counts, and one main button per card. A change in Building that waits on you is outlined and has one button, Open the approval. "Tested" on a merged change is the page's only shiny sticker (#1638)

### Fixed
- The folder picker in Create New Team and Team settings keeps keyboard focus, and Esc closes just the picker (#1730)
- Stopping a turn now tells each tool server which calls to cancel before kwant closes it (#1651)
- A task waiting on another hand-off no longer stays queued when the bot it needed was removed (for example by undoing a hire): it ends and says why (#1683)
- Custom pocket apps: one app keeps at most 3 drafts waiting for their check, so a bot drafting in a loop can't push other drafts back, and the check's own test pocket no longer shows in your pocket list while it runs (#1640)
- A slow first load no longer covers a newer bot or team list: once the lists have loaded, a late failure no longer shows "Couldn't load bots" or "Couldn't load teams" over them, and a late answer no longer swaps them for an older list (#1748)
- Pip now answers "what was added in X" and "what's new between X and now" with the right versions. Before, the first said nothing was found and the second listed only X (#1756)
- In a coding team that walks Framework steps, a new request that names no bot now goes to the team lead, who starts the steps, even when Laya isn't running; before, a request that mentioned tests went to QA and the steps never started. A bot you name or @mention still gets it, and follow-ups inside an open change route as before (#1820)
- Approving a task is no longer refused because a coding tool rewrote its own files (like `.remember/`) or files your .gitignore ignores. When real work files changed after the check, kwant now checks the task again by itself instead of leaving you stuck, and Check again does the same. API: approving an older verdict than the newest is now 409 `superseded` (with the newest `verdict_id`) instead of 409 `stale`; the stale 409 and `POST /api/tasks/:id/checks/run` say `rechecking`, and the inbox review item has `rechecking: true` (with no one tap) while kwant re-checks a task by itself. The verifier's `rounds` is now the highest round, since a re-check keeps its round. Inbox: when files change after a check and you press Looks good, the screen says so once, in the item itself, names at most 2 files (Show all lists the rest), and while it's checked again the item stays in To review with a calm "Checking again" line instead of jumping to Failed or stuck. "Needs you · low confidence" and "Verifier: needs you." are now one plain line that says why it's your call (#1825, #1819)
- When #general's lead covers everyday questions, a message no specialist fits now goes to that lead, who answers it, instead of making a new Concierge bot with an Undo card; "Answer generally" names the lead, and the sidebar no longer puts a "No team" heading over a lone Concierge (#1866)
- Your own messages read well: pasted code shows in a code block with Copy, links open, each line keeps its own writing direction (Arabic and Hebrew too, in bot replies as well), a long message folds behind Show all, and wide tables scroll on a phone instead of squeezing their columns (#1890)

## [Mac 0.12.2] - 2026-12-09

kwant 0.12.2: a tab bar on your phone, conversations that name themselves and routines that run late instead of never.

### Added
- Each space now reports how many things there are waiting on you (questions, approvals, sign-in steps, held pushes and other asks), apart from its unread count, so a space can show it needs you only when something really does (server and API) (#1602)
- Chat replies draw diagrams and show math. A mermaid code block in a finished reply shows as a diagram, with Show source and Copy for its text, and TeX formulas between dollar signs show as typeset math, while prices stay as they are. The diagram and math code loads only when a reply needs it (#1767)

### Changed
- On a phone, kwant has a tab bar at the bottom: Chats, Bots, Needs you, Pinned and More. Needs you carries the only count, and the top bar holds the working pill, + New and search (#1690)
- A new conversation now takes its name from the first thing you write in it, instead of staying "New conversation". Renamed conversations keep your name (#1682)
- Routines when your computer was off or asleep: a routine missed in the last 12 hours runs once when kwant is back, and its History says "Ran late: kwant wasn't running at 9:00". A time missed longer ago gets a Skipped row with the reason instead of vanishing. A run that starts late because the computer slept says so. On a Mac, kwant keeps it from sleeping on its own while a bot works or a routine runs (closing the lid still sleeps it). Routines set to Every… carry on from now, as before (#1704)

### Fixed
- A bot-made pocket app's own text can no longer sound like kwant or say who made it, such as "Made by …'s bot" or "kwant: sign in"; its check refuses that text, so only kwant's own strip says who made the app (#1612)
- Pocket apps: when a bot-made pocket app is busy, each guest gets a fair share of its taps, so one busy group of guests can't lock everyone else out (#1645)
- Create New Team now works like every other dialog from the keyboard: focus moves into it, Tab stays inside, and Escape closes it. A busy dialog (every button disabled) also keeps focus (#1693)
- Dev mode: a project map (or ticket brief) that can't be drawn no longer also leaves a "Couldn't finish this reply" card in Needs you; the Map tab already says so, with Try again (#1695)
- Goals: a goal that stops holding always reaches its bot's lessons, even when its task finished in the last half millisecond of a second (#1721)
- Framework teams: when a message fails to send, your Fewer steps / All steps pick comes back, like a reply does (#1716)
- Bot email: Proton Bridge and other mail servers on this computer with their own certificate can now send, not only read (#1719)
- A local MCP server that crashed is started again on the next tool call, instead of its tools failing until the turn ends (#1657)
- When the server is briefly unwell, the first load tries the bot, channel and team lists again, and the Bots section says "Couldn't load bots" or "Couldn't load teams" with a Retry button instead of hiding your teams or saying "No bots yet" (#1735)
- Typing "approve only if…" at a plan's stop now asks the team for changes with your note, instead of approving and dropping the condition (#1744)
- When you've blocked your kwant bot in Telegram, a message from someone else no longer makes the Telegram card's "blocked" warning disappear for a moment: it stays until you open the bot and tap Restart (#1761)
- When you press Done on a sign-in card after the bot stopped waiting for it, the turn kwant starts now hands work on to teammates like any other reply, and passes on what you asked rather than the word Done (#1857)
- When the bot browser is down, a routine it stopped is marked as stopped by the browser, and kwant says when the browser is back (#1855)
- Dev mode, BMad Method: the epic, story and plan files the Stories and Story plan steps write now carry BMad's own frontmatter, so BMad's `tickets.py` reads the tree instead of refusing it (#1879)

## [Mac 0.12.1] - 2026-12-08

kwant 0.12.1: smaller changes and fixes.

### Added
- HTTPS by itself: `kwnt serve --domain kwant.example.com` (or `KWNT_DOMAIN`) gets a free Let's Encrypt certificate, serves kwant on https (port 443), sends http visitors on port 80 to https, and renews the certificate before it runs out without a restart. The Linux installer asks for the domain when run from a terminal. See "HTTPS by itself" in the README (#1769)

### Changed
- New channel starts with the space lead only and adds bots by search or @team chips, with a live "N of M picked" count, and the same picker opens from "Add a bot" on a channel's home. An empty channel opens on its own home with its bots, their status and two example starters that fill the composer. The sidebar's phone-app tip sits under the list, which fades while more is below, and the Inbox page reads "Needs you", with one "You're all caught up" state (#1868)

### Fixed
- In the dark theme, pointing at the place picker ("This Mac" at the top of the Sidebar) no longer turns it white and hides its name. Its computer icon and its waiting count are easier to read too (#1757)
- A bot that is working says Working in the Sidebar, like its chat header, even when one of its results is waiting for your review. Before, its row kept saying "Waiting for you". The review still counts in its team's "to review" and stays in your Inbox, and a bot that asked you something still shows "Waiting for you" (#1762)
- Pocket apps: in a bot-made pocket app, the host's own Lock, Reveal or Next no longer gets "Lots of taps at once" while many guests are tapping; the host has a lane of its own (#1613)
- Pocket apps › Try as a guest: Tab now stays inside the preview instead of moving to the page behind it. The same fix applies to every dialog with a form disabled as a whole (#1686)
- Undoing a hire that made a team no longer deletes the team's lead when it already has threads, chat history or work handed to other bots, or leads another team. Undo says why and removes nothing (#1688)
- Frameworks: a lead that writes its pick as a heading ("## Path: Fewer steps") now gets the path it picked (#1697)
- An MCP server that restarted no longer leaves its tools failing until kwant restarts; kwant opens a new session and tries once more (#1653)
- Adding a Composio key no longer asks you to replace it after one refused check; kwant checks once more first (#1650)
- Pocket: Secret Santa, Front desk and Gather cards no longer flip back to an older view after you act (#1658)
- Pocket: progress bars no longer tell screen readers a value over 100% or "NaN" (#1663)
- Receipts export: a date at the far edge of the calendar now gets a plain 'out of range' answer instead of a dropped download (#1725)
- A very long error from a tool no longer slows down every other tool call while kwant checks it for repeats (#1741)
- "New" stickers now go away 14 days after the release that brought them, even if you never used the thing, so a new browser or device no longer shows a month-old "New" (on the @ button, for example) (#1749)
- Settings › General › Frameworks lists every coding team, including ones made through the API on a Framework other than kwant default or with the Coding pack's rules, instead of saying "No coding teams yet". Each team now says whether it walks Framework steps (`walks_framework_steps`) (#1790)
- Bot-made pocket apps: the check now reads old-style octal escapes in a script's text the way a browser does, so a link to a phone, text-message or mail app (tel:, sms:, mailto: and the like) or to the web can't slip past it written that way (#1776)
- Needs you: when a bot's push is held by its pre-push check card, the Needs-you box no longer repeats the bot's own words (card ids, override asks, Answer). It says the push is waiting on its checks, points to the card with one Open the check button, and offers Mark handled; the sidebar row says Waiting for you · Push on hold, and the message box stays a plain message to the bot. Asks about anything else keep their own words (#1826)
- A task's done-check can now say which kind of evidence it needs (for example a check's output), so a bot's note can no longer prove "tests pass". Only the lead or you can set it. API: a contract criterion takes an optional `needs` (file, url, note, screenshot or check_output); stored contracts read as before (#1777)
- When the bot browser is down, a routine it stopped is marked as stopped by the browser, and kwant says when the browser is back (#1849)

## [Mac 0.12.0] - 2026-12-07

kwant 0.12.0: smaller changes and fixes.

### Changed
- An MCP server's "Give up after" time can now be up to 30 minutes (was 10), for tools that take long to finish (#1660)

### Fixed
- Pip: "what's new in v0.10.5" now answers for 0.10.5. A "v" before a version number used to make Pip answer about the version you're running (#1692)
- Dev mode: a semgrep finding no longer holds a push. Semgrep was always meant to be optional, as its check row says (#1699)
- Appearance: after opening a link with ?theme=, clicking your own theme in Settings now switches the tab back (#1710)
- Pocket: a split names who's still to join; a ticket you removed no longer comes back on the queue card (#1654)

### Security
- A pocket app's guest page no longer shows when another guest did something only they can see, such as a private answer: its updates now come only when something on its own screen changed (#1641)

## [Mac 0.11.2] - 2026-12-06

kwant 0.11.2: local Mistral and Gemma models in team chats.

### Changed
- `kwnt --help`, `kwnt serve --help` and `kwnt agents --help` say "kwant" and "bots" instead of "Kwants" and "kwants" (#1221)

### Fixed
- Pocket apps: a fault in one pocket app's timer no longer stops the timers, reminders and clean-up of every other pocket app until kwant restarts; kwant logs it and carries on (#1607)
- When a bot's change to its own pocket app passes its check after you rolled the app back, or after a newer version went live, it no longer goes live by itself: the bot tells you it's ready but not live, and publishes it only if you ask for that change again. Bot-made pocket apps stay switched off by default (#1609)
- A bot-made pocket app whose secret is only 2 characters (like 42 or No) now fails its check when it shows that secret as a word on a guest's screen or writes it to the console before the reveal; secrets of 1 character (a choice letter, a single digit) are still not looked for (#1611)
- A bot-made pocket app's "keep apart" pairs now match guest names the way the pocket does, so a name typed in full-width letters or with an invisible character can't slip past them (#1614)
- Telegram setup says what to do when the token check fails (wait the seconds Telegram asks, copy the whole token again from BotFather, or check this computer's connection), and the Telegram card says when you've blocked your kwant bot and how to fix it: open the bot and tap Restart (#1676)
- A task waiting on another hand-off no longer stays queued when kwnt restarts and that hand-off's bot was deleted: it ends and says why (#1680)
- Dev mode: when the server is older than the app, the Map tab now hides itself instead of offering a Draw button that can't work (#1702)
- Local models whose chat template needs alternating turns (Mistral/Devstral, Gemma on vLLM, llama.cpp or LM Studio) no longer fail with HTTP 400 in team chats (#1665)
- Pocket apps: Esc closes the Share sheet even after you change the invite message (#1723)

## [Mac 0.11.1] - 2026-12-06

kwant 0.11.1: about a quarter fewer tokens in a bot's first message and renaming a conversation.

### Added
- You can now rename a conversation from its header: the pencil next to its name (#1678)

### Changed
- **About a quarter fewer tokens in a bot's first message** on API accounts and your own model servers: tools a message doesn't need are listed by name, and the browser's instructions no longer repeat its tools'. The date and the notes for one message now go at the end of the request, so engines reuse what they already read. Bots are told how to reach a tool that is only listed by name (#1625)

### Fixed
- Making your own pocket app while pocket apps are on but Make your own is off now says that Make your own is off, instead of "Pocket apps are off". Guests still see a made app that's turned off as a code that doesn't exist (#1631)

### Security
- Bot-made pocket apps can't add a password or payment-card field from their script either: kwant's guard on the guest page stops it, and the app's check fails with "asks for a password or a payment card" (#1627)

## [Mac 0.11.0] - 2026-12-05

kwant 0.11.0: a new look with a Light theme, a pixel buddy for every bot, a tidier sidebar, a pill that shows who's working and a Panel beside each chat.

### Added
- The kwant server can now give bots email, with nothing extra to install: one mailbox (Gmail, Fastmail, iCloud, Proton Bridge or your own server) gives each bot a new address for every sign-up (iCloud shares one address), and the bot receives only the sign-in code or link, never the email itself. Bots send mail only to the addresses you list, and a waiting question can also reach you by email and be answered by your own reply. Mail with a forged sender, a failed DMARC check or an auto-reply is ignored. For now it's set up through the server's API; the Settings screen comes in a later version. (#1575)
- Chat with one bot on desktop: the Panel has a Tools tab. It shows the bot's tool servers with the same switches as Edit bot (saved as you flip them), each server's state with Manage servers, and a log of the tools it used in this chat, newest first; click a line to see its reply (#1628)
- A bot-made pocket app can let only the current player play: with turns on, another guest who tries gets "It's not your turn yet." The host is never held (#1626)
- Dev mode: the pre-push card can run an optional design check on the screens a push changes (a static check only, with node 22 or later), and says what it found before you push (#1618)

### Changed
- **kwant has a new look**: calmer Lantern colours, and a Light theme. Settings › All spaces › Appearance has Theme (System, Light or Dark), Text size (90, 100 or 115%), Reduce motion, Blur, Shine and Show more detail, saved on this device. **Upgrading:** Theme starts on System, which follows your computer, so if your computer is set to light, kwant opens in Light; pick Dark there to keep the old look (#1586)
- A calmer look: five text sizes, one button style (primary, quiet or danger), sentence-case labels and status colours that mean the same thing everywhere. A bot that needs you says it once, in words, instead of a ✋ count (#1592)
- Bots have a new look: each one is a small pixel buddy on a softly tinted tile, with a ring that shows what it's doing, and one plain status line beside it in the bot list, the chat header and on team cards: Working, Waiting for you, Standing by, Done or Stuck. The AI a bot runs on moved from the corner of its picture into its tooltip (#1587)
- A tidier sidebar: Search, then Needs you with the one count, then Pinned pages (All pages holds the rest), Channels and Bots. Each bot says what it's doing in its own row, a team shows a one-line summary, and one + per section makes a bot, team, channel or team from a template. Drag the sidebar's edge to resize it; each space remembers its width. The space rail shows a quiet dot where something needs you, instead of a count (#1601)
- Chat on desktop: a "N working · View" pill in the header shows how many bots are busy; View lists each one with what it's doing, for how long, Open and Stop. It replaces the strip of working bots above the chat (the phone keeps the strip) (#1606)
- Chat on desktop: a Panel button replaces Bot browser and opens a right Panel with Browser, Terminal, Files and Side tasks tabs. Drag its edge (or use the arrow keys) to set its width, kept for each space; Enlarge gives it the whole width, Esc closes it. Logins now sit inside Browser, the side-task bar above the chat moves into the Side tasks tab with Stop and Archive on each row, and Files lists this chat's files, newest first (#1617)

### Fixed
- Pocket apps: live connections are capped, at 4 per guest (or host link) and 490 per pocket, and a send that a phone stops reading is dropped after 10 s, so one stuck phone or one guest with many tabs can't tie up the server. A page that's refused a live connection keeps up by checking every 2 s (#1633)

### Security
- Bot-made pocket apps can no longer write to a guest's clipboard or link to a phone, text-message or mail app (tel:, sms:, mailto: and the like); their check refuses such links (#1615)

## [Mac 0.10.10] - 2026-12-05

kwant 0.10.10: the message box's steps chip for two-path Frameworks and the Dev desk's Map tab working again with one repo.

### Added
- kwant can add BMad Method's own files to a team's repo as a pull request you merge (#1553)
- With Dev mode on, a team chat whose Framework has two paths, such as BMad Method, has a chip next to Answers: pick Lead picks, All steps or Fewer steps for your next message (#1560)

### Fixed
- The Dev desk's Map tab works again when Dev mode watches a single repo: it no longer asks "Say which repo: ?repo=<key>" (#1632)

## [Mac 0.10.9] - 2026-12-04

kwant 0.10.9: the lead's All steps or Fewer steps pick on two-path Frameworks, your own model server with llama.cpp or vLLM, dictation without an OpenAI key, a map of each project on the Dev desk and a Share sheet for pocket apps.

### Added
- **llama.cpp and vLLM in the server list.** Adding a server now fills in their addresses next to LM Studio's, and "Pick one to start" has "Use your own model server", so kwant can start with no cloud account (#1577)
- **Dictation without an OpenAI key.** The mic can install Whisper, a small speech model, on kwant’s computer and shows the words while you speak. Install it from the mic or in Settings › This space › Apps & accounts › Dictation; recordings stay on that computer (#1578)
- **A map of each project on the Dev desk.** With Dev mode on, the new Map tab shows the repo's parts in plain words, how they call each other, which ones touch money, production or secrets (and whether a rule or the bot said so), which bots work where, and the folders and repos the code depends on, read from its manifests. Press Draw the map and the project's lead bot (on Claude or Codex) reads the repo and saves 5-12 parts; kwant checks the map and runs nothing (#1580, #1581)
- Pocket apps have a Share sheet: the QR, the link and an invite message you can edit and copy, plus Try as a guest to see the guest page yourself without joining (#1582)

### Changed
- On a Framework with two paths, such as BMad Method, the lead now picks All steps or Fewer steps when a change starts, so a small fix can run only the short path (for BMad Method: Story plan, Build and Code review) instead of every step (#1561)

### Fixed
- Imported pocket apps now tell guests they came from an app file the host added, instead of naming whoever wrote the file, also after Save as my kit (#1588)
- The pre-push card now marks a semgrep error that holds the push, instead of saying it doesn't block (#1591)

## [Mac 0.10.8] - 2026-12-04

kwant 0.10.8: the Superpowers Framework for coding teams in Dev mode, a bot that explains a held push instead of going quiet and a Pip that finds more of what you ask.

### Added
- With Dev mode on, a coding team can now use the Superpowers Framework, picked in Settings › This space › Frameworks. It suits disciplined build loops: you approve a design and a plan, the team builds tests first with a review after each task, and the work ends in a pull request you merge (Brainstorm, Plan, Build, Code review, Finish). It writes its designs and plans in docs/superpowers/ in your repo. Its step texts are adapted from Superpowers v7.0.2 (MIT, Jesse Vincent); kwant is compatible with Superpowers, runs none of its scripts or installers and makes no network calls for it, and is not affiliated with Jesse Vincent or Prime Radiant (#1554)

### Changed
- Pip finds more of what you ask. What's new now covers several versions at once (like "0.10.1 - 0.10.6", "since 0.10.3" or "the last 3 updates") and what each one fixed. Pip knows everyday words for things (remove for delete, engine for model) and what "here", "this" and "it" mean on the screen you're on. When no page is a sure answer, Pip gets up to three near pages to judge, and still says so when the manual doesn't cover something (#1569)
- Pip keeps up with updates: a Pip whose instructions you never edited gets the new version's instructions when kwant starts, and one you edited stays exactly as you wrote it. Pip's new instructions list what's new one line per version with the changelog link, answer "tell me more" from the whole manual page, and use a near page only when it plainly answers. When you ask from the Pip panel, Pip is told which screen you're on (like Settings › All spaces › Bots), so "here" and "it" mean that screen, for that question only; it isn't saved in your message, and no other bot gets it (#1567)

### Fixed
- When the pre-push check holds a push, the bot now hears which try it is, and that a finding no commit can fix is your call. After the last try it stops committing and tells you in the chat, finding by finding, what it changed, why it's still open and what it recommends (#1571)
- When the pre-push card needs you, each finding that holds the push is marked and shown open, so the count matches the list, and the card says what to do next: ask the bot to try again, or use Push anyway with your reason (#1572)
- kwant answers sooner after it starts: Pip's first check now waits 10 seconds instead of running during startup (#1584)
- The pre-push card now marks a semgrep error that holds the push, instead of saying it doesn't block

## [Mac 0.10.7] - 2026-12-03

kwant 0.10.7: the Dev desk's Building tab for coding teams, the OpenSpec Framework for coding teams in Dev mode and the Spec Kit Framework for coding teams in Dev mode.

### Added
- The Dev desk has a Building tab: each change a coding team works on, which step it's on, who's on it and where it waits for you (#1549)
- With Dev mode on, a coding team can now use the OpenSpec Framework, picked in Settings › This space › Frameworks. It suits existing code: each change is proposed before it is built, then applied, verified and archived (Explore, Propose, Apply, Verify, Archive), with a shorter path (Propose, Apply, Archive) for small fixes. It writes its files in openspec/ in your repo. Its step texts are adapted from OpenSpec v2.2.0 (MIT, Fission AI); kwant is compatible with OpenSpec, runs no OpenSpec command or installer and makes no network calls for it, and is not affiliated with Fission AI (#1550)
- With Dev mode on, a coding team can now use the Spec Kit Framework, picked in Settings › This space › Frameworks next to kwant's own and BMad Method. It suits new features where the spec is the contract: the team's rules and a written spec come first, then a plan, a checklist and tasks, then the build, with a shorter path (Specify, Plan, Tasks, Implement, Converge) for small fixes. It writes its files in specs/ and .specify/ in your repo. Its step texts are adapted from Spec Kit v1.4.7 (MIT, GitHub); kwant is compatible with Spec Kit, runs no Spec Kit installer and makes no network calls for it, and is not affiliated with GitHub (#1551)

### Fixed
- On a Framework team whose lead also covers an early step (such as BMad Method's Brief on a team with only a lead and a builder), the lead finishing that step with "Done:" now moves the change on to the next step instead of ending the whole change after step one (#1559)

## [Mac 0.10.6] - 2026-12-03

kwant 0.10.6: a guide called Pip at the bottom of the sidebar, Pip setting things up for you once you've seen the whole plan, answers from Pip that show where things are and which manual page they come from, the BMad Method Framework for coding teams in Dev mode and pocket app kits you can save and import, switched off by default.

### Added
- **Meet Pip, your guide to kwant.** Pip lives at the bottom of the sidebar, or just above the tab bar on a phone. Click Pip and ask how to do anything: Pip answers from the manual that came with your version, and Show me takes you to the right screen and rings the control. The "?" in a chat's header opens Pip too. After an update Pip peeks out once to say what's new. Pip's menu has Stop peeking after updates, Hide Pip from the sidebar, and Remove Pip…, which asks first: Pip and your chats with Pip are deleted, and Pip won't come back. Pip sees which screen you're on, nothing else (#1516)
- **Pip, a guide bot in every space.** Ask Pip how to do anything in kwant: in Pip's own chat, with @Pip anywhere, or in #general, where questions about kwant itself go to Pip. Pip answers from the manual that came with your version, names where things are (like Settings › This space › Bots), and can set up bots, teams, routines, pocket apps and settings for you. You see the whole plan on one card first: Set it all up, Change or Not now, and one Undo all puts it all back. Steps only you can do, like a key or a sign-in, get their own "This one's yours" card. Pip never signs in, pays or sends email for you, and only speaks when you ask. Upgrading: every space gets Pip quietly, with no unread message or notification (#1507)
- **Pip's answers show you the way.** A reply from Pip has a "kwant guide" tag. When Pip found the answer in the manual, the reply shows Where: as a path (like Settings › All spaces › Bots on their own › Pocket apps), the manual page it came from with a link, and a Show me button. When the manual doesn't cover it, Pip says so instead of guessing and offers the closest page. In #general, a short line says when a question went to Pip because it's about kwant itself (#1515)
- With Dev mode on, a coding team can now use the BMad Method Framework, picked in Settings › This space › Frameworks next to kwant's own. It suits big or new projects: a full plan first (a brief, requirements, a UX design and a technical design), then stories built one at a time, with a shorter path (story plan, build, code review) for small fixes. It writes its files in _bmad-output/ in your repo. Its step texts are adapted from BMad Method v7.1.0 (MIT, BMad Code, LLC); kwant is compatible with BMad Method, runs no BMad installer and makes no network calls for it, and is not endorsed by or affiliated with BMad Code, LLC (#1517)
- A bot-made pocket app that passed its check can be saved as your own kit, kept on your computer until you delete it, downloaded as a file and imported on another kwant. An imported kit is checked like new code: its hashes are rebuilt, bot hooks, longer data keeping and more than 60 players are refused, and a pocket made from it goes live only after its full check passes. Exported files never carry secret answers. Bot-made pocket apps stay switched off by default (#1542)

## [Mac 0.10.5] - 2026-12-02

kwant 0.10.5: coding teams that wait for your OK on the plan before they build and coding-team leads that post a numbered plan before bigger changes.

### Added
- A front desk can now make Secret Santas for anyone who opens its link: give the desk's spec `make: "santa"`, and its bot asks about the group in one message, makes the Secret Santa and shows a ready card in that person's chat only, with one QR code and join link for the whole group and the organizer's own link, which opens an organizer page that works on a phone. On such a desk the bot can only make Secret Santas: no other tools, no approval cards, and it never hands a guest to you. Each guest has one Secret Santa going at a time; the desk makes up to 200 a day (`make_daily`), seats up to 240 guests (`max_guests`), lets 3 new guests an hour join from one network, keeps a chat 1 day after its last message, and past the day's reply cap (up to 1500) answers "I've made all the Secret Santas I can for today. Please come back tomorrow." Nothing changes for other desks. New: the `pocket_made_with` setting (on shows "Set up by a kwant bot from one message" under every guest page) and `KWNT_TRUSTED_PROXIES`, the proxies (addresses or CIDR ranges) whose forwarded address kwant trusts for a guest; guest pages also show their own title in the browser tab (#1527, #1528)
- On a Secret Santa desk, the organizer's own phone keeps the link to their organizer page until the day the Secret Santa is deleted, so once the 1-day chat is gone the desk's join page shows "Running this Secret Santa? Open your organizer page". The link stays in that phone's browser storage and is never sent anywhere, so anyone using the same browser on that phone can open it. A guest whose chat has ended lands on the desk's join page, never on a "Welcome back" screen (#1536)

### Changed
- Coding teams now stop for your OK on the plan before they build. The lead's plan waits on an "Approve the plan for …" card in the team chat and in Needs you, with Approve and Ask for changes; asking for changes sends your note to the lead, who rewrites the plan. The team's "When should the team stop for your OK?" choice decides where it stops: Before building (the default), At every check, or Never. Upgrading: coding teams now stop for your OK on the plan; set Stop to Never to go back (Manage team, Framework, Change) (#1511)
- On coding teams, the lead now posts a numbered plan before a bigger change (at most 5 steps, a "done when" line, risks and what's out of scope), then hands each step on without waiting. The plan also suggests splitting a large change into smaller pull requests and asking QA to prepare test cases at the same time, and the lead still asks one short question when a request can be read two ways. Other teams see no change (#1499)

### Fixed
- Point and Take over now scale a click against the frame actually drawn in the pane, not the newest one the stream has reported: a click could land on the wrong element right after a resize during a page's navigation (#1012)

## [Mac 0.10.4] - 2026-12-02

kwant 0.10.4: a bot browser that restarts itself when it stops answering, approvals that name the button and the page a bot will click and search that also finds your bots' notes and your files.

### Added
- In Manage bot › Memory, a note the bot saved that reads like a rule or opening hours now asks "Keep this always?" with Keep and Not now. Keep pins the note, so the bot reads it every turn, even in a long list; Not now stops asking about that note. Nothing is pinned until you tap Keep, and kwant stops asking once 10 notes are pinned. For now it recognises rules and hours written in English (#1519, #1525)
- **Search finds your bots' notes and your files.** Search now shows Notes (what your bots keep in their memory) and Files (space docs and files sent in chat) with the chat results, in one list you move through with ↑↓ and Enter. A note opens that bot's Memory tab with the note highlighted; a doc opens in the viewer, and Esc takes you back to your search; a file sent in chat jumps to its message. If a file is gone, search says so under the row instead of opening a broken page. On a phone the rows are bigger and the install banner stays out of the way (#1509)

### Changed
- When a bot asks to click something in its browser, the approval now names the button it will click and the page it's on, like “Hold Dec 12” on vila-zlatica.example/booking, instead of "use the browser": on the approval card, in the notification, in the Inbox title and in the Needs you line. This works also when the bot picked the button by its number on the page rather than by its words. The page shows only the site and path: sign-ins, ports, queries and anything that looks like a key are left out, and a checkout page is named only once (#1522, #1524)
- The Custom API docs now say MCP tools are offered on Anthropic-Messages servers too, not only OpenAI-chat ones (#1219)
- A bot-written pocket app's check now also drives a real, locked-down headless browser through one round of the app's own buttons, on top of the existing server-side checks, before the app can go live (pa12 K3)

### Fixed
- The bot browser now restarts itself when the link to it inside its container stops, instead of staying unreachable until someone restarts it by hand. A popup a page opened and left behind (an abandoned sign-in, a link that opened a new tab) now closes with that page, so popups no longer pile up and wear the browser down. When the bot browser can't be reached, its panel now points to Restart browser and the machine running kwant instead of blaming Docker (#1508)
- A flaky Telegram test is steady again: its "nothing listens" port is now held for the whole test, so a parallel test's server can't be given it and turn a refused connection into a real answer (#1508)

## [Mac 0.10.3] - 2026-12-01

kwant 0.10.3: a Split costs pocket app that works out who pays whom, a + menu and a Pocket apps page for making pocket apps, bots that answer "how do I…" from a built-in kwant manual, an Agency / freelancer ready-made team for client work, a Content creator ready-made team for posts and comments, a checked hand-off keeping its checker's line in your Inbox and bots that know every ready-made pocket app by name.

### Added
- **Split costs, a new ready-made pocket app.** Ask a bot to split costs ("split costs for our Lisbon trip: me, Ana, Ben, Kai and Zoe. Euros.") and it makes the trip, with a link and a card in chat. Each person opens the link on their phone, with no account, taps their name, picks a creature and a PIN, and adds what they paid. kwant splits each cost equally in whole cents between the people it's for, and shows everyone's balance and a short settle-up list ("4 payments square everyone"). The host locks the trip to stop new costs; people mark payments paid, and once every payment is marked the trip ends with "Everyone is square" and an All settled sticker. kwant only does the maths: it keeps names and costs, never bank details, and nobody pays through kwant. One currency per trip (14 to pick from) and 2 to 30 people; names and costs are kept while the trip is on and for 30 days after it ends (#1493, #1496, #1498)
- **New pocket app, from the + menu or the new Pocket apps page.** The paperclip where you type a message is now a + menu: Attach files is still first, and New pocket app opens the pocket apps this kwant has on (Quiz, Secret Santa, Sign-up and the rest), with a card on top to describe your own. Pick one, answer a few questions that each have an answer already picked, and tap Make it: the bot in that chat makes it, and Back keeps your answers. If pocket apps are off, the sheet says so and turns them on in one tap, with Undo. A new Pocket apps row in the sidebar opens a page with the pocket apps running now, each opening its chat, and the list to start another (#1505)
- **Bots answer questions about kwant from a built-in manual.** Ask any bot "how do I turn on pocket apps?", "can kwant…" or "what's new in 0.10.2?" and it looks the answer up in kwant's own manual, built into this version from the kwant.si docs, the What's new notes and a list of settings, pocket apps and tools. It answers in a few sentences with the path as you see it (Settings › All spaces › Bots on their own › Pocket apps) and a link, and it knows which pocket apps and AI accounts are on in your kwant. When the manual doesn't have it, the bot says so instead of guessing: "I couldn't find “export to PDF” in the kwant 0.10.3 manual, so I won't guess." Its answers never hold keys, email addresses or account ids (#1502)
- A new ready-made team, **Agency / freelancer**, for studios and freelancers who work for clients: Clients reads client mail, keeps a short list for each client of open asks, promises and what waits on the client, and drafts status updates; Leads sorts each new enquiry against what you do and drafts a first reply and proposal outlines from your notes; Billing drafts one polite reminder for a past-due invoice and weekly client summaries. It asks for your business name, what you do, who is a good fit and your payment terms; its three routines start paused, and it never quotes a price or rate you didn't write, never offers a discount, never changes or sends an invoice, never agrees to a deadline, scope change or contract terms, never answers a complaint or dispute for you, and never sends anything to a client without your OK (#1506)
- A new ready-made team, **Content creator**, for people who post: Ideas keeps a running list of post ideas and drafts a weekly post plan in your voice; Comments sorts the comments, mentions and messages that reach your inbox and drafts short replies to plain questions and thanks; Repurpose turns one finished piece into drafts for your other platforms and writes a Friday digest of what did well from numbers you give it. It asks for your channel name, where you post, what you make and how you sound; its three routines start paused, and it never posts, publishes, schedules or replies anywhere without your OK, never answers a hostile comment, complaint, sponsor, press or legal message for you, never makes up numbers, views or quotes, never agrees to a collaboration, price or deadline, and never uses someone else's work as yours (#1510)

### Changed
- Bots now know which pocket apps kwant has and which are on, by name, so a request like "split our trip costs" gets the ready-made app instead of a hand-made page. When nothing fits, the bot says kwant has no ready-made pocket app for that yet. Each pocket app's tool description now starts with "Pocket app:" (#1494)

### Fixed
- In the Inbox, a finished hand-off that a checker reviewed keeps the checker's sentence on its row under Done while you were away, next to the "Checked" sticker, instead of showing the hand-off's own result there. A review with no required checks yet still shows the hand-off's result, a review with required checks keeps its "N of M required checks passed." line, and each finished hand-off is still one row (#1495)

## [Mac 0.10.2] - 2026-12-01

kwant 0.10.2: a Real estate ready-made team for enquiries, viewings and listings, a Recruiting ready-made team for applications, interviews and job posts, Answer instead of Retry when a bot is waiting on you, bots that leave what they notice in your Idea jar, a finished hand-off showing once in your Inbox, a Frameworks card for coding teams in Dev mode, an Online shop ready-made team for customer questions, reviews and listings and a channel or space a bot makes shows up without restarting the app.

### Added
- A new ready-made team, **Real estate**, for estate and letting agencies: Leads sorts new enquiries from your inbox and drafts the replies, Viewings keeps the viewing list and drafts confirmations, day-before reminders and feedback follow-ups, and Listings drafts listing descriptions from your own notes. It asks for your agency's name, the areas you cover and whether you sell homes, let them or both; its three routines start paused, and it never makes or negotiates an offer, changes a price or rent, gives legal, mortgage or tax advice, or sends anything to a client without your OK (#1478)
- A new ready-made team, **Recruiting**, for hiring in your own company or for clients: Candidates keeps the pipeline from your inbox with a short match note per application against the role's must-haves, Interviews keeps the interview list and drafts invitations, day-before reminders and feedback forms, and Postings drafts job posts and reference questions from your own notes. It asks for your company's name, the roles you're hiring for and who you hire for; its three routines start paused, and it never rejects or ranks a candidate on its own, never judges anyone by age, gender, race or other personal traits, and never sends anything to a candidate, a referee or a client without your OK (#1483)
- When a bot notices something outside its task, it can now leave a short note in your Idea jar and carry on, instead of fixing it unasked or stopping to ask you. The note arrives as a new idea, and you decide what happens to it. Each bot leaves at most one note per turn and five a day (UTC), each up to 500 characters, and a note that repeats an idea already open in the jar isn't added twice. `GET /api/ideas` now shows which bot left a note (`from_kwant_id`, empty for your own ideas), and every Idea jar route stays yours: a bot can only add a note this way (#1476)
- With Dev mode on, Settings › This space has a **Frameworks** card: one row per coding team with its Framework and its stop choice, a picker that shows each Framework's steps and which bot covers each role (and who covers a role nobody has), and a "New coding teams start with" choice. The same Framework row is in a coding team's settings. kwant's own Framework is the only one available for now (OpenSpec, Spec Kit and Superpowers show as coming later), and the stop choice is saved with the team; teams start following it when Framework steps arrive in a later version (#1489)
- A new ready-made team, **Online shop**, for small online shops: Orders sorts your inbox and drafts replies to customer questions using only your order and shipping emails and your notes, Reviews drafts one review request per delivered order and replies to good reviews, and Listings drafts product listings and back-in-stock notes from your own notes. It asks for your shop's name, what you sell, where you sell and your returns policy; its three routines start paused, and it never offers a refund, return, replacement or discount, never answers a complaint or an upset customer for you, never changes a price, stock count or listing, and never sends anything to a customer without your OK (#1488)

### Fixed
- When a bot stops because it needs information from you, its Needs-you card now says "Waiting for your answer" with an **Answer** button, named for the bot, that takes you to the message box, instead of Retry, which only sent the same message again; restarts, stalls and other failures keep Retry. Deleting a Memory note or a routine and then leaving the page within the 6-second Undo now still deletes it. Space docs shows its folder path only on the computer kwant runs on. The "New" tag on "@" no longer overlaps the Needs-you card or the message box, on desktop and phone, and on a phone it hides while the tools sit under your text (#1477)
- In the Inbox, a finished hand-off and the review made for it now show as one row under Done while you were away, with the hand-off's result as its line, and the Inbox count (sidebar, Inbox page and phone tab) counts it once instead of twice. A review with required checks keeps its "N of M required checks passed." line, and routine runs fold as before (#1485)
- A channel a bot creates, renames or changes now shows in the sidebar straight away, and one that is undone drops out, without restarting the app. Spaces a bot creates or changes show in the space switcher the same way (#1474, fixes #1473)

## [Mac 0.10.1] - 2026-11-30

kwant 0.10.1: **Keep for** on a chat file, so your bots can read it in any chat, a bot's proposed shared fact in the Inbox, with Confirm and Not true, bot names with spaces, mentioned without them, an API search for Memory notes and files, a bot that reads your file no longer posts a copy of it, "Pocket apps are off" names the right page, the quiz guest page says "1 point", a hand-off that ends in a model provider error shows as failed, with Retry and a watch_video tool, so a bot sees a storyboard of a video's frames and reads what is said in it.

### Added
- A text, Markdown, PDF or CSV file in a chat has **Keep for** and the bot's name next to Download (in a channel: **Keep for your bots**). It puts the file in Space docs, so that bot and your other bots can read it in any chat, not only this one. A file that is already there offers **Replace**. When a bot says it can't see a file in this chat, **Keep files for** and its name shows under the reply (#1461)
- When a bot proposes a fact for everyone or for your team, the Inbox shows it under Needs you ("ShopHelper wants everyone to know: …") with **Confirm** and **Not true**. Your other bots use it only after you confirm. It counts in the Inbox and tab badges, a toast with **Review** shows in any chat, and **A bot proposes a shared fact** is in the notification settings (#1463)
- `GET /api/search/extra?q=` finds the Memory notes of a space's bots and its files (Space docs, and files sent in its chats, matched by name), newest first. It takes the same space as `/api/search`, `limit` 5 by default and 20 at most, and answers 400 when the search has no words (#1462)
- Bots can now watch a video, one attached in the chat or one they downloaded themselves, with a new read-only watch_video tool: they get a storyboard of its frames and, with an OpenAI API key in Apps & accounts, what is said and when (up to 10 minutes per video and 60 minutes per space a day) (#1450)

### Changed
- A bot's name may have spaces, such as "Shop helper". Its @handle drops them (@ShopHelper); the name as typed finds the bot too, and the New bot form shows the handle under the name. Names without spaces and their handles stay exactly as they were. Two bots in one space can't answer to the same handle (#1469)

### Fixed
- A bot that reads a file you sent no longer posts it back into the chat as a new "Made with kwnt_tools" file. When memory search finds notes by their words, a note it finds only by meaning now needs a much closer match, so fewer unrelated notes come back (#1464)
- When Pocket apps are off, the message a bot or a guest page gets names the page that has the switch: Settings › All spaces › Bots on their own (#1468)
- A quiz's guest page says "Sam won with 1 point" for a 1-point winner, not "1 points", and its join page no longer says "Hosted with Quizmaster" when no host name is set (#1466)
- A hand-off whose model request fails with a provider error that doesn't fail over (such as a 400) now ends as failed, with the error in the chat and a Retry button, instead of finishing as a normal reply that passed review and showed "Checked" and "Verified" (#1481, fixes #1480)

## [Mac 0.10.0] - 2026-11-30

kwant 0.10.0: Pocket apps on by default, so guests can join your quizzes and Secret Santas from their phones, a Pocket apps switch in Settings › All spaces › Bots on their own, a sixth ready-made team, Local services, with ready-made teams now built from packs, a Retry button on a failed hand-off in the Inbox, so the result still reaches the chat that asked, Telegram approval requests that say what the bot wants to do in plain words and tool rows that say “Saved a note: …” with the note's words instead of “memory add · kwnt_tools”.

### Added
- Settings › All spaces › Bots on their own has a **Pocket apps** switch, right after “Bots can use their own tools”. Off, guests can't join and bots can't make pocket apps; turning it off while pocket apps are open says how many guests can't play, and a kit list set through the API shows which kits are on, with **Turn all on** (#1453)
- A sixth ready-made team, **Local services**: FrontDesk takes enquiries and booking requests from your inbox, Bookings keeps the booking list with a reminder the day before, and Reviews drafts replies to reviews. It asks for your business name, what you sell and your area; its three routines start paused, and it never changes prices, offers refunds or discounts, or sends anything to a customer without your OK. Ready-made teams are now packs (`packs/<id>/`), and `kwnt pack check <dir>` checks one (#1093)
- A hand-off that failed or was interrupted now has a Retry button in the Inbox: it runs the hand-off again and the result goes back to the chat that asked. In the hand-off's own thread, Retry does the same instead of only sending the message again (#1426)

### Changed
- Pocket apps are on by default: guests join your quizzes, Secret Santas and other pocket apps from their phones, with no account, and bots can make them. **Upgrading:** an install that never set Pocket apps gets them on at 0.10.0; a stored off or kit list is kept. Turn them off in Settings › All spaces › Bots on their own, or with `POST /api/settings {"pocket_apps":"off"}`. The guest port opens only while a pocket app exists and closes after the last one is deleted (#1451)
- When a bot saves or updates a note, its tool row now says “Saved a note: “Never post on Sundays”” (or “Updated a note”, “Tried to save a note” when it failed) instead of “memory add · kwnt_tools”, and a reply whose only work was saving notes reads Done without a “Not checked” warning (#1447)

### Fixed
- A Telegram approval request now names a known tool in plain words ("Concierge wants to send a message on Slack.", "Browser wants to use the browser."), the same words as the phone notification, instead of its internal tool and server names (#1434)

## [Mac 0.9.62] - 2026-11-30

kwant 0.9.62: a Say why box that grows with your words, and plain answers without a “Not checked” warning, checkpoint clean-up that keeps every task's newest good run when the 2 GB store is full, hand-off results that are saved on a second try instead of going missing from the lead's chat, a sidebar line that says "Back 16:42 · usage limit" instead of looking free, an Inbox that shows a finished team job as one Done row, with its hand-offs listed inside it, approval notifications that say what the bot wants to do, a “✕ You said no” line that stays in the chat after you deny a request, with the words you gave, and a reply that no longer calls your own no a failed step, a hand-off card that says a usage limit stopped it and where Retry sends the result, with reset times on your clock, an Inbox subtitle that names the questions still waiting on you instead of saying “Nothing new” above them, space documents that every bot can read and quote, and price lists added as a CSV and ffmpeg built into the Docker image and the Mac app, so bots can read videos with nothing extra to install.

### Added
- Every bot can now read and quote its space's documents, including bots on an API engine that have no shell, through a new read-only space_docs tool (list, read and cite), and a space's Documents now take .csv files such as a price list (#1448)
- The Docker image and the Mac app now include FFmpeg 9.0.3 (LGPL 2.1 or later, licence shipped with them), so bots can read videos without you installing ffmpeg; the Mac app uses its own copy first (it doesn't decode AV1), and the .deb now recommends ffmpeg (#1449)

### Changed
- In the Inbox, a finished team job is now one Done row: its teammates' finished hand-offs are listed under "Hand-offs" in the job's details, each with Open to go to that thread, instead of each getting a Done row of its own, so the job's "Not checked" note shows once (#1422)
- When you deny a bot's request, the chat now keeps a line “✕ You said no”, with the words you gave if any, the way an Allow leaves “✓ You allowed once”. A reply whose only stopped step is your own no now says “you said no to 1 step” instead of “a step failed” (#1431)

### Fixed
- The Say why box on an approval now grows with your words (up to 4 lines on a phone, 2 in the desktop row) instead of hiding them in one line, and a plain answer that claimed nothing no longer shows “Not checked: nothing verified this result.”; a reply with a Done: line and no check keeps the warning (#1437)
- When the checkpoint store goes over its 2 GB total, the clean-up no longer deletes a quiet task's newest good run (and the checkpoint it started from) to make room for a busy one, so that task keeps its clean copy and its “has a run” state (#1441)
- When saving a hand-off's result card fails (for example while the database is busy), kwant now tries once more without ever posting it twice, and logs the error, so the result no longer goes missing from the lead's chat without a word (#1439)
- A bot whose only work is waiting for a usage limit no longer looks free in the sidebar: its line says "Back 16:42 · usage limit" (a day or date when the reset is later, "Waits for the usage limit" when the time isn't known) and its dot shows Queued (#1374)
- An approval notification now says what the bot wants to do in plain words ("Writer wants to click “Pay €60”. This looks like a payment: a “pay” button.") instead of the tool's internal mcp__ name (#1428)
- A hand-off that a usage limit stopped now says so on its card ("Stopped: Researcher hit a usage limit. Retry sends it again and the result goes back to Assistant.") instead of "didn't pass its checks", and out-of-usage notices give the reset time on your clock (#1430)
- With questions still waiting on you, the Inbox subtitle no longer says “Nothing new since you last looked”; it now reads “2 waiting on you · nothing new since you looked”, the same number as the Needs you heading under it (#1443)

## [Mac 0.9.61] - 2026-11-29

kwant 0.9.61: a bot line that says when the AI has gone quiet, a retry notice that says "in about 3 days" instead of "in about 65 h", phone fixes: notices above the message box, photo previews, a thread row that steps aside for the keyboard, one setup card per chat, question notifications that show the question in the title and the choices first, a “Find a note” box in a bot's Memory tab, with a note you just edited listed right under the pinned ones and shared facts that other bots use only once you confirm them.

### Added
- A bot's Memory tab has a “Find a note” box once it holds more than 8 notes; Escape or × shows every note again. A note you just edited now sits right under your pinned notes instead of at the bottom (#1446)

### Changed
- A usage-limit retry notice for a wait of 48 hours or more gives it in days ("in about 3 days") instead of hours ("in about 65 h"); shorter waits read as before (#1379)
- A question notification now puts the question in its title ("Researcher asks: How much a night for the hotel?") and the choices first in its body ("€20 / €30 / No limit"), so you can answer from a collapsed notification; the "still waiting on you" reminder leads with the choices too (#1436)

### Fixed
- When the AI behind a busy bot sends nothing for 3 minutes, the bot's line in the sidebar says "No word from Claude · <time>" (the engine's name, or "the AI") instead of still saying it is working; a running tool or a hand-off still gets 5 minutes, and the 15-minute Inbox note is unchanged (#1368)
- On a phone, notices sit just above the message box instead of covering it, an attached photo shows a small preview, and the thread's Stop and Archive row steps aside while the keyboard is up. A chat shows only the newest setup card instead of one per failed message, and the phone guide says to open "kwant" from the Home Screen (#1435)
- A fact a bot proposes for its team or space now stays with that bot until you confirm it, and you get a notification (“ShopHelper: wants everyone to know”); before, other bots could already quote it (#1445)

## [Mac 0.9.60] - 2026-11-29

kwant 0.9.60: a chat that says it waits for your answer once, not twice, a hand-off card that says it waits for the usage limit, and a retry time on your own clock, a "for <job> · <lead>" line under a teammate's question in the Inbox, and Done times that match when the result came and notifications that say who got a task a lead handed on by @mention.

### Fixed
- While a bot waits for your answer, the chat says so once: the Needs-you strip carries the question with Go to the question, a Stop ("Stop team" in a team chat) and, in a team chat, where the team is; the separate waiting banner above it is no longer drawn. A thread keeps only its header Stop (#1367)
- When a hand-off hits a usage limit, its card in the lead's chat says "<bot> waits for the usage limit · back 16:42" with a clock instead of "working on it", and the retry notice gives the time on your clock ("at 16:42", "tomorrow at 09:10") instead of UTC (#1370)
- A teammate's question in the Inbox now names the job and lead it belongs to ("for Compare three caterers · Planner"), and a result that came after the person answered shows the time it arrived instead of the time the question was asked (#1372)
- When a team lead hands work on by @mentioning a teammate in its reply, the notification now says who got the task ("Lead handed “Find three caterers” to Researcher") instead of "Lead replied"; a reply whose @mention hands nothing on still says "replied" (#1380)

## [Mac 0.9.59] - 2026-11-28

kwant 0.9.59: teammate cards that say when they still need your answer, a bot status that says how the last turn ended, one lead reply and one notification per teammate result, a signed-in account on a usage limit still counts as signed in and notifications that say what a bot asked or did.

### Added
- The bot status (GET /api/bots/status and the bot_status push) says how each bot's last turn ended, completed, failed or cancelled, as last_outcome beside last_finished_at; like that time it is kept in memory and clears on restart (#1353)

### Changed
- Notifications now say what happened: a bot's question shows the question and its choices, a lead that only handed work on says who got the task instead of "replied", and a teammate that is blocked says so with its reason (#1365)

### Fixed
- A teammate's card in your chat no longer says it finished while the teammate still waits for your answer: it reads "<name> needs your answer to finish" in amber with a Go to it button, and turns green again once you answer (#1357)
- In a team job, the lead now posts one reply and sends one notification for each teammate result, instead of repeating the same reply two or three times in the same second; its review check stays a short line with no notification, and a reminder to review comes at most once, after 2 minutes (#1358)
- When a signed-in account hits a usage limit, kwant no longer acts as if you have no account: the footer keeps the account as signed in, the header doesn't say "no account yet", no Getting started banner appears and bots don't show "Can't run"; the waiting turn still retries when the limit resets (#1360)

## [Mac 0.9.58] - 2026-11-27

kwant 0.9.58: plain bot replies, no blank page after deleting a bot, a one-click Railway card on kwant.si, member bots' requests show in team chats, clearer small avatars and the perk-up on send is back.

### Added
- kwant.si has a Deploy on Railway card: run kwant in the cloud in one click, no server needed (#1343)

### Changed
- Bot replies are plain text on the page again, with a thin line in the bot's avatar colour beside them to show who is talking. Coloured boxes now only mean something needs you: an error, a warning, a stopped reply or a question. Your own messages and guests' keep their bubbles (#1330)

### Fixed
- Deleting a bot that belongs to a team no longer turns the whole page blank until you refresh. If that bot's own chat was open, you move to #general (or the next chat left), and if a page ever hits an error it now shows a short note and a Reload button instead of going white (#1337)
- In a team chat, an approval request from a bot that is a member (not the lead) now shows in that chat, because kwant reads the chat's member list as a list of bots (#1349)
- On small avatars (the sidebar, chat headers and phone replies), the mood, status and model marks now sit on the avatar's corner instead of covering its face, and only each bot's newest reply shows its mood (#1351)
- When you send a bot a message in a direct chat, its avatar perks up again (wide eyes and a small hop) before it starts thinking; the thinking blink used to cut it off (#1354)

## [Mac 0.9.57] - 2026-11-27

kwant 0.9.57: living bot avatars.

### Added
- **Your bots come alive.** A bot's avatar now has a face for each mood, so you can see at a glance whether it is working, finished or needs you; only the newest reply shows the mood. In the sidebar, the chat header and a bot's home, avatars blink and glance around now and then, and look your way when you point at their row. A bot perks up when you message it, hops to say hello when it joins a space and hops once as its reply lands. Saving a new icon or colour in Space settings plays a short shine on that space's tile in the rail. With reduced motion on, nothing moves and only the faces change (#1287)

## [Mac 0.9.56] - 2026-11-27

kwant 0.9.56: a time on every chat row.

### Changed
- Your own messages and the reply that is still being written now show their time too, in the same place and format as a finished reply's (#1281)

## [Mac 0.9.55] - 2026-11-26

kwant 0.9.55: bots use their tools at a sign-in page, Open Tools on a step that needs a fix, less memory at idle, the full tool directory, no browser start stall, the chat holds your place while you read and reply bubbles in each bot's colour.

### Changed
- A step that needs a fix in Tools says "needs you in Tools" on its card, the strip, the Inbox and the sidebar, and its Open Tools button opens that server's row in Tools (#1264)
- Each bot's reply bubble now has a dark tint of its avatar's colour, so in a team chat you can tell at a glance which bot is talking (#1273)

### Fixed
- When a bot hits a sign-in page for a site its tools already cover, it uses those tools instead of asking you to sign in in the browser; if the secret saved for those tools is rejected, kwant asks you to fix it in Tools (#1262)
- kwant no longer loads the Find a tool directory at startup; it syncs on your first search, so the app idles on less memory (#1265)
- Find a tool keeps its copy of the MCP directory on disk instead of in memory, so it is no longer cut off at 60,000 servers (#1268)
- The bot browser no longer stalls about 8 seconds on some starts; a reply from a page that already closed is dropped instead of waited for (#1266)
- While you scroll up to read, the chat no longer jumps: only your own scrolling or a jump you press moves it, and it follows new replies again once you reach the bottom, send, or press jump to latest (#1270)

## [Mac 0.9.54] - 2026-11-26

kwant 0.9.54: your first bot opens #general, Get started names your real starter bots, one hello for a hello, the README names the real starter bots, 24 space icons with a holo pick and no dead "From this reply" label.

### Added
- The space icon picker in New space and Space settings has 24 pixel icons instead of 8 (shop, code, mail, music, coffee, pets and more), the icon you pick gets a holographic edge, and arrow keys move between icons (#1225)

### Changed
- A space's first bot opens #general, as the Get started checklist says, instead of the bot's own chat; later bots still open their own chat, and on a phone a fresh main space opens #general while Get started is there (#1217)

### Fixed
- Get started in your main space names the starter bots you actually have (Assistant, Researcher and Writer on a fresh install) instead of Architect, TechLead and DevOps (#1223)
- Saying hi to a team ("hi team!", "hey folks", "bye y'all") counts as small talk, so you get one short hello instead of a reply from every bot (#1222)
- The README says a fresh install starts with the @helpers team in #general (Assistant, Researcher and Writer), not Architect, TechLead and DevOps; a test keeps it in line with the real starter bots (#1218)
- Charts and tables made from a bot's reply no longer show a "From this reply" label that looked like a button but did nothing; when the numbers come from task checks or an attachment, a quiet line still says so (#1261)

## [Mac 0.9.53] - 2026-11-26

kwant 0.9.53: restarts keep programs your bots left running, no double messages in Telegram, a shorter sidebar, Dev mode's grid out from behind your messages, /api/health shows whether routines are still being checked, /api/health and the log name a scheduler step that runs too long, plain words in the chat, pushes and the Mac menu, easier-to-read routine labels, one reply to a hello and steps that say what each command did.

### Added
- /api/health has a new "scheduler" field with the time of the last finished pass of the loop that runs routines, follow-ups and parked work, and "stale": true when it hasn't finished one in 90 s; the server logs a warning then too, and "status" and HTTP 200 are unchanged (#1210)
- /api/health's "scheduler" field now also shows which step of the routines loop is running and since when ("step", "step_started_at"), and the server log names a step that runs longer than 60 s, then logs once more when it ends (#1212)

### Changed
- The systemd unit in the README, the install docs and install.sh now sets KillMode=process, so restarting or updating kwant on Linux no longer stops programs a bot left running in the background; `systemctl status kwnt` lists them and `kill <pid>` stops one (#1206)
- The sidebar's top block shows Search, Inbox and Routines; Mission board, Idea jar and Parallel Universe sit under a closed More and move up once you open them in that space, or while the Idea jar has ideas ready (#1207)
- Dev mode's blueprint grid now stays at the edges of the chat pane and fades out before your messages, so no lines run behind text; phones don't show it (#1209)
- The chat no longer shows a "Running on … tier" line (it goes to the server log; Details still shows the model), and pushes, the Mac menu and the terminal say "kwant" instead of "kwant bots" (#1195)
- The routine form's labels and hints are a little larger and easier to read, and the Done button in the Needs you strip now says "Needs you" to screen readers, as the screen does (#1213)
- Steps say what each command did ("Checking git status", "Reading shop.toml", "Fetching shop.example.com") instead of "Running a command"; built-in tools such as ToolSearch read in words, and the working line under the composer no longer shows a raw command (#1224)

### Fixed
- A Telegram message whose answer got lost after sending (a timeout, a dropped connection or a Telegram server error) is no longer sent a second time, so replies and question cards don't show up twice; a message that never left still retries (#1208)
- Saying hi, thanks or goodbye to a team gets one reply back instead of hand-offs to every bot that reply names; a go-ahead such as "ok, go ahead" still hands work on (#1215)

## [Mac 0.9.52] - 2026-11-25

kwant 0.9.52: one working scene instead of a strip and a steps card, plain words for AIs and AI use, plain words on the sign-in, team and update screens, a shorter New routine form, plain words in the folder picker and the thinking note, silent stops show up in Needs you, four short Settings pages and "AI" instead of "engine" on the New bot form.

### Changed
- While a bot works, the chat shows one thing: the bot at its laptop saying what it's doing, with the time, a step count and its steps one tap away, instead of a separate working strip and steps card (#1192)
- Settings, the AI picker, the New bot form and the usage panel now say "AI", "kwant picks" and "AI use" instead of Laya, engine and fresh tokens (#1196)
- The sign-in, team, update and phone-app screens now say "kwant", "Team folder" and "your team of AI bots" instead of "kwant bots", "Team Workspace" and Laya (#1197)
- A new routine asks for a name, what to do and when; the bot and where it posts sit on one line under it, with Change to pick others (#1200)
- The folder picker on Mac and Linux asks for "a folder on this computer for your team" instead of "Select Team Workspace Folder", and the thinking note says "This AI" instead of "This engine" (#1201)
- Settings › All spaces is split into four short pages, General, Bots on their own, Usage and Notifications, with one Save, and Find a setting looks across all four (#1204)
- The New bot form, the steps list and Apps & accounts now say "AI" instead of "engine" (#1205)

### Fixed
- When kwant stops a reply because the bot went silent too long, it now also shows up once in Needs you, so you see it was stopped (#1202)

## [Mac 0.9.51] - 2026-11-25

kwant 0.9.51: a grey Retried on steps the bot recovered from, a Stopped line in the chat when you press Stop, one line that says which bot answers, Telegram that still gets every question and approval when kwant is busy, push and webhook notices that still say a bot waits for you when kwant is busy, a New bot form that asks for a name and a job, space icons drawn in kwant's pixel style, a chat that stops saying "getting started" once the reply has ended, a Connect sheet that ticks every bot in the space for you, a Skip to conversation link and cleaner keyboard paths and Mistral as an AI you connect with your own key.

### Added
- Mistral is now one of the AIs you can connect: paste your own Mistral API key in Get started or Settings, and bots can run on Mistral Small, Medium or Large, paid per use on your Mistral account (#1132)

### Changed
- A step the bot recovered from says Retried in grey instead of Failed in red; command steps say what they did in plain words, and the exact command is one tap away under Show command (#1175)
- When you ask a team, the big router card is now one line that says which bot got your message and why; Who else shows the other bots that could answer (#1180)
- The New bot form now asks only for a name and what the bot should do; the avatar follows the job, and persona, model, personality and the rest are under More options (#1188)
- Space icons are now drawn in kwant's pixel style, in each space's own colour, in the sidebar, the space switcher and both icon pickers; stored icons stay as they are (#1189)
- Connecting an app for the first time now ticks every bot in the space, turned on; Choose bots lets you pick fewer (#1191)

### Fixed
- Pressing Stop now leaves a short "Stopped" line in the chat, with the steps the bot had taken, so a stopped question no longer looks answered (#1178)
- Telegram no longer misses a bot's question or approval, or leaves live buttons on a closed card, when kwant gets busy (#1185)
- When the server was busy, a push or webhook notice that a bot waits for your approval could be lost; it is now sent once kwant catches up (#1187)
- A chat no longer stays on "getting started" after the app missed the end of a reply; the app catches up when it reconnects, and a bot stuck for minutes is stopped with a short line saying so (#1181)
- Keyboard and screen-reader users can skip past the sidebar to the conversation; sidebar rows are one button each, long code blocks can be reached with the keyboard, and the app behind New bot can't be clicked while it is open (#1186)

## [Mac 0.9.50] - 2026-11-25

kwant 0.9.50: your sent message showing right away on your other open screens and a smaller message box, with one chip that shows who answers.

### Changed
- The message box takes less room: one Answers chip shows who answers and opens the member list, the tip line goes after your first message, and suggestions stay hidden while a bot replies (#1173)

### Fixed
- A message you send now shows at once on your other open screens, not when the bot's turn ends (#1172)

## [Mac 0.9.49] - 2026-11-24

kwant 0.9.49: two chat fixes: no blank strip above the message box after you accept a request, and a long new message landing in view.

### Fixed
- After you accept a request in a chat, the message box moves back under the last message instead of leaving a blank strip, and a long message that arrives while you're at the bottom now lands in view (#1166)

## [Mac 0.9.48] - 2026-11-24

kwant 0.9.48: a History button on a routine's row in a chat that opens its History in Routines, "Answered later" on a routine run you answered after it stopped to ask and a Run again button on a failed routine's Needs-you card and Inbox row, and Open routine on its notice.

### Added
- A routine's row in a chat now has a History button next to Show, which opens Routines on that routine with its History open; on a phone it shows as an icon (#1128)
- A routine run that stopped to ask you something now reads "Answered later" in Routines once you answer, on the card, in the chat or in Telegram; a dismissed question leaves it as it was (#1125)
- A failed routine run now has "Run again" on its Needs-you card and its Inbox row, which starts the routine right there, and the "Routine failed" notice has "Open routine", which opens Routines on it (#1121)

## [Mac 0.9.47] - 2026-11-24

kwant 0.9.47: a "Sign in again" that opens the connection that needs it, suggested-connection cards that show their real state, a Connect sheet that names the app, not its code name, a failed routine that tells you once and labels its automatic retries, a routine whose question nobody answered that says it needs you instead of OK, routine runs in the Inbox that carry their routine's id, a failed routine's Inbox row that shows the bot's own words instead of the raw tool error, a routine's chat card that shows the routine as it is now, not as it was made, Routines with a plain Paused pill for a paused routine and full-size tap targets on a phone and Inbox routine rows without stray ** marks, which open the thread the routine posts in.

### Added
- Routine runs in the Inbox and the away summary (GET /api/inbox and GET /api/away) now carry routine_id, so an app can run that routine again (#1114)

### Changed
- "Sign in again" on a connection's line in a chat or in the Inbox now opens Settings › Apps & accounts › Advanced on that connection's row, lit and focused, with its own "Sign in again" button; the action has one name everywhere ("Sign in again", or "Connect again" for app accounts). (#1092)

### Fixed
- The card for a connection a bot suggested now shows the server's real state after a reload, on another device or once Settings closes: ready, needs sign-in, or "Removed in Settings". (#1096)
- Connecting an app a bot suggested opens a sheet that uses the app's name, such as "Google Search Console", instead of its internal code name (#1105)
- When a routine fails and kwant retries it on its own, History labels those runs "Retried automatically" instead of "Run now", and you get one notice instead of one per try (#1111)
- A routine whose bot asked you something that nobody answered in time no longer counts as OK: History reads "Needed your answer, didn’t finish" and the question waits in Needs you (#1112)
- A failed routine run's row in the Inbox and the away summary now shows the bot's reply about the failure instead of the raw tool error; the raw error still shows when the bot said nothing (#1118)
- The chat card that made a routine now shows the routine as it is now: its current time and next run, "Paused" with Resume once it's paused, and a plain note once it's deleted (#1116)
- In Routines, a paused routine's pill now reads "Paused" instead of a green OK, with its last result in the "last ran" line, and on a phone the on/off switch and "Open result" are 44 px tap targets (#1120)
- Routine rows in the Inbox no longer show stray ** bold marks in their summary, and a routine that posts in a thread now opens that thread from its Inbox row and its failure notice (#1123)

## [Mac 0.9.46] - 2026-11-23

kwant 0.9.46: chats that carry on once you sign in again.

### Changed
- Signing in again to a connection now closes its open "needs you" lines for every bot ("It works again.") and each chat it stopped carries on once by itself; the first connect of a server a bot suggested carries that chat on, and deleting a connection closes its open lines as "Removed." (#1089)

## [Mac 0.9.45] - 2026-11-23

kwant 0.9.45: goal notices that say who fixed them.

### Fixed
- When a bot's fix brings a broken goal back, the recovered notice now says so ("{bot}'s fix worked; its checks pass again.") instead of "Its checks pass again. Nothing else to do.", and a broken goal's notice gives the time it first failed, the same time its row shows (#1082)

## [Mac 0.9.44] - 2026-11-23

kwant 0.9.44: goal drafts that say why they failed.

### Fixed
- When a bot can't draft a goal's checks, the Mission board now says why (for example "check 1: spec.url must start with http:// or https://") and offers Write the checks yourself, which opens the form with your words still in it, instead of saying "is drafting checks" for up to ten minutes (#1067)

## [Mac 0.9.43] - 2026-11-22

kwant 0.9.43: goals that need you in the Inbox, Fix tasks checked against the goal's own test, goal alerts that keep coming after the first incident, a build switch that leaves updates to the package manager, a goal heartbeat that fills in with every check, a goal timeline in plain words, one-tap Show details on a phone, board links that open the board on a phone, goals that say why no fix is tried and goal notices that open the goal.

### Changed
- Package-manager builds can turn off the update check: kwnt built with the no-update-check feature never looks for a new release, just as with KWNT_UPDATE_CHECK=off, because the package manager updates it; the Homebrew formula builds with it and needs openssl@4 on Linux instead of openssl@3 (#1054)
- A goal's timeline now says what happened in plain words and names the bot, such as "Patch couldn't finish looking into it", "First check: OK", "Broke: HTTP status = 200 (it saw 502)" and "Told you it broke"; quoted reports drop their markdown, and "fix ready, waiting for your OK" shows only once the fix really waits for you (#1056)
- Package-manager builds can turn off the update check: `cargo install --features no-update-check` makes the server report updates off, exactly as `KWNT_UPDATE_CHECK=off` does, so it never looks for a new release (the package manager updates kwant). The Homebrew formula builds with it and needs `openssl@4` on Linux instead of `openssl@3` (#1054)

### Fixed
- A goal that needs you, such as one whose fix is waiting for your OK, now shows under Needs you in the Inbox with the reason on a second line, and tapping it opens the goal on the Mission board; the board's "Waiting on you" now counts goals as well as tasks, so it agrees with "Goals · N needs you" (#1045)
- A goal's Fix task now has to pass what the goal itself checks (the same status code, the same text on the page, a command that exits 0, the same file), so a Fix can no longer pass on a weaker test such as any 2xx answer; checks a Fix can't run, like response time, are left to the goal's own re-check (#1047)
- A goal that breaks again the same day still tells you: the limit of three alerts a day now counts only "it broke" alerts, so a question that needs your decision, and "OK again" after a break you were told about, always go out, with an overall cap of 12 goal alerts a day (#1048)
- A goal's heartbeat now fills in with one square per check, so a healthy goal reads "3/3 ok · Steady" on its row and in its drawer; the drawer's heartbeat no longer overlaps the schedule, and the timeline no longer fills up with hourly "Checked" lines (#1051)
- On a phone, Show details on an approval opens on the first tap while you are typing; before, leaving keyboard mode moved the button mid-tap and it took a second tap (#1060)
- On a phone, a link to the Mission board, Parallel Universe or Dev desk opens that page; before, a phone with no chat open yet showed the chat list instead (#1064)
- A goal whose checks no fix can be tested against now moves to Needs you once, with the reason "no fix can be tested against its checks", instead of sitting broken with no fix and no word (#1059)
- A tap on a goal notice now opens that goal on the Mission board, with its details open, instead of the bot's empty chat (#1065)

## [Mac 0.9.42] - 2026-11-22

kwant 0.9.42: formatted answers in Done while you were away, blocked solo bots under Needs you, search opens the thread, quick typing in long chats, a Working block in the sidebar, earlier messages in long chats, scripts given an address ask first, matching threads first in search, one report after a Stop, busy bots first on a space's home, project scripts given an address ask first, Done rows show what was done first, approval alerts say what the bot wants to do, restart notes name the cut-off step in plain words, steps read the same in the app, alerts and Telegram, long chats open faster and a stopped job's Inbox row names your request.

### Added
- On a computer, the sidebar shows the bots that are working in a Working block right under Needs you, up to 3 with a link to the rest (#1025)

### Changed
- On a space's home, bots that need you or are working move to the front of the row and the big faces, with a small amber (needs you) or violet (working) dot, instead of hiding in "+N more" (#1035)
- In the Inbox, a Done row that wasn't checked now shows just what was done, without "Not checked" in front, so Checked rows stand out; a screen reader still hears "Not checked" and the open row still says it (#1042)
- A phone alert or Telegram message asking you to approve a step now says what the bot wants to do, like "run a command" or "change a file", instead of a tool name like Bash; the phone alert adds the bot's own line about the step, with keys masked, and Telegram never shows it (#1019)
- When kwant restarts mid-reply, the chat note and the Needs you item say the cut-off step in plain words, like "in the middle of running a command" or "sending a message on Slack", instead of a tool id; a step that only read things says so, and the bot carries on (#1028)
- A chat with hundreds of messages opens faster: each message draws only the picture its window width shows, rows out of view wait to be drawn, and a narrow window now opens right at the newest message instead of short of it (#1036)
- In the Inbox, a job that stopped is now titled with the request you gave it, with the reason it stopped on the line under it, so you can tell which job needs you; with no request to show, the row stays as before (#1022)

### Fixed
- In the Inbox's "Done while you were away", a finished job's answer now shows its tables, lists and links formatted, with its line breaks kept, instead of raw Markdown; a job done by one bot shows that bot's name instead of "1 bot", and "What <bot> did" when nothing was handed on; and a stopped reply with a Retry button says "Retry in the chat sends your message again." once, by the button (#1010)
- A single bot whose reply ends with a "Blocked: …" line now shows under Needs you in the Inbox, with that line as the row's title, and gets the usual reminder a day later; it clears when you write in that chat (#1013)
- Search now finds your messages inside a bot's threads: hits are grouped under the bot and the thread's title ("Ledger · 2025 tax return"), and clicking one opens that thread with the message highlighted, instead of "That chat no longer exists." (#1018, #1016)
- Typing in a long chat no longer redraws every message on each key, so letters show up as fast as in a short chat (about 7-12 ms a key instead of about 45 ms in a 100-message chat) (#1017)
- A long chat no longer stops at its newest 100 messages: scrolling up loads the earlier ones and keeps your place, and a line marks where the chat starts (#1026)
- In Ask only when risky, a bot's script given an email address or a web address that isn't this computer now asks first, and the card names the address; local addresses and file names with an @ still run (#1029)
- Search lists a thread whose title matches what you typed first, so searching "tax" shows the "2025 tax return" thread above older one-line mentions, and Enter opens it (#1031)
- When a teammate's result lands just as you stop another teammate, or as a task waiting on it starts, the lead now reports back once instead of twice (#1032)
- In Ask only when risky, a project script started with npm, pnpm, yarn, bun, uv, poetry, cargo, go, dotnet, gradle, mvn or make now asks before it is given an email or web address, as a bot's own script already did; a local address under /api/ asks too, since it may reach kwnt's own server (#1038)
- The approval card, the working strip, phone alerts, Telegram and restart notes now name a step the same way: built-in Read, Write, Edit and MultiEdit read as reading, writing or changing a file, and browser tools read as the browser, not a tool name (#1041)

## [Mac 0.9.41] - 2026-11-22

kwant 0.9.41: "Done while you were away" for a single bot's job, away notifications that say when a bot stopped or is blocked and a clear reply when your AI provider can't be reached.

### Changed
- An approval card now shows folders in your home as ~/… (hover for the full path), and Allow once leaves a short line in the chat where the bot asked, such as "Drafter wanted to run a command · ✓ You allowed once" (#1002)

### Fixed
- The Inbox's "Done while you were away" now lists a single bot's finished job (a reply that ends "Done: …"), not only a team's, and each row is titled with the request it answered instead of your newest message that day (#1009)
- When you're away, a bot whose turn fails in your own chat now sends a notification that it stopped (not when it retries by itself after a usage limit), a reply that ends "Blocked: …" sends "<bot> is blocked" with the reason instead of "<bot> replied", and a reply that ends "Done: …" says what was done; Telegram treats stopped and blocked like other stuck work, and notification settings gain an "A bot stopped or is blocked" switch (#1005)
- When kwant can't reach the model's server at all (no internet, or a proxy in the way), the reply now says "⚠️ Couldn't reach Anthropic from this computer. Check the internet connection (or proxy), then send again." with the provider's name, instead of "The model request failed: connection failed"; rejected keys, timeouts and Custom API accounts read as before (#1000)
- When kwant installs uv for the Laya router and the download fails, the Install uv step now fails with curl's own error instead of showing as done and failing at the next step (#999)
- When a lead hands work to a teammate, its "Delegated to …" card, and the card for a follow-up to that teammate, now shows in the team chat right away instead of only after a reload (#1006)

## [Mac 0.9.40] - 2026-11-22

kwant 0.9.40: a Get started step that says when an AI download fails and a Connect button on a bot's app suggestion.

### Changed
- New ready-made teams' instructions now speak to you directly ("you" and "we", with a "Never without you" list), and each teammate's persona starts with its own name and role; teams you already made keep their text (#991)

### Fixed
- In Get started, a failed Claude or Grok download now stops the step with "Couldn't get Claude ready." and Try again instead of spinning, and an install that still leaves no working CLI says so (#995)
- When a bot suggests connecting an app such as Gmail, its card's button now reads "Connect Gmail" and opens Settings > Apps & accounts with that app's Connect sheet open and the bot already ticked, instead of Advanced; the card says "Connected." once it is (#997)
- In Get started > Use an API key, Add account now stays off until you paste a key, so no keyless account is made; the account is named after the provider and made the default, and a setup that stalls for 20 seconds offers Try again (#998)
- When you rename a bot or the handle of a suggested team (such as Coding) before creating it, the new names now reach the bots' instructions, skills and team rules too, as they already do for ready-made teams (#992)

## [Mac 0.9.39] - 2026-11-22

kwant 0.9.39: a sales step that waits for a real answer and ready-made teams that come straight back after Undo.

### Fixed
- In a ready-made Sales team, "Tell the team what you sell" is now ticked only once you answer it: a line starting "What we sell:" with your answer after it, not any first message or a suggested question (#986)
- After you undo a ready-made team, its tile comes straight back so you can make it again, and a taken team handle is flagged before you press Create (#988)
- When you rename a bot or the team handle before creating a ready-made team, the new names now reach the bots' instructions, skills and routine too, so no text still points at the old name (#984)
- When a teammate's reply hands over to another bot, its words keep their author's name until the next bot starts (#987)

## [Mac 0.9.38] - 2026-11-21

kwant 0.9.38: one card per handoff, results that say when a teammate switched accounts and a stopped summary that stays stopped after a restart.

### Fixed
- When a teammate waits on another before it starts, its handoff card now shows once in the chat, with a short line when its work begins, instead of a second card (#974)
- In a team chat, a teammate's result now says when it ran on another account after running out of usage or being signed out: a small "on Work Claude" next to "Result from", with the reason when you point at it (#975, #979)
- When you stop the lead's summary of the team's work, it now stays stopped after kwant restarts: the lead no longer starts reviewing the hand-offs on its own once kwant is back (#982)
- During a handoff the band's Stop button and the composer's stop button now just say Stop, and a team discussion shows its turn as "turn 2, up to 4" instead of "turn 2 of 4" (#981)

## [Mac 0.9.37] - 2026-11-21

kwant 0.9.37: a Stop that stops the whole team, add-ons that wait for a busy teammate, team cards that say when a teammate waits for you and plain words when a teammate's model stops.

### Fixed
- Stop on a teammate now stops the team: nothing restarts the stopped work (no keep-going turn, no review turn after you stop the lead's summary), and a teammate that was waiting on the stopped one shows Stopped, not Failed (#970)
- Something you add while the team works now reaches the teammate: when the lead passes on a new line for a teammate that is still on a task from the same chat, it queues after that task ("Waiting for Writer to start") instead of being dropped. The same line twice is still sent once (#968)
- In a team run, a teammate waiting on you now says so on its card in the team chat ("Writer needs your OK to send an email" or "Writer asked you a question") with a "Go to it" button, instead of "Writer is working on it" (#973)
- A teammate whose model stops without answering now says so in plain words, with what to do next ("its model stopped without an answer. Try again, or switch its model."), and other driver errors lose the "Driver execution error:" prefix. The full text stays in kwant's log (#971)
- Line chart dates no longer overlap on tablets and medium-width windows: labels in the middle of the axis keep at least 8 px apart, and the first and last dates stay (#960)

## [Mac 0.9.36] - 2026-11-21

kwant 0.9.36: replies that start with the bot's own words, reply cards that never show up empty, a focus ring on the code block's Copy button, old Telegram cards cleared when you switch bots, line chart dates that don't run into each other and handoffs where the name and the words change together.

### Fixed
- Replies no longer flash an internal routing line ("Laya Router: model=…" or "Laya Team Router: Routed to …") before they start. kwant still picks the model and the bot the same way; that note now goes to kwant's log only (#959)
- A bot's reply card no longer flashes empty when a reply starts, when its first words appear, when the next bot takes over or after Allow once. The card and what is inside it now appear together (#961)
- The Copy button on code blocks now shows a focus ring when you reach it with the keyboard (#939)
- Switching kwant to another Telegram bot now clears the buttons on the cards the old bot sent, so an old tap can't approve or answer anything. kwant edits them through the old bot once, in the background (#941)
- Line chart date labels no longer run into each other at the right edge: the last date is always shown, and the label before it gives way when they would touch (#953)
- Switching kwant to another Telegram bot now clears the old bot's buttons even when Telegram asks kwant to slow down or has a short outage: kwant waits as asked and tries again (#963)
- At a handoff in a team run, the next bot's name now appears together with its own words, never over the previous bot's reply (#965)

## [Mac 0.9.35] - 2026-11-21

kwant 0.9.35: a Copy button that says when it couldn't copy, Telegram cards that lose their buttons when you unpair, phone charts with shorter date labels, no docker.exe left running after kwant is closed by force on Windows, no empty band above the banner of a paused chat and "needs you" cleared the moment you answer an approval.

### Fixed
- Copy now says when it couldn't copy, instead of always saying Copied. The Copy on a code block and under a reply show "Couldn't copy" for 2 seconds when the browser blocks the clipboard (for example on a plain http address), and the code block's Copy is easier to click on a wide screen (#937)
- Unpairing Telegram, in kwant or with /stop, now clears the buttons on cards already in the chat: an approval sent with Allow once keeps only its link to kwant, and a question says it was unpaired. A card still on its way when you unpair is cleared too (#935)
- On a phone, a line chart whose dates are all in one year shows them as month and day (09-07), so the labels have room. The tooltip, the table and screen readers keep the full date; wide charts, bar charts and mixed years are unchanged (#936)
- On Windows, closing kwant by force no longer leaves docker.exe running in the background: the short Docker commands kwant runs for its browser and sandboxes now end when kwant ends, however it ends (#943)
- On a computer, when a chat's budget is paused, the message box no longer leaves an empty band between the chat and the budget banner; the room for the "New" tag comes back once the budget clears (#944)
- Answering an approval in the chat (Allow once, Always allow or Deny) now clears its "needs you" bar and sidebar row right away, instead of a moment later; another ask still waiting in that chat keeps them (#947)

## [Mac 0.9.34] - 2026-11-21

kwant 0.9.34: long code blocks and logs that fold to 16 lines with a "Show all" button, files a bot shares that show a preview again, line charts whose last date label no longer overlaps the one before it, a sidebar that no longer shifts when you open Inbox, wide tables that fade at the edge while there is more to scroll, a composer whose New tag no longer sits on the chat and key numbers that show as tiles instead of one long line.

### Changed
- A code block or log in a reply that runs over 20 lines now shows its first 16 lines with a fade and a "Show all N lines" button; "Show less" folds it again and keeps the button in view. Copy still copies every line (#924)

### Fixed
- A CSV, TSV, Markdown or text file a bot shares in a chat shows its preview again (a table, or the text) above the download button, instead of only the button. Since 0.9.18 the preview was dropped for every real share. Files shared before this update stay as they were (#927)
- On a narrow line chart, the last date on the x axis no longer overlaps the label before it: when the last label is added off the regular spacing, the regular label just before it is dropped. Wide charts and bar charts are unchanged (#925)
- Opening Inbox no longer moves the sidebar's rows up by 2 px. The "New" count on the Inbox page is amber only when a bot is waiting on you, like the sidebar's Inbox count, and screen readers now hear which chat, team or bot is open in the sidebar (#913)
- A wide table in a reply now fades at its right edge while there are more columns to scroll to, and the fade goes once you reach the end. On a phone's comparison card, a Pros or Cons with one entry gets its + or − mark like the others (#929)
- On a computer, the "New" tag above the message box no longer sits over the chat: until you first use @, the box makes room for it, so no message or table passes under it. Phones are unchanged (#930)
- Key numbers in a reply, like revenue and orders, show as tiles again: kwant now asks bots for them as a '- **Label:** value' list, the shape it draws, instead of bare lines that ran together into one paragraph (#932)

## [Mac 0.9.33] - 2026-11-20

kwant 0.9.33: a sidebar that says "Needs you" only when a bot is waiting on you, and an Inbox count that counts a routine run once, goal drafts that reach the Mission board without a hidden card, a phone browser pane that points at Take over, a Settings "needs you" count that ignores unused accounts, a grey Inbox badge until a bot needs you, draft goal cards and board tiles that show their whole text, routine cards that say "Running" once while a run goes, a New space form without a choice you can't pick, cards you can answer the moment they appear, Telegram cards that close cleanly even while they are being sent and a browser that makes room for new pages instead of failing.

### Changed
- The sidebar heading says "Needs you" (amber, with the hand) only for a question, an approval or a failed run; when only finished work is waiting it reads "New" in grey with the Inbox icon. A finished routine run that has a review item now counts once, so the sidebar, the Inbox page and the phone tab bar show the same number (#907)

### Fixed
- Drafting a goal from the Mission board (New goal, Draft checks) no longer stops on an "Allow once" card in the bot's chat that you never saw: the draft now shows on the board, where you approve it. Other changes the bot makes in that turn still ask first (#904)
- On a phone, the idle browser pane no longer says "Enter a URL above to open a page", since phones have no address bar there: it reads "Ask a bot to open a page, or use Take over below" (or "Ask a bot to open a page" until the Take over button shows). Wide screens are unchanged (#906)
- Settings › Apps & accounts no longer shows an amber "1 needs you" for a signed-out account that no bot uses. An account counts only when a bot uses it or is pinned to it (or when no account is in use at all), and that account's row says "Used by <bot>" with an amber Sign in (#908)
- The Inbox count in the sidebar and on a phone's tab bar is amber only when a bot is waiting on you (a question, an approval or a failed run); otherwise it's grey and reads "1 new". With Inbox, the Mission board or another page open, only that page is highlighted in the sidebar, not the last chat as well (#909)
- On the Mission board, a draft goal's card now spans the row, so its title and "proposed this" line show in full (on a phone the title wraps to two lines). The drafting line no longer ends in a double period, and the "Board tasks waiting on you" tile is now "Waiting on you", which fits instead of being cut off (#914)
- While a routine runs, its card says "Running" once, in its header: the run's row in History keeps its spinner without repeating the word (screen readers still hear it). On a phone, the Run now button shows its Play icon like History, Edit and Delete (#916)
- The New space form no longer shows a "Start with" choice whose second option, "Copy bots from another space · Coming soon", could never be picked; on a phone the form now fits without scrolling (#921)
- Answering a bot's card (Allow or Deny) the instant it appears now reaches the bot: before, the answer could come back "This card expired" while the bot kept waiting for it (#923)
- A Telegram approval or question that is answered or closed in kwant while it is still being sent now gets its closing line ("Answered in kwant" or "No longer waiting") and loses its buttons, instead of keeping buttons that no longer did anything (#918)
- With several bots browsing at once, the built-in browser no longer runs out of room and fails with a download that never ends, an empty page or "browser busy": before a bot opens a new page it closes the least recently used idle bot page of any team, and if every page is in use it says plainly that the browser is full. Team pages are never closed (#910)

## [Mac 0.9.32] - 2026-11-20

kwant 0.9.32: a Point bar the hover tag no longer covers, and Point turning off once you send your picks.

### Fixed
- While Point is on, the tag naming the part under the pointer no longer covers the Point bar: when there is no room above the outline it sits below it, or inside it at the bottom left, so "Click the part you mean" stays readable. Point also turns off once you send a message with picks, and the cursor stays in the message box; a click, Esc and removing picks work as before (#891)
- Clicking a reply's quote again while the original message is still highlighted now starts the highlight over, so a second click always answers, as it already did for search hits and Go to the approval (#894)
- Saving App settings › Computer (Run Claude inside the VM, or where bots work) now asks Docker once instead of up to three times, so a save on a slow Docker answers in about 3 s instead of up to 9 s, and Run Claude inside the VM no longer shows as unavailable right after you turn it on (#895)
- Dev mode's production floor card now moves keyboard focus only after the screen shows its target, so after you save a backup command focus always lands on Back up first (and on the field or button you opened or closed), instead of now and then getting lost on a slow machine (#897)
- Keyboard focus now waits until the screen shows its target in 14 more places, so after you open a key field, allow approvals from Telegram, pick a mention, dictate or close a popover, focus lands on the right field or button instead of now and then getting lost on a slow machine (#898)
- After you take back an approval, pause a budget again, cancel a Claude sign-in, remove a coding-agent connection, a file or a hand row, focus now waits for the screen to update before it moves, so it lands on the next button (or Undo) instead of now and then getting lost when the app is busy (#900)

## [Mac 0.9.31] - 2026-11-20

kwant 0.9.31: an approval card that stays put when Go to the approval flashes it and Details' Ran on keeping its effort on one line.

### Fixed
- When Go to the approval flashes the approval card, the card no longer jumps down and back while the amber outline shows: it stays exactly where it was (#878)
- On a narrow window, Details' Ran on row keeps the effort together: "· medium effort" moves to the next line as one piece instead of breaking between its words (#884)
- Pressing Stop on a chat while a teammate's hand-off is reporting back now also stops the lead's follow-up turn; the result card still shows once (#882)
- Pressing Go to the approval again while the approval card is still flashing now starts the flash over, so a second press always answers (#889)

## [Mac 0.9.30] - 2026-11-19

kwant 0.9.30: CLI replies without a run line posing as reasoning, and their effort in Details.

### Fixed
- A reply made through a CLI (for example Claude or Codex on This machine) no longer shows its "Executed via … CLI · … [Effort: …]" line as if it were the bot's reasoning. Details keeps the effort on the Ran on row instead (for example "· medium effort"). Real reasoning still shows, and older messages are covered too (#872)
- After the idea jar hits a usage limit or its cap, it no longer starts one more take a few minutes later: the take is recorded as finished before the idea leaves its peek, so the pause and cap checks see it in time (#870)
- Details' Ran on reads "on this machine" for a reply that ran on the built-in This machine account, instead of "on the This machine account"; named accounts read as before (#873)
- When Go to the approval flashes the approval card, the amber outline now fits the card instead of running past it on a wide window (#875)
- When a teammate finishes a hand-off, the chat now reads busy until its lead picks up the result, so the lead is never started on a second review of the same hand-off in that moment (#876)
- Go to the approval, pressed from the keyboard (the "needs you" bar, the "Approval waiting" pill or Answer), now moves focus to the approval card itself, never to Allow or Deny, so a second Enter can't approve anything; a tap or click never moves focus. The "Approval waiting" pill also steps aside while the "needs you" bar already points at that approval, so there is one pointer (#869)

## [Mac 0.9.29] - 2026-11-19

kwant 0.9.29: an approval that asks once, on its own card.

### Fixed
- When a bot waits for one approval and its card's Allow once and Deny buttons are on screen, the "needs you" bar above the message box now steps aside instead of asking the same thing again. It comes back once you scroll the card away, and it stays when more than one thing is waiting (#861)

## [Mac 0.9.28] - 2026-11-19

kwant 0.9.28: a runaway command that can't take kwant down, your reason for Deny in Details and a Deploy on Railway button.

### Added
- **Your reason for Deny shows in Details.** When you deny with a reason, Details show your words with the step you stopped: on a command, as a second line under "You said no; nothing ran"; on any other card, on its own row ("You said why: ..."). Secrets in them are masked. A plain Deny reads as before (#849, #857)
- A Deploy on Railway button in the README: kwnt from the released image with a volume on /data, and the bots' private browser (#842, thanks to greqone)

### Fixed
- On Linux, when memory runs out, the system now stops the command or AI CLI a bot is running (and everything it started) before kwant itself. kwant says so in plain words: the computer ran out of memory, or something outside kwant stopped it. kwant keeps running (#852, #855)
- On a 320 px phone, Deny, Always allow and Always this session on an approval card keep each label on one line; when two don't fit side by side, the second gets its own line (chat, Away and the Inbox) (#851)
- Get started (the welcome in a new chat) now opens at its top instead of scrolled to the bottom; once the chat has a message it follows the newest one as before (#854)
- Someone new to kwant no longer sees the "Dev mode and Approvals moved to this space's settings" notice about a change they never saw; people who used kwant before still see it once. A space's Approvals setting now marks Ask only when risky as the default, the mode a new space starts on (#859)

## [Mac 0.9.27] - 2026-11-19

kwant 0.9.27: a Deny that can say why.

### Added
- **Deny can now say why.** Tap **Say why** on an approval card, type what the bot should do instead (up to 500 characters), and press Enter or the **Deny and tell** button: the call is denied and the bot that asked hears your reason right away, so it can try another way, and anything new it tries asks you again. The step still reads "You said no; nothing ran". An empty field is a plain Deny, and a plain Deny works exactly as before. Works on cards in chat, Away and the Inbox; Telegram keeps the plain Deny (#839, #840)

## [Mac 0.9.26] - 2026-11-19

kwant 0.9.26: routine runs you said no to shown in calm grey, finished steps you did for the bot that say so, home bots no longer told off for a true claim about another tool, false home claims caught before Home Assistant is tested, "You said no" only after a real Deny, steps nobody finished in time that say so, a bot browser panel that opens on the bot's own page, an address field that follows the tab you pick, one row per command you answered, step counts that match the rows in Details, an empty tab's address field that stays empty, a blocked push that says so on its own step, an address field that keeps what you type, a picked tab that leaves the bot's page alone, step summaries that wrap instead of being cut off on a phone, an address field that a page's title change leaves alone, a held push on Codex that says so on its own step, a picked tab's list entry that follows your own clicks, phone Details steps that open no taller than the rest, typed addresses that stay with their own tab, a held push on grok that says so on its own step, file steps that keep their full path, long grok tool errors shortened live, as on Claude, secrets in long tool errors hidden in full, phone step rows whose focus ring sits inside and whose paths wrap at a folder and no sign-in notes from a login word late in a long tool error.

### Fixed
- In a routine's History and on its card, a run you said no to now shows a grey **You said no** badge with **You said no to Bash; nothing ran** (with the tool's own name) under it, instead of a rose "A step failed". A run where something really broke stays rose, as before. (#794)
- Once a step the bot asked you to do is over, its row in a reply's Details and in the "What <bot> did" list reads **You did it: …**, **Cleared by itself: …**, **You said no: …** or **Asked you: …** (nobody did it in time, or it was stopped), instead of still saying "Waiting for you: …". The bot's own reason is kept exactly as it wrote it. Steps still waiting look as before. (#801)
- A bot that uses Home Assistant and other tools, and really changed something with another tool in the same reply, is no longer sent back to redo a home step when it truthfully says something like "I closed the issue." A sentence that names something in the home ("I turned off the kitchen light.") with no Home Assistant step behind it is still caught, and bots that only use Home Assistant behave exactly as before. (#800)
- On the Claude CLI engine, a Home Assistant server kwant hasn't tested yet now counts as a home server from the first message when its address (or a stdio argument) ends in Home Assistant's own /api/mcp or /mcp_server/sse path, so a bot that says "I turned off the light" without calling it is caught just as it is after a test. What a server says it is still wins over its address. (#805)
- A step now says **You said no** only when you pressed Deny. An approval card that went away with nobody answering is saved as stopped, not as your no. A routine step nobody answered in time reads **Nobody answered in time; <tool> didn't run** and still counts as a failure. A refusal you never saw reads **kwant blocked this; nothing ran**, or **Blocked before push; nothing ran** for kwant's check before a push. What the bot is told is unchanged. (#802)
- A step you didn't get to in time no longer shows as Done (#807)
- The bot browser panel opens on the bot's own newest page, without a jump while it loads (#808)
- Switching tabs in the bot browser shows the new tab's address at once, never the old one (#812)
- In Details, your answer to an approval shows on the command's own row instead of a second row (#811)
- A reply's step count no longer counts a command and your answer to it as two steps (#813)
- An empty bot browser tab no longer shows about:blank in its address field, and its title follows the tab you pick (#814)
- When kwant blocks a push, **Blocked before push; nothing ran** shows on that push's own step, never on another call of the same tool that failed on its own (#809)
- Typing in the bot browser's address field is no longer wiped every 2 seconds, and a tab you go back to shows its newest address (#819)
- A tab you pick in the bot's browser no longer overwrites the bot's own page address (#820)
- On a phone, a reply's step summary above Details wraps to two lines instead of being cut off (#821)
- A page that only changes its title, such as an unread count or a loading message, no longer wipes what you are typing in the bot browser's address field (#823)
- On Codex, a push kwnt's safety check held reads "Blocked before push; nothing ran" on its own step (#822)
- In a tab you picked in the bot's browser, the tab list follows your clicks and Back/Forward again (#824)
- On a phone, a step you can open in a reply's Details is as tall as the others (44 px, not 56) (#827)
- Text typed in the bot browser's address field stays with its own tab, and Enter shows the full https:// address (#826)
- On grok, a push kwnt's safety check held reads "Blocked before push; nothing ran" on its own step (#828)
- File steps in a reply's Details keep their full path, and kwnt run-check flags a file read or written outside the bot's folder without a card (#825)
- On grok, a very long tool error is shortened to 600 characters in the live view, as on Claude (#833)
- On a phone, a step's keyboard focus ring in a reply's Details sits inside its row, and a long file path in a file step wraps at a folder first, whichever engine ran it (Claude, Codex, grok or an MCP file tool); commands wrap as before (#832, #835, #837)

### Security
- A secret in a very long tool error is now masked in full before the error is shortened, so no part of it shows in the live view or the saved step; Codex's live tool error is now capped at 600 characters too (#836)
- A secret in a very long tool result from an API model is now masked in full before the live view shortens it to 4000 characters, and a very long tool error that mentions a login problem only after its first 600 characters no longer says you need to sign in again (#838)

## [Mac 0.9.25] - 2026-11-18

kwant 0.9.25: fold titles centred in their rows on a phone, answered approval steps that say what you chose, a no that is saved as your no, also in routines, the link you send shown as the reply's first step, no blink when the bot browser panel opens after a run, a sign-in notice that follows its own tab's page, a run check that also catches local fetches with no card and failed grok steps that say why.

### Changed
- **kwnt run-check** also lists a web fetch of this computer or your local network that ran with no approval card, since kwant asks before those (#816)

### Fixed
- On a phone, every fold (a reply's Details steps, a check's Details, a goal's Last output and the other fold-out rows) has its title in the middle of its 44 px tap row, instead of stuck to the top with an empty strip under it. The disclosure triangle stays, and desktop, tablets and phones with a mouse look exactly as before. (#791)
- Once you answer an approval card, its step in a reply's Details reads **You said OK: …** or **You said no: …**, and a card nobody answered in time reads **Asked for your OK: …**, instead of still saying "Waiting for your OK: …". The "What the bot did" list for work done while you were away reads the same way. Cards still waiting look as before, and replies saved before the update read the new way too. (#799)
- When you press Deny on an approval card, that step is now saved as declined with **You said no; nothing ran**, instead of a failed step reading "The user denied this tool call." A routine run whose step you said no to reads **You said no to Bash; nothing ran** (with the tool's own name) and counts as not done, never as ok. If something really breaks later in the same run, that failure's own reason shows instead. Refusals you never saw, such as kwant's check before a push, never say "You said no". (#792)
- When your message has a link, kwant's own opening of it before the bot starts is now the first step in the reply's Details: **Opening <host>**, with the page's title, or the reason it didn't open (such as a name that doesn't resolve). Before, a link that didn't open left nothing in Details. Old replies are unchanged. (#797)
- Opening the bot browser panel right after a run stays on one tab from the first frame: the pane stays dark until it knows which pages are open (at most 1.5 s), then shows that tab's page, with no flash of the bot's last page under "Shared" and no jump from one tab to another. It still follows a bot that opens a new page while the panel is open. (#804)
- The Shared browser tab's sign-in notice follows its own page, never the bot's (#817)
- On grok, a failed tool step shows grok's reason instead of just "failed" (#830)

## [Mac 0.9.24] - 2026-11-18

kwant 0.9.24: a Deny that reads as your no, not as a failed step, replies that keep the order you sent your messages in, no grey flash when the bot browser switches pages, a read-only check of what your bots ran without asking and address bars that show their own tab's page.

### Added
- **kwnt run-check** (new): one read-only command that looks through your own history and lists any tool step a bot ran with no approval card, and any card a bot asked again after you said no with nothing from you since. It reads only and changes nothing. It covers the last 7 days by default; `--since`, `--bot`, `--json` and `--strict` (exit 1 when it finds something) narrow it or put it in a script. (#798)

### Changed
- **Your no reads as a no.** When you press **Deny** on an approval card, the step you refused now reads **You said no** in calm grey, with the reason **You said no; nothing ran**, and the reply's Details say **you said no to 1** instead of "1 failed". A plain Deny no longer turns the reply's Details rose with "a step failed" or adds "A step failed, so check this before relying on it." under the reply. Real failures look the same as before, and replies saved before the update read the same way. (#790)

### Fixed
- **Replies keep your order.** Messages you send to a bot while it waits on an approval card are now answered in the order you sent them, in a chat or a thread, and also when the card times out. Before, the replies could come back shuffled, so a short answer like "Teal." didn't say which question it answered. Nothing is lost or merged, as before. (#787)
- Switching the bot browser to another page's tab no longer shows an empty light-grey "Finished" card for a moment first: the pane stays dark until that page's own picture arrives, then shows the page. (#795)
- Each browser tab's address bar shows its own page's address, never the other tab's (#810)

## [Mac 0.9.23] - 2026-11-18

kwant 0.9.23: pictures from your tools saved in the chat, a Deny that holds until you write again, clearer Home Assistant asks and a tidier Home Assistant sheet on a phone, buttons that stay readable on hover and in amber and House no longer claims a home change that didn't happen.

### Added
- **Pictures from tools land in the chat.** When a connected tool (an MCP server) returns a picture, a sound or another file, kwant saves it in the chat with a caption like **Made with FLUX · saved automatically**, and the bot gets the file's name instead of the raw data. Up to 10 files per call (pictures up to 20 MB, other files up to 100 MB); anything past that is named in the chat as not saved. Not yet: bots on Ollama don't save tool files in the chat, and on the Claude engine a tool result over about 25 MB doesn't come through (Claude's own limit). A tool that spends Black Forest Labs or Picsart credits always asks first, even with approvals off: the card says **This uses your Black Forest Labs credits.**, and Allow covers just that one call. Reading your balance or history never asks. **Tools › Find a tool** has a new **FLUX** preset: add it, then sign in. (#780)

### Changed
- **A no stays a no.** When you press **Deny** on an approval card, the bot is told not to try it again or another way unless you ask. Until you write in that chat again, kwant also refuses the same kind of step at once, with no new card: the same program and subcommand, the same website, the same file or the same tool. The step shows as declined: “You said no to a call like this earlier in this chat; kwant didn't ask again”. A message from you clears it; so does a restart. (#781)

### Fixed
- Home Assistant polish: on a phone the sheet's address wraps at a "/" instead of mid-word, the Needs-you strip and the pinned chat's tip say what House wants in words ("House wants to unlock Front door") instead of the raw tool call, House's suggested asks are about your home, and kwant.si and What's new now say bots can reach every device unless you limit them in Home Assistant. (#784)
- Button colours: red delete and revoke buttons darken on hover instead of washing out, the amber "Push anyway" and production-floor buttons use dark text so you can read them, the blue gradient buttons fade a shade deeper on hover, and the Spaces unread badges are easier to read. (#785)
- Home Assistant bots no longer say they unlocked a door or switched something off when no Home Assistant step ran: kwant sends the bot back once to make the call or say plainly that nothing changed, and if it still claims the change, kwant adds its own line under the reply. A filtered home check that fails now makes the bot read the whole home again instead of answering from the error. (#782)

## [Mac 0.9.22] - 2026-11-17

kwant 0.9.22: one green and one purple across the app and Ollama bots that work again on their own when Ollama starts after kwant.

### Changed
- kwant now uses one green and one purple everywhere. About 120 screens still had an older green and an older purple next to kwant's own teal and lavender (approval buttons, Ready chips, Documents, the Start picker, Hiring); they now match. Buttons with white text no longer get lighter and harder to read on hover, the main button's light corner is a little deeper, and "Allow once" is easier to read. Every button now reads at 4.5:1 or better. A build check stops off-palette colours from coming back. (#767)

### Fixed
- If Ollama starts after kwant does, your Ollama bots now work on their own, within about 15 seconds or at your next message, with no Re-check. Before, they kept saying "No account can run bots here yet" until someone pressed Re-check. A bot set to an Ollama model that still can't reach Ollama now says "Ollama isn't answering at <address>. Start it, then try again." with a Re-check button that tells you if it's still down, instead of asking you to add an account. A space that runs only on Ollama now counts it in its subtitle, as the sidebar already did. (#764)

## [Mac 0.9.21] - 2026-11-17

kwant 0.9.21: Home Assistant in two fields with a new Home team, Home Assistant locks, doors and alarms that always ask, a list of what each bot may do without asking, files that reach a bot waiting in the browser at once, a turn end that goes straight to the saved reply, a thread header that stays on Working until the reply appears, closed browser step cards that always say what's next, Needs-attention rows that land on an old ask in a thread, routine runs that say when a step waited for your approval or failed, instead of counting as done and replies whose Details say which step failed or didn't run.

### Added
- **Connect Home Assistant.** A new **Connect Home Assistant** sheet takes your Home Assistant's address and an access token. It builds the `/api/mcp` address and the sign-in header, tests the connection, and says what went wrong in plain words: a wrong token, MCP Server turned off in Home Assistant, an address it can't reach, or a server that isn't Home Assistant. The token field clears after every Connect, and leaving it empty keeps the saved token. Open it from **Tools › Find a tool**, or from the needs of the new **Home** team. That team template sets up House, a bot with its own house avatar, a Check the house skill and a Lights out routine that starts off. Approval cards and chat steps for Home Assistant use house words and name the device and its area, like **House wants to turn off Living room lamp**. (#763)
- **Always allow lasts, and you can take it back.** An **Always allow** answer on an approval card is now saved, so the bot still runs that tool without a card in that conversation after kwant restarts; another conversation, another bot or another tool still asks. A bot's settings list each one under **Allowed without asking**, with where and when, **Take back** on each row and **Take back all**; a take-back applies to the very next call. Payment and production steps are never saved. Behind it are `GET` and `DELETE /api/kwants/:id/always-allowed`, for people only (a bot's token gets 403). Saved answers are left out of exports and imports, and go when their bot, thread or channel is deleted. (#761, #768)

### Fixed
- A file you drop into the chat while a bot waits for you in the browser now reaches the bot at once: the browser step closes as Stopped, its card reads "Closed: <bot> is reading the file you sent.", the browser goes back to the bot and its next turn reads the file, instead of the file waiting up to 5 minutes. Typed messages still wait for Done or Skip, so a sign-in you are in the middle of isn't cut off. A late Done or Skip on any closed browser step now reads as a plain sentence. (#721)
- When a turn ends, the chat goes straight from the bot's working line to its saved reply. It no longer flashes back to an older state for a moment, such as the Approve / Change… row you just answered with a 👍, or a blank working line. A message you already answered with a 👍 never shows the Approve row again, even after the chat reloads. (#737)
- At the end of a reply in a thread, the header keeps saying Working, with its Stop button, until the reply appears, instead of going idle for a moment while the reply is still being written. The header, the "is writing the reply" line and the Stop button next to the message box now go idle together, on the phone's conversation picker too. Pressing Stop in that last moment stays quiet. (#752)
- A closed browser step card always says what's next. A step that timed out now adds "If you finished, say so in the chat.", and a step closed for a reason the card doesn't know says "This step is closed." instead of asking you to press a Done button that isn't there, or saying the bot is still waiting for you. (#756)
- A Needs-attention row for an ask in a thread now opens the thread at that ask and rings it, even when the ask is older than the thread's latest 100 messages; before, it stayed on the newest messages and the ask was out of sight. The thread's messages load around the ask the same way a channel's do. (#741)
- A routine whose step waited for your approval and got none no longer counts as done: the run says "A step is waiting for your approval, so it didn't run", a step that failed with nothing after it says so, and the bot is told not to claim it did what didn't run. Routine runs gain two statuses, needs_you and incomplete, and a step left unanswered shows "Waited 5 minutes for your answer; nothing ran". (#766)
- A reply's Details now say which step failed or didn't run, instead of one "a step failed" for everything. A step nobody approved in time reads "Details · a step didn't run (no answer)" and gets a line under the reply to check it before relying on it, with a Details button that opens that step; a step that failed for good reads "Details · a step failed" with the same line; and a step that failed and then worked on the next try reads "Details · 1 step failed, then worked", with no warning, because the reply is right. A routine run that's waiting for your approval says "Waiting for you" with a link to the card, a run nobody approved says "Needed your approval, nothing ran", and a run with a failed step says "A step failed" with its error. (#776)

### Security
- **Home Assistant locks, doors and alarms always ask.** On a Home Assistant server, a call that acts on a lock, a door, a garage door, a gate or an alarm now always shows an approval card, in every approval mode, Off and Ask only when risky included. The card offers no **Always allow**, and an earlier Always allow for that tool doesn't skip it. Reading the house (GetLiveContext and the tools the server marks read-only) never asks for this reason. A server counts as Home Assistant by the name it reports when it connects, never by its address, and a server not heard from yet counts as Home Assistant for these calls. The chat step names the device, like **Front door**. (#765)

## [Mac 0.9.20] - 2026-11-17

kwant 0.9.20: Needs attention rows that take you to the exact ask, Bots on API engines read files in their own folder, closed browser step cards headed by the step's name in grey, desktop settings that say so when they can't be saved, a Homebrew install for kwnt's server and command line, a bot browser that no longer runs out of connections after a long day, Home Assistant reads that run without asking, ready listings for Render, CasaOS, Umbrel and Coolify and customer and bot messages on the left, in their own bubble.

### Added
- kwnt's server and command line install on Mac and Linux with `brew install alexsergivan/kwant/kwnt`; packaging/ holds the Homebrew, winget and Scoop listings, checked by a new packaging workflow that installs each one on a fresh Mac, Linux and Windows runner. (#748)
- kwant on Render, CasaOS, Umbrel and Coolify: a Deploy to Render button (Render disks need a paid instance) and ready listings for CasaOS, Umbrel and Coolify under deploy/; a store install's sign-in screen says where its password is (KWNT_SIGNIN_HINT). See docs/self-host-stores.md. (#754)

### Fixed
- Clicking a Needs-attention row now opens the right chat at the exact ask and rings it, instead of sometimes an empty chat. A Needs you bar above the message box says the ask in full with one action (Retry, Continue, Ask again, Go to the question or approval) and "Done, clear it", and rows and the bar close by themselves once the ask is answered, replaced or dismissed. A stop only becomes a row once its notice is saved in the chat, and rows whose bot, channel or thread is gone close. (#700, #701)
- Bots on API engines, such as a Custom API or OpenAI account, can now read the files in their own folder with read_file and list_dir, a page at a time with the file's line count, and nothing outside it: paths that leave the folder, including links to a teammate's folder, are refused. The reads need no card, and a customer's turn still asks first. Fixes #715. Thanks to calintro. (#722)
- A browser step card that is closed (done, skipped, solved, timed out or stopped) is now headed by the step's name in grey, "Sign-in", "Human check", "Sign-in code" or "Browser step", instead of still saying "Sign in needed". An open card reads as before. Pressing Done or Skip on a card that had already closed now ends on the card's own footer, which says how it ended. (#734)
- In the desktop app, a setting that can't be saved (Show nudges in the menu, the Perch settings, Remove a server, Run kwant on this Mac) now keeps its old value and says once: "kwant couldn't save the change. Check that ~/.kwnt can be written." Before, the change looked like it stuck and was gone after a restart. Removing a server now saves first and signs it out only after that works, so a failed save no longer signs you out of a server that is still listed. A change that saves looks the same as before. (#744)
- Bots no longer lose their browser after a long day. kwant now closes a browser page's DevTools connections once the page has been idle for 10 minutes, and again when it closes the page, instead of leaving them open until the browser container ran out of room and every browser call failed with "Resource temporarily unavailable". A page closed this way reconnects on its next use and keeps its sign-in; a page someone is watching, a running turn, a download or an open file chooser is never cut. The browser image moves to kwnt-browser:v5, which caps its DevTools proxy at 64 connections. Thanks @calintro (#753, #759)
- Home Assistant's read-only tools (its live state and timers) now run without asking in "Ask only when risky". Home Assistant marks them both read-only and destructive, and kwant now trusts the read-only mark, as the MCP spec says; any tool not marked read-only still asks. Signing in to an MCP server on your home network over plain http now says to add an Authorization = Bearer <token> header instead, rather than a bare https error. (#760)
- A Telegram customer's message and a bot's chat message now sit on the left in an outlined bubble, with their name and letter, so only what you wrote sits on your side of the chat. Your own messages, from Telegram too, and a coding agent's stay on the right as before, and bot replies are unchanged. (#762)

## [Mac 0.9.19] - 2026-11-16

kwant 0.9.19: bot messages that never read as yours, bot messages that name the bot that sent them, a customer's refused call shown in that customer's chat, short Windows file paths in the chat's step titles, a stopped step that gets its tries back once the bot has fixed something, an island Allow once that no longer covers a deploy typed as plain text, a repeat guard that sees through changing timings, ids and ports, a stopped step that a read-only shell command no longer reopens, customer and bot messages that name who wrote them and requests to OpenRouter that name kwant as the app.

### Fixed
- A message a bot sends through the chat API now reads as that bot's in every bot's history (framed as a message from that bot, or from "unnamed" when it gave no name), never as yours. Other bots no longer take it as your instruction, and it no longer counts as your latest words when kwant lists open asks, settles a choice or counts a request's keep-going turns. (#724)
- A message a bot sends through the chat API now carries that bot's name, taken from its own turn, so other bots' history, hand-offs and follow-ups show who sent it instead of "unnamed". A request can't set or fake the name. (#728)
- When kwant refuses a call from a customer's message because nobody allowed it, the owner now sees one quiet line in that customer's chat with its time, such as "A customer's message tried to use memory search. It didn't run, because nobody allowed it. · 1:54 AM". It shows only in that chat, never in the bot's direct chat, for refusals from the last day. (#718)
- A chat step on a Windows file now names it as briefly as on a Mac or Linux: C:\Users\x\clients\acme\contract.md reads …\acme\contract.md, keeping the path's own backslashes, instead of the whole path with every client folder in it. Network paths (\\server\share\…) are shortened the same way, a bare drive like C:\ stays as typed, and Mac and Linux paths read exactly as before. (#735)
- A step that kwant stopped after it failed the same way 3 times (a failing npm test, say) can run again once the bot has changed something: an edit or write that worked, or a different command that worked, gives it 3 more tries. Reads don't count as a change, and the same failure is still stopped for good after 6 times in one turn, so a real loop still ends. (#738)
- The desktop island's Allow once no longer covers a command that ships when a bot passes it as plain text to a tool, like docker push, npm publish, make deploy or fly deploy: it now asks with the full card. Tools that sign someone up to a mailing list or off it (subscribe, unsubscribe, opt in, opt out) ask with the full card too. A note that only mentions a release, or names a tool like Vercel without a push word, keeps Allow once. (#736)
- A step that fails the same way 3 times is now stopped even when only the numbers in its error change, like a duration, a timestamp, a port, a process id, a sha or a uuid. The stop note still quotes the real latest error. An error that differs in a word still counts as a new failure, and a change by the bot still gives the step its tries back. (#743)
- Once a step is stopped for failing the same way 3 times, a shell command that only reads in the project folder (cat, ls, grep, git status, git diff, git log) no longer gives it 3 more tries. An edit, or a command that may write or reads outside the folder, still does. (#747)
- A customer's or a bot's message in the chat now names who wrote it, "Ann (customer)" or "Scout (bot)", with their own letter and a menu that says whose message it is, instead of "You" with your own picture. A customer or bot without a name reads "A customer" or "A bot". Your own messages, from Telegram too, still say "You". (#746)
- Requests to OpenRouter (chat, the model list and the account check of a Custom API account) now name kwant as the app (https://kwant.si), so kwant's usage counts on OpenRouter's app page and rankings. The headers name only kwant, never you or your space; prompts and files go to OpenRouter as before, and no other provider gets them. (#750)

## [Mac 0.9.18] - 2026-11-16

kwant 0.9.18: a team named once, never "… team team", audio files up to 100 MB in the chat, a bot browser preview that never flashes white while a page loads, browser step cards that stop asking for you once they are closed, tidier reply buttons on a phone, a production deploy card that always has a way forward, A refused customer call remembers its chat and A step that keeps failing ends in one Blocked card.

### Fixed
- A team named like "Marketing_Team", "Sales-Team" or "SalesTeam" now reads "@Marketing_Team" in the sidebar, the team home, the message box and the drop-a-file heading, never "… team team". (#694)
- You can drop audio files into a chat: MP3, M4A, AAC, WAV, OGG/Opus and FLAC, up to 100 MB each (other files stay at 20 MB). kwant goes by the file's bytes, not its name, so a program or archive renamed song.mp3 is still refused. A bot gets the audio as a file it can open, or upload on a page for you. AIFF, WMA and MIDI are still refused. (#712)
- The bot browser's live preview no longer flashes white or grey while a page loads: it keeps the last picture until the new page shows (at most 1.5 s, so a page that really is white still shows), and a fresh view opens dark instead of white. This covers the pane, its enlarged view, the phone controls and the takeover screen. (#726)
- A browser step card that is done, skipped, solved, timed out or stopped no longer says the bot "needs you in the browser": it now reads "<name> asked for you in the browser" in grey, with a grey hand, and only an open card keeps the amber hand and the ask. (#729)
- On a phone, a reply's buttons are tidier: Reply, 👍, 👎 and Copy sit on one row as small icons, the result buttons like "Show as text" get their own row below, the empty gap under a reply that browsed no pages is gone, and "From this reply" reads as a quiet caption instead of a chip. The small bot pictures in the Ask: row show an amber dot when a bot needs you, instead of a cut-off "!". (#680)
- A production deploy card that can't tell whether the deploy changes the database is no longer a dead end with only Deny: it offers Set backup command right in the card, then Back up first, and Allow without a backup after you tick "This deploy doesn't change the database". Steps that delete data or run a known migration still need a fresh backup, and a bot can never skip it. The card's Where line now shows the real server, not a variable like $R. (#696, #698)
- A customer's call that kwant refused now remembers the chat it happened in: the approvals list gives each row a link to that chat (a customer's Telegram chat is its thread), so it can show in the right conversation. A retry keeps the first chat, and rows from before this change list without one. (#706)
- A bot whose step keeps failing no longer repeats the same reply while kwant asks Keep going?: it stops once with a Blocked card naming the step and its error, such as "couldn't run journalctl …: Error: no terminal session is open." The same reply after Keep going is blocked too, and the Keep going card now says which step failed. (#705)

## [Mac 0.9.17] - 2026-11-16

kwant 0.9.17: a card that puts kwant bots on your phone, a team chip that names the team once, steps that fold under a reply instead of pushing it down, "Pick a repo" that always lands in Repo URL, Allow once for notes that mention a release or a merge, Blocked when a reply asks you to pick after a closing line, Claude bots that stop repeating a command or file read that keeps failing, The island names a file, never its folders, dates and times that read one way everywhere, a bot that asks for a missing file in the chat, Keep going never passes a customer's words on as yours and Writes named like reads keep the full card.

### Added
- **kwant bots on your phone.** Settings › All spaces now opens with **Use kwant bots on your phone**: show a QR code, scan it with the phone's camera and kwant bots opens there already signed in (the link works once, for 15 minutes), then add it to the Home Screen (Share › Add to Home Screen on iPhone, ⋮ › Add to Home screen on Android) and turn on notifications. No app store is involved. When a phone can't reach the address kwant runs at (127.0.0.1 on This Mac, or plain http), the card says why and what to do instead, and never shows a QR. Opened on a phone, it shows how to install that phone, and it hides once kwant runs from the Home Screen. The sidebar's one-time tip now reads **Tip: use kwant bots on your phone** and opens the card, **Install on this computer** moved into the card, and **Add a phone or browser** says how to add the phone to the Home Screen. The step-by-step guide is kwant.si/docs/phone. (#691)

### Fixed
- The team chip at the end of the Ask: row now reads like "@Booktun.ing Team", with no "(Team)" after it, and a long team name is cut short inside its chip and the Answers pill instead of running off a phone screen; the full name is in the tooltip. After you approve a step with the keyboard, focus goes back to the message box, also when the send fails. (#670)
- Once a bot starts writing its reply after using tools, its steps fold into one "Working · n steps" row under the reply instead of a full card above it, so the words don't jump when the reply lands, on a phone or a wide screen. The row opens to the full list, and a step waiting on you stays above the reply. (#676)
- In Manage team, "Pick a repo" now always puts the cursor in the Repo URL field, even when the app is busy, and switching tabs by hand afterwards no longer pulls the cursor back. (#695)
- The desktop island's Allow once no longer says "This pushes code" for a mail draft, page or note that only mentions a release, a merge or a deploy in a sentence, or for a read such as getting a GitHub release. Commands, branches, tags and actions still need the full card. (#697)
- After a failed step, a reply that asks you to pick, like "Let me know which one you want to keep." or "Let me know what else you need, or which file to use.", now shows Blocked. Polite closing lines such as "Let me know what you'd like to keep an eye on." still don't. (#699)
- On the Claude engine, a bot no longer runs the same built-in tool call (Bash, Read and the like) a fourth time after it failed three times in a row with the same error in one turn: the fourth try is refused with the same stop text kwant's own tools give, and the bot changes course or says what's blocked. Other engines are unchanged. (#693)
- The desktop island names only the file a bot is reading or editing, such as "Reading contract.md", never the folders around it, so a client's folder name doesn't show on a shared screen. Windows paths are cut the same way. The chat keeps its short path as before. (#708)
- Import history, a check result's time and the goal squares' tooltips now show dates the same way as the rest of kwant: always the day, and the year only when it isn't this year ("Nov 15, 3:42 PM"). The bot computer's terminal log keeps its time on one line beside the command, the Jira status dot sits beside the first line, and the branch on a Pushed line is cut short with … instead of breaking mid-name. (#709)
- A browser bot that can't get a file itself, such as a download its browser on another computer couldn't keep, now asks you to drop the file into the chat and uploads it on the page itself, instead of handing you the page. It never says it can't attach files, and for a file the chat can't take it says which file the page needs. (#710)
- When kwant nudges a lead to keep going, it quotes only your own messages: a bot's chat-API message is no longer quoted as yours, and in a chat where only a customer wrote, the hand-off it makes carries the customer's words marked as theirs instead of an empty request. In your own chats nothing changes. (#719)
- The desktop island's Allow once no longer lets through writes whose names sound like reads, such as retrying or changing a payment status, posting a status, listing posts or subscribing someone to a mailing list: they keep the full card. Plain reads such as getting a payment status keep Allow once, and Stripe's retrieve-payment and checking email now get it too. (#716)

## [Mac 0.9.16] - 2026-11-16

kwant 0.9.16: answers that show once, and named phone buttons, approval options in plain words, a reply name that stays the same when it lands, an island that names the search, never the words, follow-ups that never put a customer's words in your mouth, task activity that says when the lead was asked to review, no Blocked label for a polite closing line, Allow once again for ordinary read tools, one refused row per refused call, hand-offs that never pass a customer's words on as yours, times that never wrap away from their AM/PM, Allow once for plain reads of mail, files and payments, downloads that land in the bot's folder from kwant's own browser and a perch that shows on a Mac again.

### Added
- **Browser proxy.** `KWNT_BROWSER_PROXY=socks5://host:port` (or `http://`) sends the bots' browser out through a proxy, so sites see a home connection instead of a datacenter one. It applies to the compose browser, the browser container kwant starts itself and local Chrome; kwant's own services and private ranges always skip it. `kwnt doctor` checks that the proxy answers and that its exit address differs from the direct one. Credentials in the value are refused. See `docs/browser-proxy.md`.

### Changed
- **Your answer shows once, on the question.** When you answer a bot's question card, the card itself now says "You picked …" or "You answered: …" (with "· via Telegram" when you answered there), instead of repeating it in a bubble below. Smaller tidy-ups: the chats that wait on you are called **Needs you** everywhere; the space settings tab for bots is called **Bots**; on phones the chat header's buttons have captions (**Team**, **Pin**, **Edit**, **Browser**) and the row of chips fades on whichever side has more to scroll; **Parallel Universe** is a plain sidebar row instead of a menu with one item. (#640)
- **Approvals in plain words.** The space's approval options say what they do without jargon: **Ask before running commands** asks before a bot runs anything, changes a file or uses one of its apps; **Ask only when risky** asks before a bot goes online, installs something new, publishes or touches anything outside its folder, and says plainly that it isn't a locked box. On a phone the "New" tag no longer covers the @ button, and a team's lead comes first in **Ask:**. (#655)

### Fixed
- The name above a reply a bot is still writing now uses the same type and size as the finished reply, so the name line doesn't change when the reply lands, on a phone or a wide screen. (#664)
- The desktop island now says only what kind of search or helper a bot started, "Searching files", "Searching the web" or "Starting a helper", instead of the pattern, query or brief, so what a bot looks for never shows on a shared screen. The chat's activity list still shows the full words. (#674)
- When a bot follows up in a chat where a customer or a connected agent also wrote, the excerpt it reads labels their lines "(customer)" or "(agent)" and keeps them framed as outside messages, never as yours. Working ahead now starts only from your own message, so a customer's chat never spends your tokens on its own. (#683)
- A task's activity now says in plain words when kwant asked the lead to review a hand-off ("Kwant asked Researcher to review the hand-off") and when a bot wrote down what done means ("Writer wrote down what done means (3 points)"), instead of showing internal names. (#685)
- After a failed step, a polite closing line like "Let me know what else you need." or "Let me know what you find." no longer shows the reply as Blocked. A reply that asks you to pick, like "Let me know which file to use." or "Let me know what you'd like to do next.", still does. (#679)
- Telegram's Allow once and the desktop island's Allow once no longer refuse ordinary read tools with a wrong reason: tools like get_release, list_merge_requests, truncate_text, get_description, url_encode and geocode can be allowed again. Steps that run a command or push code are still sent to kwant for approval. (#682)
- When a bot retries a tool call that a customer's turn refused, kwant now keeps one "refused" entry for that call instead of one per retry. A call with different arguments, or the same call in a later turn, still gets its own entry. (#677)
- When a lead hands work to a teammate from a chat where a customer, a connected agent or another bot also wrote, the hand-off passes on your own newest message as the request. Their words go along only marked as theirs, never as "the person asked". In your own chats the hand-off text is unchanged. (#687)
- A time like "9:55 AM" no longer breaks across two lines on a narrow screen: the AM/PM stays on the same line as the time everywhere kwant shows one. The Jira card's "stopped accepting the token" line and a pushed change's "Pushed" line now say the day when it wasn't today. (#690)
- The desktop island's Allow once no longer refuses plain reads of mail, files, posts and payments with "This acts outside kwant": listing Gmail threads, reading a Dropbox or SharePoint file, getting a WordPress post or a payment status keep Allow once. Sending, replying, posting, paying, sharing, uploading and deleting still need the full card. (#692)
- A bot that uses kwant's own browser can now download files: each one lands in that bot's downloads/ folder with a note saying where, up to 400 MB. A bigger file is stopped with a note to copy its link instead or switch the bot to Local computer, and another bot sharing the same browser never gets it. A browser set to run on another computer still can't keep downloads, and now says so in plain words. (#686)
- The perch shows on a Mac again. Since 0.9.15 it stayed hidden: its window waited to measure itself on a screen frame that a hidden window never gets. It now shows at rest within a couple of seconds, and ⌥⌘K or Window › Open the perch opens it with the keyboard ready for Quick ask. (#720)

## [Mac 0.9.15] - 2026-11-15

kwant 0.9.15: the perch: what needs you and what your bots are doing, at the top of your screen, steadier dictation when several people talk at once, long replies that stream in a block at a time, replies that land without a jump, double-checks you can see wherever they run, customer messages that never count as yours, an island that names the program, never the command, a Pointing line that fits next to Refresh, a Blocked label for a bot that asks you to decide, a Telegram Allow once that never pushes code or runs a command, times that say which day, a hand-back line that fits, Claude bots that stop repeating a kwant tool call that keeps failing and an island Allow once that holds back more risky steps.

### Added
- **The perch (desktop app).** A small island at the top of the screen (around the notch on a Mac, a tab at the top centre elsewhere) shows the faces of the bots that need you or are working, with a count. Click it, or press ⌥⌘K (Ctrl+Alt+K on Windows and Linux), to see what needs you, what each bot is doing now and what just finished, in every place and space. A low-risk approval gets **Allow once** and Deny right there; anything riskier says "Decide in kwant: this one needs the full card." A question's first choices are buttons, and Quick ask sends a bot a message without opening the app. Settings › Perch sets when it shows (when busy, always or off) and its shortcut. (#652)
- **Place chip (desktop app).** The top of the sidebar names the place this window is on (This Mac, or the server's address cut in the middle so two servers stay apart), with an amber badge when something waits for you in another place. Click it to open the place picker. The web app shows no chip. (#649)

### Changed
- **Long replies stream in a block at a time.** While a bot writes, only the block it is still writing redraws; finished paragraphs, lists, tables and code blocks stay as they are, so a long reply keeps scrolling smoothly. The finished message looks exactly as before. (#651)
- **A finished reply doesn't jump.** While a bot writes, its reply already has the avatar, bubble and spacing it keeps once it's done, so nothing moves when it lands, on a phone or a wide screen. The cursor sits at the end of the line being written, and a numbered list that starts at 3 keeps its numbers while it streams. (#656)
- **You see a double-check wherever it runs.** While one bot double-checks another's work, its live reply and the working strip say who is checking which task, with **Open the task**, also on a phone. The task's activity now names checkpoints, checks starting and finishing, and overturned verdicts in plain words instead of internal names. (#659)

### Fixed
- Dictation now keeps at most two recordings in memory: a recording waiting for its turn (up to 30 seconds) no longer holds its audio, one that gets `busy` is never read, and the audio goes to OpenAI without a second copy. Dictation and memory search now pick the OpenAI key in the same order, and a slow transcription says "OpenAI didn't answer in time. Try again in a minute." (#648)
- A customer's message that tries a tool nobody allowed now leaves one closed entry in the bot's approvals list (`GET /api/approvals?status=refused`), with no card and nothing new sent to the customer, and a customer's message, or a connected outside agent's, never counts as your own answer, decision, request or go-ahead. (#660)
- The desktop island now says which program a bot is running, like "Running git", instead of showing the command, so nothing typed into a shell can appear on a shared screen. The chat's activity list still shows the full command. (#662)
- **Pointing fits in the computer pane.** While you point at something on a bot's computer, the footer shows "Pointing · 1 picked" on one line and no longer covers Refresh or Restart, on a wide screen and on a phone. The status line shortens first, and "Esc to stop" moves into the tooltip and screen-reader text. The hand-back line during a takeover gets the same fix. (#663)
- After a failed or declined step, a reply that asks you to decide, like "Let me know whether to retry or skip it." or "Tell me which mirror to use.", now shows as Blocked. A reply that only reports the failure and offers more help, like "The upload failed, and I can retry if you'd like.", no longer does, and "Let me know what you think." stays an offer. (#666)
- On Telegram, Allow once is no longer offered for a step that pushes code, runs a command (a command, script or SQL query) or that kwant flagged as risky: the message says "This pushes code." or "This runs a command." and asks you to approve it in kwant. A tap on an older message for such a step is checked again and goes the same way. (#667)
- A time from another day now always says which day: "You allowed this on Nov 12 at 4:16 AM" instead of "at Nov 12, 4:16 AM", and lines that showed only a time, like a push you let go, a question asked on Jira or a finished routine in the Inbox, add the day when it wasn't today. Times from today read as before, like "at 9:40 AM". (#669)
- While you've taken over a bot's computer, the footer's hand-back line now reads "Hand back to point", so it fits without being cut off, also on a phone, and "Pointing · 1 picked" no longer shifts sideways when you pick a second or third thing. (#673)
- On the Claude engine, a bot no longer runs the same kwant tool call with the same arguments a fourth time after it failed three times in a row with the same error: it gets the same stop text API engines already get, and changes course or ends with a Blocked line. The CLI's own tools (Bash, Read, WebFetch) aren't covered yet. (#671)
- The desktop island's one-tap Allow once now holds back more risky steps and opens the full approval card instead: a command passed under a key like input, line, statement or arguments; a tool that creates a commit or a branch; broadcast, ship and rollout tools; a delete, remove or drop under an action or operation key, a request_verb or a method-override header; and a body sent to a web address with no method. Reading tools such as get_commit or list_branches keep Allow once. On Telegram, a step that creates a commit or branch now also asks you to approve it in kwant. (#672)

## [Mac 0.9.14] - 2026-11-15

kwant 0.9.14: switching between This Mac and your servers in one window, a new chat from any message, smoother long chats while a bot writes, a Blocked label that catches an ask next to an offer and bots that stop repeating a call that keeps failing.

### Added
- **Switch places in one window (desktop app).** Window › Switch place… (⌘⇧O on a Mac, Ctrl+Shift+O on Windows and Linux) opens a small picker with This Mac and each server you added, its status and how many things wait for you there. Picking one switches the current window in place: it keeps its size and spot, and the place you left stays connected in the background, so its nudges keep coming. ⌥↩ (Alt+↩) or ⌥-click still opens it side by side, and ⌘1/⌘2 and the tray rows now switch in place too. (#650)
- **Continue in a new chat from any message.** In a chat with one bot, ⋯ under a message › **Continue in a new chat from here** opens a new chat with the same bot that holds the conversation up to that message, titled "<chat> (continued)", with the files sent up to then. A line at the top, like "Continued from "Price check" · 2 messages" (or "Continued from your main chat with Ben"), opens the original chat at that message; the original stays as it was. Very long chats bring the newest 1,000 messages. Team chats can't be continued. New `POST /api/messages/:id/continue` (the person only; bots get 403). (#618, #617)
- **`GET /api/glance` (server, for the coming desktop island).** One person-only call returns what needs you, what each bot is doing now (its current step, never its thinking), what just finished and which bots you can ask, across every space, with an ETag so a quiet server answers 304. `POST /api/glance/ask` sends a quick message into your chat with a bot. An approval is marked `can_allow_inline` only when it is low-risk: money, the push floor, GitHub writes, shell commands, publishing, deploys, sending email and anything that pushes, merges or releases always need the full card. The app doesn't use it yet. (#646)

### Changed
- **Long chats stay smooth while a bot writes.** A reply that's still coming in now updates the chat at most once per screen frame, and only that message redraws, so a long chat no longer stutters while a bot types. In a 300-message chat, script time fell from 29 s to 12 s per 40 s of streaming, and frames slower than 50 ms from 75% to about 4%. (#642)

### Fixed
- Only the person can answer a bot's question: `POST /api/questions/:id/answer` now refuses a bot's token with 403 `person_only`, so no bot can answer a question meant for you, its own or another bot's. Answers from the app and from Telegram work as before. (#653)
- A finished task's done line no longer reads as fully checked when some of its criteria weren't covered by any part: those criteria get one phrase, failed first, like "Failed: 2 of 2 parts checked; 1 criterion not met." The card's state and its checks are unchanged. (#654)
- After a failed or declined step, a reply that asks you for something and offers more in the same sentence, like "Paste the output, and let me know if it fails.", now shows as Blocked; one that only offers, like "Let me know if you want me to retry, or if you'd rather skip it.", no longer does. (#658)
- On API engines, Codex and Grok, a bot no longer sends the same tool call with the same arguments a fourth time after it failed three times in a row with the same error: it's told to change course or end with a Blocked line, instead of retrying until the call limit. The claude CLI and kwant's own tools aren't covered yet. (#657)

## [Mac 0.9.13] - 2026-11-15

kwant 0.9.13: bots that download and upload files in their browser, a mic to dictate into the message box, done cards that show each part of what you asked, a team home in empty team chats, double-checks where they count, with who and why, fewer false Blocked replies after a failed step, a clear Blocked when a bot stops after a failed step, one clock format across the app, customer chats on Telegram, memory search that leaves out unrelated notes and plain, consistent API errors.

### Added
- **Bots can use hover menus, downloads and file pickers in their browser.** A control that shows only on hover, like a video tile's ⋮ menu, now appears in the bot's list of controls, like **More (on hover) · Self-checkout**; clicking it moves the mouse over the tile first, and a new hover action shows what appears without clicking (it never counts as a payment). A file a page downloads lands in the bot's own folder under `downloads/`, never on your computer and never over a file already there; over 1 GB is cancelled. The new `browser_upload` tool gives a page's file picker a copy of a file from the bot's folder or from the chat's attachments; under Ask, each upload asks you first, and the approval card lists the files. (#580, #593)
- **Dictate into the message box.** A mic between @ and Send records what you say and adds the text to the box, like **Added 23 words. Read them over, then press Send.**, with **Undo**; nothing is sent before you press Send. While it listens it shows the time and a level meter (Esc or the mic stops it), and Send waits. In a space without an OpenAI key the mic is muted and says how to set it up, or you can hide it. On a phone the mic sits in Send's place until you type. This is the app side of 0.9.12's dictation server. (#623)
- **Done cards show each part of your request.** Under the check line, a finished task's done card now lists **Parts of your request**, in your own words, each with **Passed**, **Not met** or **No check**, so a part that nothing verified stands out. **Show what proves it (n)** folds out the criteria behind a part, and a part that was not met opens on its own. The checks list follows under **How it was checked** and starts closed when parts are shown. Cards without parts, or with only one written part, look as before. This is the app side of 0.9.11's request parts. (#626)
- **Team chats open on a team home.** An empty team chat now shows the team's members with the lead marked ("· lead"), its description or a line like "3 bots who work together. Ada leads.", three "For example" asks, and who answers, like "The helpers team answers. Type @ and a name to ask one member.", instead of a bare pane. With no AI account connected, the account card sits inside that home. The home goes once the chat has a message; bot chats and #general look as before, and an empty chat now opens at its top. (#633)
- **Customer chats on Telegram (server, off by default).** A business can give its customers a second Telegram bot, separate from the person's own paired one; a bot the person picks answers. Each customer gets one thread, only the bot's final plain-text reply goes back (links into kwant are dropped), and approvals and questions never reach customers. In a customer turn every tool call waits for the person, and the bot gets kwant's own tools only: claude runs with `--tools ""`, codex and grok answer in text only. A `[[person]]` line or a failed turn hands the chat to the person with a Needs-you item. Limits: 20 messages per chat per hour, 200 chats per space, `/stop` and `/start`. The token lives only in the vault. Set up with `GET/PUT/PATCH/DELETE /api/connections/telegram/customers` and answer with `POST …/customers/chats/:chat_id/reply`; the app has no screen for it yet. (#622)

### Changed
- **Routine runs are double-checked when it counts, and you see who is checking.** A routine run that nothing else checks is double-checked on the routine's first run, after its instructions or acceptance change, and then at most once every 7 days; a run in between notes in its activity that the routine was already double-checked and when the next check is due. High-priority work, hand-offs, goals and checks you ask for are double-checked as before, within the daily cap. While a check runs, the checking bot's line in the sidebar, the working pill and the board's **Live now** say **Double-checking “<task>”**, with who checks whose work and why on hover; the task's activity and risks say the same. (#641)
- **Every time in the app reads the same way.** Clock times and short dates now follow your device's own format everywhere: a 12-hour device sees "8:15 PM" and a 24-hour device sees "20:15", in chat, the Inbox, routines, reminders and the step log alike (before, the Inbox showed "20:15" while chat showed "8:15 PM"). A time from another day carries its date, like "Nov 3, 8:15 PM". A routine's stored time is unchanged, only how it reads, and there's no new setting. (#635)
- **Every `/api` error has one shape:** `{error, code, detail?}`. `error` is a plain sentence, `code` is a short name like `bad_request`, `unauthorized`, `not_found`, `bad_json` or `archived`, and a request the server couldn't read (bad JSON, a missing field) now gets a plain sentence instead of the framework's text. A document name with hidden direction characters is refused with `bad_name`. Clients that read `error` keep working. (#638)

### Fixed
- After a failed step, a bot that only offers choices, like "I can retry, or try another way", "tell me if you want me to…" or "whenever you're ready", no longer shows as Blocked or raises a question card; a reply that really waits on you still does. When a step was blocked, the Approve row stays on the reply, so you can still approve the step from there. (#639)
- A bot that stops after a failed or refused step and then waits on you in its own words now shows as Blocked, and a lead asks you with one question card, instead of looking finished. It counts a failed last tool step, a declined approval and a link that didn't open before the turn, also when decide-first held the first reply; offers like "Let me know if…" don't count. (#634)
- Bots' memory search no longer returns unrelated notes. A match by meaning now needs a minimum similarity for each embedding model (0.25 for OpenAI, 0.5 for local Ollama models), so a search with no real match says "No matching notes." instead of listing 10 loose ones; matches by words are unchanged. A note saved while vectors are being filled now gets its vector in the same fill, a host OpenAI key that fails its check is no longer tried for embeddings, and a cancelled fill no longer blocks the next one. (#630)

## [Mac 0.9.12] - 2026-11-14

kwant 0.9.12: Dev mode that says when it finds your code and lighter long jobs on API engines.

### Added
- Dictate into the message box, server side: new `GET /api/spaces/:id/transcribe` says whether dictation works in a space (and why not, in one sentence), and `POST /api/spaces/:id/transcribe` turns a recording (webm, mp4, mpeg, wav or ogg, up to 25 MB) into text with OpenAI speech-to-text, using the space's own OpenAI API-key account, else the host's OpenAI key unless This machine is off for the space. Only the person can dictate (bots get 403); the audio isn't stored, and the text comes back for editing, so nothing is sent before you press Send. The app has no mic button yet. (#610)

### Changed
- **Dev mode is easier to find.** It's now the first card in Space settings › General, and when kwant finds a team's repo the card says so, like **Found octocat/Hello-World in Web team. Turn it on and your bots review pull requests, show what landed and guard deploys.**, with **Turn on Dev mode** and **Details** (branch to watch and backup command). #general shows a strip, like **Code space has code: octocat/Hello-World**, whose **Turn on Dev mode** opens that card without turning anything on; **Not now** hides the strip for that space. With no repo found, the card asks for one (**Add a repo first.**), and a folder without git doesn't count as found code. (#629)
- **Long jobs on API engines send much less.** On API-key engines (OpenAI-style, OpenRouter, Ollama and the Anthropic API), once a turn's older tool results add up to more than 24 KB, they are cut in one batch to a short note with their first 300 characters, so the prompt cache keeps working; the newest 4 results, errors and results under 1 KB stay whole. The bot reads any trimmed result back in full with the new built-in `kwnt_read_tool_result`. In a 30-step test turn this sent 66% fewer bytes, and the last request was 85% smaller. The claude and codex sign-in engines are unchanged. (#620)

## [Mac 0.9.11] - 2026-11-14

kwant 0.9.11: Fix it and line notes that go to the bot you pick, a Documents tab for the files bots quote and done cards that check each part of what you asked.

### Added
- **Pick which bot fixes it.** Each open finding on a PR card now says who **Fix it** goes to, like **Goes to Ana · lead of Edge**. Press that line to pick another bot of the space from a list (a popover on desktop, a sheet on a phone, with search when the space has more than 8 bots); the default stays first: the PR's author bot, else the lead of the team that owns the repo. Line notes go the same way with **Send N notes…**, a card with no default asks you to pick a bot, and **Open task ›** opens the task once the Undo window has passed. Behind it are the new `GET /api/dev/cards/:id/recipients` and an optional `to` on Fix it and line notes (a bot of another space is a 400 `bad_recipient`); the task, and its redelivery after a restart, goes to the bot you picked. (#609, #615)
- **Add and remove a space's documents in the app.** Settings › This space › **Documents** lists the files bots quote and takes new ones: drop them in or **Choose files** (.md, .markdown, .txt or a PDF with text in it, up to 2 MB each, 200 per space). A document that's already there asks before it's replaced, and the bin removes one. Only you can add or remove documents, not a bot. In chat, a quote from a document shows a chip with the file and its PDF page; it opens the passage on its page, marked. New `POST /api/spaces/:id/docs?name=` (the file as the body, `&replace=1` to replace), `DELETE /api/spaces/:id/docs/:name` and `GET /api/spaces/:id/docs/page?file=&page=&quote=`. (#614, #613)
- **Done cards check each part of what you asked.** A lead now cuts your request into parts, in your own words, and links each part to the criteria that prove it. A finished task's check line on its Inbox done card then counts parts and names one that didn't pass, like `Partly checked: 1 of 2 parts checked; "send it to Ana": no check.` A part passes only when every criterion linked to it passed with evidence, so a bot's claim never counts. Tasks without parts read as before. The task contract (`GET/PUT /api/tasks/:id/contract`) has a new `parts` list; no migration. (#619)
- **Download receipts.** Under This week on the Mission board, **Download receipts** saves a CSV of the space's finished tasks from the last 30 days, 90 days or 12 months, with who checked each one, how, the latest verdict and the evidence (17 columns). Days are UTC, both ends included. Behind it is the new `GET /api/tasks/receipts.csv?from=&to=&state=`: `state` is `closed` (default), `verified`, `failed` or `cancelled`. The file is safe to open in Excel and Sheets (RFC 4180 quoting, cells starting with = + - or @ are guarded) and holds up to 10,000 rows (`X-Kwant-Truncated: true` when cut, and the app says so). (#611, #621)

## [Mac 0.9.10] - 2026-11-14

kwant 0.9.10: usage bars for each AI account, a Done mark and an Approve button on replies and one search for every app.

### Added
- **See how much of each AI account is left.** On Apps & accounts, each Claude or Codex sign-in shows two thin bars, like "5-hour · 93% left · resets 22:29" and "Weekly · 44% left · resets Wed 00:59"; a bar turns amber below 20% left. Claude's numbers come in with every turn. **Check now** reads them when you ask, at most once a minute and never by itself: for Claude one tiny reply on the cheapest model, for Codex its own limits read. A failed check says why, like "Codex is signed out". The model badge on a bot's avatar shows the same line, with an amber dot when its account runs low. API-key accounts show no bars. (#599, #604)
- Bots can read and quote a space's own documents: put Markdown, text or PDF files (up to 2 MB each, 200 files) in `docs/` in the space's data folder (`<data dir>/docs` for Default). A quote is checked word for word, like a web quote, and points to the file and the PDF page. New `GET /api/spaces/:id/docs` and `POST /api/spaces/:id/docs/cite`. (#601)
- Dev mode can give bots Google Chrome's Modern Web Guidance. When Dev mode finds web code in a team's folder, kwant offers a built-in `modern-web` skill once, as Proposed for every bot in the space; nothing changes until you approve it in Skills. The skill looks guidance up with a pinned `npx -y modern-web-guidance@1.0.0 search|retrieve|list`, which runs without an approval card under "Ask only when risky"; any other version, flag or chained command still asks, and turns kwant starts on its own still ask. Needs Node and the network the first time. (#605)

### Changed
- **Replies say when a job is done.** A job's final reply gets a **Done** mark after the bot's name, or what checked it: **Checked**, **Partly checked**, **Check failed** or **Not checked**. When a reply asks for your OK, an **Approve** / **Change…** row sits under it ("Ben is waiting for your OK"); Approve sends "Approved, go ahead.". The name line is now name, mark, time and **Details**, and Details says in words why that bot answered. Copy is a quiet icon, and the engine chip shows only when a bot switched AI mid-reply. (#602)
- **Find any app in one list.** On Apps & accounts, the Another app search shows Composio apps, built-in tools and tool servers from the public directory in one list, one row per app. Each row says where it comes from and how it signs in, like "Sign in with your Notion account" or "Runs on this computer · needs Node.js"; other ways to add the same app fold under the row. One status line says when a source can't be reached. (#606)
- Bots' memory search now finds notes by meaning as well as by words, with the space's own embeddings: its OpenAI API-key account or the host's OpenAI key (text-embedding-3-small), or a local Ollama with an embedding model. Without one of those it is the same keyword search as before, with no extra calls. (#603)

## [Mac 0.9.9] - 2026-11-13

kwant 0.9.9: a browser panel that follows your bot, AI use over 7 or 30 days, by model and routines that are easier to set up.

### Added
- **A browser panel that follows your bot.** When a bot opens a page in its browser, the panel opens by itself in a wide window, with the bot's name ("Ben's browser"), a Browsing now or Finished line and a Live pill, and closes again shortly after the bot is done, unless you used it. **Pages this reply** lists every page the reply opened, by title, newest first, with ● Now on the current one. Each reply that browsed gets a chip ("Ben opened 2 pages") that reopens the panel; on a phone the chip opens it as a sheet. **Point** and **Take over** sit under the preview, and **Enlarge** shows the page bigger, view only. Browser steps now carry the page's title (`page_title`, redacted, up to 160 characters) for Claude, Codex and API bots. (#588, #589)
- **AI use over 7 or 30 days.** **AI use** in Settings › All spaces › Usage switches between 7 days and 30 days. It shows the total ("$4.20 in the last 7 days"), a bar for each day, with a gap on a day without use (arrow keys move between days and read out each one), and **By model**, each model's share; a model that reported no cost says so. When nothing reported a cost, it counts fresh tokens instead. `GET /api/usage/daily` adds `models`. (#592)

### Changed
- **Routines are easier to set up.** The sidebar has a **Routines** row that opens Settings › This space › Routines. With no routines yet, one card says what a routine is, with **New routine**. The form gives examples ("Competitor prices"), shows your time zone in one quiet line ("Kyiv time GMT+2", with **Change**), picks today for a new weekly routine and has a **Weekdays** chip for Monday to Friday. Each card shows the first line of its instructions, when it runs next or that it's paused, and its schedule in words, like "Weekdays at 08:30, Kyiv time". On a phone the card buttons are 44 px. (#591)

### Fixed
- Settings no longer gets stuck on "Update checks are turned off here.": the Mac and Linux apps' update check is ready before the window first asks, and if checks still answer off, the version card asks again on its own and offers **Check again** and **Get the latest version**, a link to the latest release. (#596, #597)
- Adding or renaming a tool server to a name that differs from another one only in case, like Stripe next to stripe, is now refused with the same "already exists" error as an exact match, instead of keeping two. (#590)
- When kwant's Chrome closes right after starting, the message now leads with the line that names the error, like "Missing X server or $DISPLAY", instead of the last line, which was often D-Bus noise. (#595)

## [Mac 0.9.8] - 2026-11-13

kwant 0.9.8: a first screen anyone can start from, done items that say what checked them, a pre-push retry that lets the fixed push go, mission checks that wait for outside services, a chat that says when it only waits for your answer, routine runs that show as routines and @mentioned teammates who speak next.

### Added
- **A first screen for anyone.** A fresh install now starts with a small team, @helpers: Assistant (lead), Researcher and Writer. #general opens with "What do you want done?", your team's faces and three example asks. With no AI account connected yet, the chat says **Connect an AI account to start**, with a **Connect an account** button. Dev mode and Approvals move from the sidebar to Settings › This space › General; the space header shows them in one line ("3 bots · Dev mode · Approvals off · 1 account"), and past users get a one-time pointer to where they went. If your space already has a team, Get started's third step is **Your team**. Existing installs keep their bots and teams as they are. (#583, #585)
- **Done, and here's the check.** A done item in the Inbox says what checked it, in one box above the answer: "Checked", "Partly checked", "Failed" or "Not checked", and **Show what was checked** lists each check with its result and evidence: the task's checks, its criteria and the delivery check. A criterion marked met without evidence counts as a claim, not a check. When nothing checked it, the box says so ("Read the answer before you rely on it."), and a routine's box has **Add a check**. Inbox rows show the same word before the summary. `GET /api/inbox` carries a `checked` object on done items. (#566, #577)
- **Checks that wait for outside services.** A mission check can wait for something that finishes elsewhere, such as a store review or a build farm, instead of failing or spending bot turns on polling. A command check that exits 75, or an http check that gets its `waiting_status` or finds its `waiting_contains`, waits with the task in review and runs again every 15 minutes (`recheck_mins`). The task card says so in one line, "Waiting on ./gate.sh since 09:12 · next look 09:27", with the last line the script printed, and its checks chip reads "1 check waiting". After 72 hours (`wait_hours`) it stops and tells you once in Needs you: the check reads "Stopped waiting", and on the task you can press **Wait 24 h more** (`POST /api/checks/:id/wait-more`) or verify it by hand. Command checks get `KWANT_TASK_ID`, `KWANT_CHECK_ID` and `KWANT_IDEMPOTENCY_KEY`, which stays the same for every run of one review round. (#564, #575)

### Changed
- **Try again on a pre-push card lets that push go.** When a pre-push check stops a bot's push and you press **Ask Ben to try again**, Ben's next push of that branch goes without another approval card, once its checks pass (one push, within 2 hours). **Push anyway** lets its one push go the same way. The card then follows the push in one line, up to **Pushed · 14:32**, with a link to the new check. A production or payment approval still asks, in one amber line with **Open it**. Needs you shows one item per branch, the newest; an older card on a branch that was pushed again says it was replaced. (#571, #576)
- **A chat waiting on your answer says so.** When the only thing left in a chat is a bot's question, one amber line says "Waiting for you: Ben needs one answer to finish", with **Answer** to bring the question into view. The working card, the paused box and the red Stop hide; you can press a choice or just type your answer. The question card says how long ago it was asked, and its choices are easier to press. In the sidebar, teammates who already replied read "Done · replied here". (#567)
- **A routine's run shows as a routine.** A routine's message in a chat used to look like your own "You" message. It now shows as one row with a clock, "Routine · Morning brief", the time, and its instructions on one line; press it to read them in full. Messages you type still show as You. (#570)
- **An @mentioned teammate goes next.** In a team discussion, when the speaker @mentions a teammate ("@Cody please get the table sizes first"), Cody now speaks next, ahead of the planned order, shown as asked by the speaker. A teammate who was already planned moves up instead of speaking twice. The lead may @mention one teammate to hand them a task. (#573)

### Fixed
- On a fresh install with no AI account connected, the first message in #general no longer makes a Concierge ("Concierge changed something… Undo") that then can't answer. The reply is the setup card with **Add an account**, and the Concierge is made with your first message after an account is connected. An account that is only out of usage still counts. (#579)
- With approvals set to Don't ask, work a bot starts on its own (Loose ends, Watch, a task check, an audit, a goal draft) no longer stops for an approval card. Payments, production changes and Flight School limits still ask, and skill drafts always ask. Under Ask or Ask only when risky, these cards now say who started the turn ("Started by Loose ends, not by you, so each change asks first."), drop "Always this session", which never applied there, and Ask only when risky lets read-only shell commands through. (#569)
- When a mission task's browser stays busy through both retries, the task now ends once with a fix line in Needs you, "The browser stayed busy. Let the other job finish or close its page, then press Retry.", and AutoFix no longer runs the whole task again. A busy step that may reach outside, such as a send, gets its own line asking you to check whether it went through. Retry still works. (#563)
- Small fixes to bot budgets and model badges: a message to a paused bot shows only the pause bar, with no start, timer or Stop; the 80% line keeps the counts it was posted with; a finished budget item in the Inbox drops its meter; large counts read "2M" and "2.5M"; and a bot pinned to an AI that can't run here shows a grey dot when failover is off. (#582)
- **Add** on a tool from the public directory in Find a tool now fills in a name that works ("ElevenLabs Voices" becomes `elevenlabs-voices`), so **Add & test** no longer fails until you rename it. You can still change the name. (#584)
- In the live browser view, a page's own file picker, such as TikTok Studio's "Select video", opens a **Choose file…** sheet now instead of doing nothing. Pick a file, watch it upload, and the page gets it as if you had picked it there. It takes the same files as chat attachments: images, videos, PDFs and text files, up to 20 MB (videos 100 MB). (#578)

### Fixed
- In the live browser view, a page's own file picker (TikTok Studio's "Select video", for one) now opens kwant's own **Choose file…** sheet instead of doing nothing, since the screencast can't show Chrome's native dialog. Choose a file, watch it upload, and the page gets it as if you'd picked it yourself.
- The page's own file picker: dropping a file onto the sheet, a focused OK when the page itself closed the picker, a Cancel while uploading, a byte-count progress bar, and a failed answer (not just a lost picker) can now be retried instead of always going "gone". (#578)

## [Mac 0.9.7] - 2026-11-13

kwant 0.9.7: your bot itself at work while a reply is coming, a mark on each bot's avatar for the AI it runs on and one search box to find a tool and add it.

### Added
- **Your bot at work while a reply is coming.** Before the first words of a reply arrive, the bubble shows the bot's own avatar at a small pixel laptop, typing, with "Ben is working on it" next to it, instead of three grey lines. In a team chat it's the bot that is speaking. The first words fade in where the picture was, at the same height, so nothing jumps. With reduced motion on, the picture stands still, and screen readers hear "Ben is working on the answer". Phones keep the status strip. (#562)
- **Each bot's AI on its avatar.** A small mark at the bottom left of a bot's avatar shows the AI it runs on: Anthropic, OpenAI, xAI, Ollama, a chip for a custom engine, or ✦ when Laya picks the model. While a bot works, the mark shows what it runs on right now and changes if the bot moves to another engine. A resting bot that Laya picks for shows its last reply's mark, faded, with a small ✦. A pinned bot whose engine is signed out, off or not set up is greyed, and the tooltip says why, for example "Runs on Claude · Sonnet · signed out"; running out of usage doesn't grey it. The sidebar name tooltip says the same. For apps: a `turn_runs_on` event when a turn starts and on failover, and `last_ran_on` for each bot in `GET /api/kwants`. (#554, #560)
- **Find a tool.** One search box finds a tool to add, in Add a tool and on Apps & accounts. Suggestions start from the first letter and forgive typos and short names ("gmial", "11labs", "pg"). Results come in three groups: Built in, Through Composio, and From the public directory, a copy of the official MCP Registry that kwant refreshes every 6 hours. Add & test installs a tool from there in one step. Connecting a Composio app before Composio is set up asks for the key right there. The Composio card shows the apps connected and which bots use them, with Replace key, Turn off and Remove. (#552, #555)

### Fixed
- Apps & accounts › Another app › Through Composio now finds any app Composio has, such as ElevenLabs, not only its popular ones. (#568)
- Signing in to tool servers that accept a client ID document instead of letting apps register themselves, such as ElevenLabs, works now. kwant uses kwant.si/oauth/client.json when it runs on this computer, or serves its own at /api/mcp/oauth/client.json over https. A server it still can't sign in to says why and what to do instead, with no Retry. (#574)

### Fixed
- **Find any Composio app by its name.** Apps & accounts › Another app only searched Composio's 120 most popular apps, so "ElevenLabs" said "No Composio apps match". Now a name the popular list doesn't have is checked with Composio itself, through Composio Connect, or on the app's public page on composio.dev when Connect can't answer (only the app's name is sent). "ElevenLabs", "elevenlabs" and "Eleven Labs" all find ElevenLabs, ready to connect. When nothing is found, the line says why and what to try: the app's full name, trying again if Composio couldn't be reached, or asking a bot. Answers are kept for 10 minutes.

## [Mac 0.9.6] - 2026-11-13

kwant 0.9.6: a team suggested from your own words, an Inbox that shows what your bots finished while you were away, bots that carry on or ask you when they stop, one Settings card that says if you're on the latest version and a Chrome that sites see as normal Chrome, with a window for Google sign-ins.

### Added
- **A team from your words.** Write what your bots should do in the "What should your bots do?" box on the Get ready card, from **Describe your own** in the sidebar, or with "Describe what this team should do" in New team, and press **Suggest a team** (10 to 1000 characters). One of your ready AI accounts drafts it, without tools, usually in under a minute. The **Suggested team** sheet shows 2 to 6 bots with the lead first: untick or rename them, or **Try again** with the same words, then **Create team**, with Undo. A drafted team never gets tools, accounts or routines from the draft, and its pinned instructions quote your words. (#545, #551)
- **Done while you were away.** The Inbox has two groups, **Needs you** and **Done while you were away**. Done items stay for 7 days, seen or not, and the badge counts only the ones you haven't read. Each one shows what ran, when and why, then the answer with **Open in chat**, a **What Ben did** trail with times, and **Why**: what was asked, or the routine's instruction with **Edit routine**. Chips say "Read only · changed nothing" or "No checks set · Add one". **Looks good** and **Ask Ben to redo…** answer it, and Roll back is hidden when nothing changed. A routine's run folds into its review, a lead's `Done:` line brings a team job in, and an approval's title is its own question. In a routine's History, each run has **Open result ›**. (#539, #543)
- **A stopped bot carries on or asks you.** When a reply in your own chat stops before it's done, it either continues by itself, a limited number of times, or leaves you exactly one ask: one line in the chat with **Retry** or **Continue**, and one item in the Inbox's **Needs you** that says what stopped and why. The item closes when you write in that chat, when the bot's next reply there finishes, or when Retry or Continue runs. When kwant restarts in the middle of a reply in your own chat, that reply continues by itself once. If it can't, you get "Ben's reply was cut off when kwant restarted. Retry in the chat sends your message again." A failed hand-off or routine run keeps its one Inbox entry (a routine's now says why), and a mission task kwant stops gets one line in its chat. (#541)

### Changed
- **One card for your kwant version.** Settings has one **kwant bots** card in place of About and the list of earlier versions. It says "You're on the latest version" with **Check again**, "kwant bots X is available" with **Update**, or "Couldn't check for updates" with **Try again**; it never says you're on the latest version when it couldn't check. In the Mac app, **Update** installs the new version. On a server it opens **How to update**, with one command and **Copy**; on the Windows beta it links the new installer. A kwant server outside the Mac app now checks for a new version 5 seconds after it starts and then every 6 hours (`KWNT_UPDATE_CHECK=off` turns this off). The Mac app checks every hour, and again when you open Settings. (#547)
- **Google sign-in in kwant's Chrome.** kwant's Chrome now tells sites it is Chrome, with Chrome's own version details, and no longer marks itself as automated. kwant prefers an installed Google Chrome over Chromium, and nothing is injected into pages. Google still refuses sign-ins in a Chrome without a window, so the live view then says "Google only allows sign-in in a normal Chrome window." with **Sign in in Chrome**. On a computer with a screen, that opens Chrome in a window for the sign-in, and it goes back to no window once you're signed in. (#549)
- The Mac app build in CI gets 65 minutes instead of 45 (the whole job 105), because the universal build now takes 38-42 minutes and kept hitting the old limit, mac-v0.9.5's tag build included. (#561)

### Fixed
- A new space no longer shows the main space's Get started card with "Keep the starter bots: Architect, TechLead and DevOps". Outside the main space the card shows only while nothing can run there yet, and its step 3 reads **Keep the bots you have** with that space's own bots. (#553)
- When kwant's own Chrome closes right after it starts (a missing library, a sandbox refusal), kwant stops waiting at once and says "kwant's Chrome closed right after starting" with Chrome's exit code and last lines, instead of waiting out the debugging port and reporting a timeout. (#557)
- When a mission task's browser step finds kwant's browser busy, the task waits and tries again by itself, after 1 minute and then 2 minutes, and says so in the mission's chat ("retry 1 of 2"), instead of failing at once. Steps that act outward, such as sending, are never re-run. If the browser is still busy after both tries, the task fails as before, with one notification. (#559)

## [Mac 0.9.5] - 2026-11-13

kwant 0.9.5: apps and AI accounts on one settings page, a monthly budget for each bot, one clear line when a bot's connection stops working, and a team browser that recovers when it's busy.

### Added
- **Apps & accounts.** Connections, Tools and Accounts are now one settings page. Apps are tiles (Gmail, Google Calendar, Slack, Notion, Shopify, GitHub, and any other app you find through Composio), AI accounts say which bots use them, and MCP servers and Telegram sit under **Advanced**. Connecting an app takes 3 steps in one sheet: open Composio, paste your Composio link, and pick the bots that may use it. No bot is picked for you, and picking one turns Composio on for that bot. Old addresses, such as Settings › Connections, open the new page. (#542)
- **A monthly budget for each bot.** In a bot's settings, **Usage › Monthly budget** sets a limit in tokens, in dollars, or both. It's off until you set it. At 80% the bot's sidebar row gets a small amber meter, its chat gets a note, and the Inbox gets a Needs you item. At 100% the bot starts nothing new: its row and chat say "Paused: monthly budget reached", with **Raise the limit** and **Continue this month**. Settings › All spaces › Usage lists every bot's budget in this space. (#536)
- **One line when a connection stops working.** When a bot's tool fails because of the connection, the chat gets one line for it, for example "GitHub stopped working for Ben: it needs you to sign in again. Reconnect". It covers an expired sign-in, a Composio app that needs connecting again, a server that didn't start, and one that stopped responding. There's at most one line per connection per turn, and none when a retry within 20 seconds fixed it. Lines only you can fix also show in the Inbox, and the line adds "It works again." once a later call works. (#537)

### Changed
- **The team browser recovers when it's busy.** A page nobody has used for 10 minutes stops its videos and sounds and is frozen, and an idle team page is cleared after 2 hours, with its sign-ins kept in the team's cookie jar. When the browser is busy, kwant tries again for up to 45 seconds and closes other idle pages to make room. If it still can't, the bot gets "The browser isn't responding right now… retry the same step in a minute" instead of a Docker error, and the live view says "The browser isn't responding. Reconnecting…". The Docker message now appears only when the browser really can't be reached, and checking the browser's status never opens a page. (#544)
- **No daily cap on Dev mode model calls.** Dev mode no longer stops at 30 model calls per space per day ("Today's 30 Dev mode model calls for this space are used up"). Its calls count toward the space's daily spending stop and each bot's monthly budget, like any other turn. Cards that failed on the old cap in the last 3 days are written again when kwant starts. A server can still set a cap with `KWANT_DEV_CALL_CAP`. (#550)
- **Fix it works on a person's PR.** On a Dev mode card for a PR that a person wrote, **Fix it** and line notes used to go nowhere. Now they go to the lead of the team that owns the repo. The lead is told to push new commits and never rewrite the person's, or to open a draft PR that links the original when it can't push there. If no team owns the repo, the card says to add it under Manage team › Git Repo. (#546)
- **Bots ask you to connect an app with a card.** When a bot needs an app you haven't connected through Composio, it posts a card for you to connect it instead of pasting a sign-in link into the chat. kwant's server can now also set up Composio from your API key alone and list Composio's whole app catalogue; a key Composio refuses gets a clear message and nothing is saved. (#548)

## [Mac 0.9.4] - 2026-11-12

kwant 0.9.4: bots don't stop after a failed step. They try again or another way, and when nothing works they say what's blocked and what would unblock it.

### Changed
- **Bots try again after a failed step.** When a step fails or is refused, for example a command that errors or a terminal that's turned off, a bot tries it once more, then tries another way to get the same result. A step you declined isn't tried again. Before, a bot could end its turn on "I'll check the file sizes next" with nothing run after it.
- **A clear ending when a bot is stuck.** If nothing works, the bot's last line starts with `Blocked:` and says what is blocked and what would unblock it, for example "Blocked: terminal commands are off for this bot on the shared Mac. Allow Terminal for this team on that computer, then say continue." When a team's lead ends this way, you get a question card with that line, and your answer lets the team carry on (#535).
- **One more turn when a reply stops on a plan.** If a step failed and the reply still ends on "I'll…" or "Let me…", kwant gives the bot one more turn to do it or say what blocks it. If that turn only promises again, the reply ends with a short kwant note that it stopped after a failed step.

## [Mac 0.9.3] - 2026-11-12

kwant 0.9.3: each bot job gets its own page in its team's browser, so a sign-in that one bot waits on no longer stops the team's other bots.

### Changed
- **Each job gets its own browser page.** Before, a team's bots shared one browser page, and a sign-in or CAPTCHA step held it for the whole team: while one bot waited for you to sign in to TikTok, another bot in the same team couldn't open Google Flow. Now each bot gets its own page in the team's browser for each chat it works in, and a step holds only the page it's on, so the team's other bots keep working. The pages share the team's sign-ins, so signing in on one page counts for all of them. A team has at most 4 job pages at once. A page nobody has used for 30 minutes closes, and a page whose bot is still working is never closed. A 5th job waits up to a minute for a page, then says "All 4 of this team's browser pages are in use by other jobs." Your own browsing, and bots working outside a chat, use the team's shared page as before. (#531)
- **The browser view shows the page that needs you.** When a team has 2 or more pages, a strip above the address bar lists them by bot and site, for example Architect on tiktok.com. The team's own page is "Shared", and a page that needs you has a yellow dot. The view goes to the page of the newest open step, and **Open browser** or **Solve it** on a card opens that card's page. Pick a tab to watch another page: a new step then marks its tab without moving you. While you have control, the other tabs wait ("Hand back to switch pages"). The address bar opens sites on the page you're looking at. (#532)

## [Mac 0.9.2] - 2026-11-12

kwant 0.9.2: teams keep going until the job is done, "Continue with Google" and other sign-in popups open in the bot's live browser view, and Bitwarden accounts with two-step login connect.

### Changed
- **Teams keep going until the job is done.** You no longer have to type "continue" when a lead stops halfway through a job. After a teammate reports back, each turn of the lead now ends in one of three ways: it hands the next step on (or does it itself), it asks you with a question card, or its last line starts with `Done:` and says what it checked. If a lead stops without any of these, kwant gives it another turn that quotes your request, at most 2 for each message you send. After that you get one card, "<Lead> stopped before the job was done: … Keep going?", with **Keep going** and **That's enough for now**. A question on the last line of a lead's reply becomes a question card straight away. Writing in the chat or pressing Stop always wins. There is no switch in Settings for this yet: a `keep_going_turns` row in kwant's settings table changes the number of extra turns (0 turns them off, at most 5). The 64 hand-off **Continue**, the loop guards, budgets and approvals for sending, paying and signing in work as before. (#526)

### Fixed
- **"Continue with Google" and other sign-in popups open in the live view.** When a page opens a popup window, such as "Continue with Google" on TikTok, the bot's live browser view and its browser tools now move to the popup, so you or the bot can sign in there. When the popup closes, both go back to the page that opened it. Before, the popup opened out of sight and the button seemed to do nothing. Pages opened by anything other than the bot's own page are never followed. (#524)
- **A lead no longer misses a teammate's result.** If a new hand-off started just before an earlier teammate's result was reported, the lead could wait for the new one and never hear about the earlier one. (#526)
- **Bitwarden accounts with two-step login connect.** kwant now uses the same device for every try while you connect, so the code Bitwarden emails to confirm a new device is accepted. A two-step code that Bitwarden refuses now says the code wasn't accepted and keeps your master password, instead of reporting a wrong master password. Thanks to skullsdev. (#527)
- **A Telegram approval card no longer keeps an Allow once button that does nothing.** Before, if you switched off Allow approvals from Telegram while a card was still on its way, the card kept its Allow once button, and a tap was refused. Now the button is removed as soon as the card arrives. (#529)

## [Mac 0.9.1] - 2026-11-12

kwant 0.9.1: bots hand work to each other without stopping to ask you, hand-off cards catch up after a lost connection, and TikTok's QR sign-in no longer freezes the bot's browser.

### Fixed
- **Hand-offs keep going without you.** A lead can @mention the same teammate as often as the work needs. The old limits of 4 hand-offs to one teammate and 16 for one message are gone, so a chain no longer pauses for **Continue** at the 5th mention. Loops stop on their own instead: the same task sent word for word to the same teammate again is skipped with "already asked X exactly this in this request", and a teammate whose last 3 tasks here failed is skipped with "X failed its last 3 tasks here: do it yourself or give it to someone else". The lead sees why and carries on; your next message resets it. A task that failed may be sent again as it was. Only 64 hand-offs for one message still pause with a **Continue** notice, and after you continue, the count starts again. (#520)
- **Hand-off cards catch up after a lost connection.** When the app lost its live connection while a teammate worked, its card could stay on "Waiting for X" after the hand-off had finished. Now the app checks every open hand-off again when it reconnects, without a page reload. (#521)
- **TikTok's QR sign-in no longer freezes the bot's browser.** TikTok's sign-in page keeps asking to open its own app (`bytedance:`) from a hidden frame. kwant reloaded the page each time, which made a new QR code and asked again, until it gave up and the live view stopped taking clicks. kwant now blocks frames that try to open another app before Chrome asks, so the page keeps working, and it reloads a page at most once per app a minute. Web, `srcdoc`, `data:` and `blob:` frames still load. (#522)

## [Mac 0.9.0] - 2026-11-11

kwant 0.9.0: a second check and one place to review a bot's work, roll back even after you approved it, notes on diff lines and on the page a bot is looking at, a worktree for each bot task, and one order for what needs you.

### Added
- **Review a bot's finished work in one place.** Inbox › New has a **To review** group, highest risk first, and on a wide screen each item opens beside the list. An item shows its verdict (Pass, Fail, Needs you or Not checked yet), who checked it, a **Couldn't check** list with the reason for each, and folds for **Decisions**, **What done looks like** and **Evidence**. Press **Approve**, **Send back to Ann** (your note becomes a new criterion) or **Roll back**; **Review in Inbox** on the Mission board and on a Dev desk review card opens the same item. If an action is held, you Deny it or Allow it once before Approve goes through. If the files changed after the check, nothing is approved and the item moves to Failed or stuck. (#503, #504, #506)
- **Approve the low-risk passes together.** When two or more low-risk items passed every check with high confidence, a **Low risk, checks passed** card offers **Approve all N**. It approves them one at a time, and **Stop after this one** stops it. An item with a held action, a Needs you verdict or anything it couldn't check is never in the batch. (#504, #506)
- **A second checker looks at the work before you do.** When a Mission board task moves to review, a teammate on another model (or on another tier of the same engine when no other is set up, and it says so) runs its checks again in a clean copy of the files. It never writes to the task's folder, and for high-risk work it also makes small changes to the code to see if the tests notice. It says Pass only when kwant ran a check again itself; a first Fail goes back to the bot, and a second Fail or a Needs you comes to you. It's on by default, up to 10 checker turns a day; to change that, set `verifier` and `verifier_daily_cap` with `POST /api/settings`, as there's no switch in the app yet. (#502)
- **Say what done means and what must not change.** A task can carry a contract: criteria marked Met, Not met, Not checked or Claim only, paths that must not change, open issues and risk flags. The bot and its lead fill it in with the `task_contract` tool; the bot can't drop or reword a must-not-change path, and a lead won't pass a criterion that has a claim but no evidence. You see the criteria in the Inbox item and can set the contract with `PUT /api/tasks/:id/contract`, as there's no editor in the app yet. On a low-risk task, changing a must-not-change path doesn't fail the check on its own: the Mission board task view shows an amber line, "Ann changed `config/prod.yml`, which this task said must not change. It was still approved because the task is small." (#502, #514)
- **Roll back work, even after you approved it.** **Roll back** puts back only the files the task changed, as they were before the run, and lists what already left this computer and can't be undone. A safety checkpoint is taken first, so you can **Undo the roll back**. For a verified task the approved record stays: a copy of the task is made from before the run and waits on hold until you press Run. Rolling back approved work shows when it was approved and moves the bot down one Flight School tier for that kind of work, once per approval, and only you move it back up; a task whose PR was merged from the Dev desk can't be rolled back here. (#502, #503, #515, #516)
- **Point at the part of the page you mean.** In Watch live, press **Point** in the browser pane, then click the part of the page you mean (tap on a phone; ↑ picks a wider part, Esc stops). It goes into your message as a chip, up to 5 per message, and the bot gets the page address, a selector, the element's HTML (trimmed), its size and styles, and a picture of it. Point only reads: it needs no control, never clicks or types in the page, and the page's own scripts can't see it. It works in Local Chrome too, is hidden while you've taken over, and doesn't reach inside shadow DOM. (#487, #489)
- **Leave notes on diff lines and send them together.** On a Dev desk review card, press the button beside a line, or shift-click or drag for a range, to write a note. Notes stay on the card as drafts until you press **Send 3 notes to Ann**, and the bot gets them in its chat with you as one message, with each file, line and code. After its next push, each note says "Changed in …" or "Still open". Nothing is posted to GitHub. (#488, #491)
- **CI failures and review comments go back to the bot that made the PR.** When a check fails or someone leaves a review comment on a bot's pull request, kwant sends it to that bot as one Fix-it item in a **Fix-it: owner/name #N** chat, with the end of the failing check's output or each comment with its file and line. Each thing is sent once, at most 3 Fix-it turns per PR a day; past that it waits in Needs you, and archiving the chat stops it for that PR. When the PR goes green, a fresh-eyes reviewer that didn't write it posts MERGE, HOLD or DO NOT MERGE in that chat as advice. Nothing here merges, pushes or writes to the PR. (#490, #509)
- **A worktree for each bot task.** The Dev desk has a **Worktrees** tab, grouped by repo, with a count of what needs you and what's working on each repo's header. **New worktree** makes one from a new or existing branch, for a bot or for "Nobody (just me)"; with a bot, a chat named after the branch opens, and in that chat the bot works in the worktree's folder. **Remove** never deletes the branch, and a checkout with changes lists them and needs "Remove anyway and lose these N changes" ticked. Only you can make or remove a worktree, and ones made outside kwant are listed but can't be removed here. (#486, #493, #510)
- **Build folders are cleaned an hour after a task.** In a worktree kwant made, an hour after the task finishes, kwant deletes only `node_modules`, `dist`, `target`, `.next` and `.turbo` folders that git ignores and that hold no tracked file. The worktree's line says when, with **Keep it** to skip it and **Clean now**. It never cleans inside `.git`, through a symlink, or while a bot works there. (#486, #493)
- **Watch a mission and check what it claims.** On the Mission board, press **Watch** on a mission and pick the bot that checks. When the mission stops, that bot gets one turn to check each claim with the browser, page source, attachments and facts, and anything that would write asks you first. A claim that doesn't hold sends its task back, the report shows "Claimed vs checked" and what the watcher did, and anything that needs you is in the Inbox. From the chip you can **Check again now**, **Change who checks** or **Stop watching**. (#511, #513)
- **Bots leave notes about their tools.** When a tool didn't work, has a tip, or is missing, a bot can file a note, and a grey line in the chat says so. Settings › Connections starts with **Notes from bots**: filter by Didn't work, Tip, Missing or Fixed, **Add a note** yourself, and **Mark fixed**, edit or reopen one. Bots with the same tools get the open notes in their later turns, at most 10, marked as hints, and your edit wins over the bot's. A bot can add 5 new notes a day. (#507, #512)
- **Set a monthly budget for a bot (API only).** A bot can have a monthly limit in tokens, dollars or both, set with `POST /api/kwants/:id/budget` and `{"budget_tokens": …, "budget_usd": …}`, where 0 turns a limit off; there's no setting in the app yet. At 80% you get a note in your chat with the bot. At 100% it finishes the turn it's on, then starts nothing new, and later messages wait until you raise the budget, continue for this month (`POST /api/kwants/:id/budget/continue`) or the next month starts. Other bots keep working, and one long turn can go past the limit. (#495, #508)
- **Messages to a busy or stuck bot wait, and say why.** When a bot is waiting on you in another chat, on an approval or a browser step, or is stuck, your message to it is saved at once and its turn waits. A line under your message says why, such as "Queued for Ann: Ann is waiting for your answer to its question (14:02). It goes through when you answer." If the bot stopped after 2 tries, the line has **Try again**. Hand-offs from other bots wait the same way, and the bot that sent one is told. (#499, #510)
- **See when a bot is stuck or quiet.** A bot stuck on its AI is listed under Stuck with the reason, such as "Stuck: Claude stopped answering" or "Stuck: stopped after 2 tries · 14:05". When a turn shows no step for 15 minutes, you get one notification, "Ann is quiet". For scripts, `GET /api/bots/status` gives each bot's status with its reason, since when and its last step. (#499, #510)

### Changed
- **One order for what needs you.** The sidebar, the Inbox and the phone's Chats tab sort bots the same way: needs you, stuck or failed, to review, finished but not read, working, waiting. On the desktop a **Needs attention** block sits above Channels with up to 5 rows, then "and 3 more in Inbox", and team headers show dots for what's inside. In Needs you, the oldest ask comes first. (#494, #510)
- **A bot's other chats wait while it waits on your answer.** While a bot has a question open for you, messages to it in its other chats wait. A message in the chat where it asked is still the answer. (#499)
- **Review on the Mission board goes through the Inbox.** A task in Review shows its verdict and a **Review** button that opens it in the Inbox, in place of Mark verified and Send back. Dismiss and Try again stay on the card. (#506)
- **Changing a bot's model starts its Flight School scorecard again.** The scorecard counts only tasks since the change, or the last 30 days if that is shorter. (#502)

### Fixed
- **A retried send arrives once.** For apps and scripts that use `POST /api/chat/send`: with a `client_message_id`, a second send with the same id in the same chat within 10 minutes answers `already_delivered` and saves nothing, even when the two sends race. kwant's own composer doesn't send one yet. (#499, #509)

## [Mac 0.8.2] - 2026-11-10

kwant 0.8.2: files dragged in from Finder or Explorer land in the chat again.

### Fixed
- **Dropping files on a chat works again.** In 0.8.0 and 0.8.1, dragging files from Finder, Explorer or your desktop onto a chat showed the drop card, but letting go did nothing: no file chips and no upload. The card closed a moment too early, before the chat got the files. Now the files land in a bot's chat, a team chat, #general and a message to an @mention. A new test drops real files through the browser's own drag path, which the old tests didn't. (#497)

## [Mac 0.8.1] - 2026-11-10

kwant 0.8.1: fixes from the 0.8.0 checks. A "needs you" notification opens the chat it came from, a team chat points to the pre-push checks its bots are waiting on, and each bot looks the same everywhere.

### Changed
- **Pre-push checks show in team chats.** In a team chat or channel, each member bot's newest pre-push card from the last 24 hours shows as one line: the ones that need you first, at most 3, then "+n more in the Inbox". Open goes to the card in the bot's own chat, where its buttons stay. (#483)

### Fixed
- **A "needs you" notification opens the chat it came from.** Clicking a notification that a bot needs you (an approval, a question or a step only you can do) now opens the team chat, channel, thread or direct chat where it asked, and an approval scrolls to its card. This works for the web app's notifications, a phone's and the Mac menu-bar pill's. If that chat is gone, it opens the bot's direct chat and says so. (#485)
- **One look per bot.** A bot now has the same avatar in the sidebar, its replies, the working line, the cards and the Ask chips. Before, a bot whose name suggested another look could look different in its replies, as TechLead did in teams made from the coding template, which saves it with the Architect look. (#492)
- **A follow-up no longer asks again for a picture already shared.** When a change takes more than one turn, kwant counts the pictures any of them shared, so a continuation doesn't end with "No picture was attached". (#482)
- **"Try again" after a change picks the work up again**, even after you cancelled it. So do "again", "retry" and "do it". "Stop", "never mind", "cancel" and "no" don't. (#484)
- **The working line names the bot** ("Ann is getting started") when you open a chat while it's replying, instead of the chat's name, and on a phone it sits in the message box as on the desktop. A queued message's last word no longer sits alone on its own line. (#481)

## [Mac 0.8.0] - 2026-11-10

kwant 0.8.0: bots that do the work and show it, bring your bots from more places, a second pair of eyes before code is pushed, and drag and drop into any chat.

### Added
- **Bots that show their work.** When you ask to see something, the bot shares the screenshot in the chat as its own picture, under its reply, once (no repeats, no "@space" sender). A change you can see, such as "the button isn't aligned", gets a before and an after picture. A reply that says "here's a screenshot" but shared none gets the turn's last screenshot added, or says plainly that it has none. Before a bot starts on a message in a team chat, kwant works out what you expect back (a picture, a link, a file or an answer) and checks the reply delivered it; a miss is picked up once on its own when your words asked for it. (#468, #469, #474, #477)
- **Bots act instead of asking.** The approvals setting you chose now reaches every engine (Claude, Codex, Grok and API keys). With approvals off, bots do the work instead of offering it, look first instead of asking you what they can find, and ask one decision at a time. They still ask for sign-ins, keys, payments and anything that reaches other people or can't be undone. (#470)
- **Follow-ups keep going.** A short follow-up such as "show me" or "again" keeps the effort of the work it continues. A second message to a bot that is still answering in the same chat waits its turn, and a grey "#1 in line." line under the running reply says so. A turn that stalls is retried once on its own. (#467, #476)
- **Drag and drop into any chat.** Drag files from Finder, Explorer or your desktop anywhere onto a chat: the whole chat is the drop target, and it says which bot gets them and what can't be sent before you let go. It works in the web app and in the Mac, Linux and Windows apps. (#478, #479)
- **Bring your bots from more places.** Import now reads OpenClaw and Hermes Agent workspaces, Codex's AGENTS.md, Paperclip companies and ai-employees, as well as everything it read before. **Found on this computer** (desktop apps) lists the agents, skills and workspaces in the usual folders by name and count only, and reads nothing until you pick one. **Folder** packs only the files an import reads, never sign-in or key files. **GitHub link** imports from a public GitHub repo and shows its licence first. Imported routines arrive paused, and the preview says what was left out. (#455, #459, #471)
- **Checked with fresh eyes.** Dev mode reviews and the Swarm Auditor now run in a fresh turn with no chat history and no reviewer memories, so a reviewer judges the work, not the conversation. Before a bot's `git push`, a **pre-push card** runs the checks (secrets, new packages, weakened tests) and lets the push go only when they're clear. **Push anyway** needs your reason, covers that one push only, and is saved on the card. See docs/dev-mode.md. (#456, #458, #475)
- **Pre-push card follow-ups.** kwant's own GitHub tools that write files to a branch (`push_files`, `create_or_update_file`, `delete_file` and Composio's GitHub file tools) now wait for a pre-push card too, and must name their branch. An override now lets exactly one push go: the next push of the same commit waits for the person again. A plain `git push <remote> [<branch>]` of a branch runs pinned to the commit kwant checked; a tag or any other ref (`refs/notes/…`, `refs/pull/…`) runs as written, gated by its card. GitHub tools now meet the production floor like `git push`: a file write to a protected branch, every pull-request merge, moving a protected branch's ref (`GITHUB_UPDATE_A_REFERENCE`), creating or moving a tag ref (`GITHUB_CREATE_A_REFERENCE`, `GITHUB_UPDATE_A_REFERENCE`), and deleting a protected branch or a tag ask the person. A check that errored (not a reviewer's own finding) runs once more on its own. A lead's review of a hand-off is labelled "Checked with fresh eyes" when it ran in a fresh-eyes turn, and the review kwant posts for a PR says when the person pushed anyway, with their reason. Fresh-eyes turns now get only an allowlist of kwant's tools, so a new tool is off in them until it is added. **Known limits:** the card doesn't see shells kwant doesn't run (Codex's own shell, VM mode), git aliases, `gh`, `git.exe`, `"$(which git)"` or scripts that push, or a person's own Claude settings that allow `git push`; tokenless loopback calls to person-only routes need `KWNT_REQUIRE_TOKEN=always` to close; a command substitution runs before the push it sits in; and a bot's non-kwant MCP servers stay on in fresh-eyes turns. See docs/dev-mode.md. (#456 follow-up)
- **kwant's own browser on Windows and Linux ARM.** When no Chrome is found, kwant can now download Google's Chrome for Testing on 64-bit Windows and on Linux ARM (aarch64) too, as it already did on Mac and Linux x64. On Windows it's kept in `AppData\Local\kwant\chrome` in your user folder. (#457)

### Changed
- **The working line sits in the composer.** On the desktop, "Architect is getting started · 0:04" is one quiet line just above the message box, lined up with it, instead of a card above the composer. (#464)
- The queued chip is grey, like the queued line, and the "Files changed since this preview" message stays until you act on it. The key protection setting is named **Protect your keys from tricked Claude bots**. (#460)

### Security
- **On a Mac, Claude can't read your sign-ins or kwant's secrets.** When a Claude turn runs on the Mac itself, kwant denies its tools the Claude, Codex and Grok sign-in folders, the Keychain folder and kwant's own vault, token and database. A stricter sandbox is available with `KWNT_MAC_SEATBELT=1`. (#463)
- Folder walks for undo points stop at a depth and size limit, only kwant's helper may start git for a bot, a folder an isolated bot used can be forgotten, and a bot in key protection gets read-only git hooks. (#462)

### Fixed
- **A bot's Enter now submits forms.** When a bot pressed Enter in kwant's browser, the page saw the key but a search box or login form never sent. Enter, Tab, Backspace, Space, the arrows and single characters now go out as a real keyboard sends them. A key kwant can't press, such as `Control+a` or a whole word, is refused with a hint to type text instead. (#457)
- Every pull request now builds the web part of `docker compose up --build`, so a source build can't break unnoticed again as it did in 0.7.6. (#457)
- **Deleting a bot no longer fails with "database error".** A team or channel the bot led could list a bot that no longer exists, or the chat search index could be out of step with the chat. Either one stopped the delete. kwant now skips the missing bot when it picks the new lead, and repairs the search index and tries again. If a delete still fails, the dialog says why in plain words. (#465)
- **Undo of a ready-made team or an import** works even when the chat search index is out of step. (#473)

## [Mac 0.7.7] - 2026-11-09

### Added
- **Run Claude inside the VM (Linux, off by default).** In VM mode, a new switch under the VM card, **Run Claude inside the VM**, runs each bot's Claude replies in a container of its own with no network. Your real key or sign-in stays outside: kwant's broker passes on only the Anthropic calls Claude needs and refuses the rest. Each reply may make 200 model requests. Claude's own web search and fetch are off while isolated, so bots use kwant's browser tools instead. Codex, Grok and Claude API-key accounts still run on this computer, and the chips under the switch show where each one runs: Isolated, Stopped or Not isolated. If isolation can't start, the reply stops with a notice card that says why and links to the setting, and nothing runs unprotected. When Docker isn't running the switch is greyed out, but a switch that's already on can still be turned off. A conversation waiting for a bot's other replies now shows a grey "In line" line. See docs/agents-in-vm.md for what it does and doesn't protect against. (#446, #450)
- **kwant for Windows (beta).** kwant now has a Windows app for 64-bit Windows. Each release has an installer, `kwant_X.Y.Z_windows_x64_beta_setup.exe`, with its SHA-256. It installs for your user only, so it needs no admin rights, and it runs kwant on your PC with the same data folder as `kwnt serve` (`.kwnt` in your user folder). The installer isn't code-signed yet, so the first time you run it Windows SmartScreen warns about an unrecognized app: click **More info**, then **Run anyway**. In the beta, the app doesn't update itself (a new version is a new installer), and Grok, the isolated computer (bots work on your own computer instead) and looking inside videos aren't available on Windows yet. Dev mode works, with one difference: in a folder that OneDrive syncs with "Files On-Demand", kwant can't safely read the repository's git files, so Dev mode asks you before every push from that folder. (#410, #451)
- **Get started offers to bring your bots.** Step 3, "Pick a team", has a new **Bring your bots** tile next to "Keep the starter bots". It opens the same importer as Space settings › Import bots, so you can bring a bot from Grok Bot, ChatGPT or Claude, or from a file, and check a preview first. A finished import completes step 3. Closing the importer without importing leaves step 3 as it was. (#449)
- **Import several bots at once.** The importer's "Upload a file" now takes several files in one pick or drop, for example every Grok Bot export you have. You don't need to zip them yourself: kwant packs them into one zip in your browser and shows one preview with every bot, plus the names of any files it couldn't read. A pick is limited to 500 files and 20 MB in all, and a zip can only be imported on its own. (#449)

### Changed
- **Dev mode reviews only fresh work.** A branch or PR gets a review card only if it moved in the last 7 days, so old branches no longer fill the desk or spend model calls. Cards on branches that went quiet go stale, and a new push brings a branch back. The newest branches are reviewed first, and Dev mode's status says how many old ones it skipped. A card that couldn't read a file now says "Couldn't read N files (no diff available)" instead of "(no diff from GitHub)". (#447, #445)
- **Every release is tested on a brand-new computer.** Before a release ships, CI starts kwant as a brand-new user on an empty machine and checks the first minutes: Get started shows, Claude installs in one click, and its sign-in starts. (#418)

### Fixed
- **A type change no longer leaves every file unread.** When a symlink in a branch turned into a file, Dev mode's review card marked every file in the change as unread. Now only that file is affected. (#448)
- **A checkpoint's git commit only comes from the task's own git files.** When a mission takes a checkpoint, kwant notes the commit the task's folder is on. It now never follows a symlink inside `.git`, ignores a `ref:` that points outside it, skips FIFOs and oversized files, and keeps the value only when it's a real 40- or 64-character commit id. Before, a bot that could write its task folder could make a checkpoint show the first 64 characters of another file kwant can read. Restoring a checkpoint now opens the task's folder strictly, so a folder swapped for a link is refused and nothing changes. (#443, #446)
- **Dev mode reads the checked-out branch safely.** The production safeguard reads which branch a bot's folder is on. A planted FIFO could stall that check, and a symlink, a hard link or a `.git` file could point it at another file. It now reads `.git` only in the bot's folder and below, never through a symlink, counts a `.git` folder as a repo only when it has `objects` and `refs` as git does, and doesn't follow a worktree's pointer out of the folder. When it can't tell the branch, a plain `git push` asks, as before. Checkpoints also skip a hard-linked git file. (#444)
- A flaky test is steady again. (#452)

### Known issue
- Undo points saved by kwant 0.7.6 or earlier in a folder reached through a linked (symlinked) parent folder can't be restored in 0.7.7. kwant refuses safely and changes nothing. New undo points work.

## [Mac 0.7.6] - 2026-11-08

### Added
- **Recipes as cards.** When a reply holds one recipe, with an ingredients list and the method, it shows as a recipe card. The card has the ingredients in their groups, numbered steps, and any times and notes. The text before and after the recipe stays as it is. The servings stepper (1 to 24) rescales every amount it can read, in kitchen fractions such as ¼, ⅓ and ½, and highlights each changed amount, with a **Back to N** button. Oven temperatures, and anything it can't read, stay as written. A screen reader hears the old amount after each change. On a wide window the ingredients and steps sit side by side. If a reply doesn't match a recipe's shape exactly, it stays plain text, and **Show as text** always gives the reply back word for word. (#424, #417)
- **Get started.** A new person's #general now starts with one Get started card in three steps: **Choose your AI** (Claude, ChatGPT, Grok or an API key), **Sign in**, and **Pick a team**. Choosing an AI installs it when it's missing. The card replaces the old welcome. (#425)
- **Sign in to ChatGPT and Grok inside the app.** ChatGPT (Codex) and Grok now sign in with a device code. kwant shows the link and a short code, you approve in your browser, and the sign-in finishes on its own, with no Terminal needed. You can sign out from the app too. Claude's sign-in works as before. (#419)
- **Codex without Node.** On a Mac or Linux computer without Node, kwant installs Codex from OpenAI's standalone release. It checks the download's SHA-256 before anything is unpacked, and refuses a mismatch without changing anything. (#420)
- **The bots' private browser without Node.** When the computer has no Chrome, kwant downloads Chrome for Testing into its own cache the first time a bot needs the browser. Bots that need the browser before it's ready wait for it. It stays quiet unless the download fails, and then Settings says why. (#422)
- **kwnt on a Linux server in one line.** `curl -fsSL https://kwant.si/install.sh | sh` installs the kwant server on Linux, on x86_64 or arm64, with Ubuntu 22.04 or newer, or Debian 12 or newer. It never uses sudo. It checks the download's SHA-256 before installing anything, starts kwnt as a user service (or in the background), and ends with your sign-in link. For a server that only listens on itself, it also prints the SSH tunnel command to reach it from your laptop. The container image is `ghcr.io/alexsergivan/kwnt`. (#436)
- **What's new, in the app.** After an update, a sheet shows what's new and what's fixed, once on each device, and on the web app when its server updates. **See what's new** on the "Updated" banner opens it, and Settings › About keeps every version's notes. (#421)

### Changed
- **kwnt reports its real version.** `kwnt --version`, the server's health check and its update status now show the release's version instead of 0.1.0. (#423)
- **First time on a Mac?** On kwant.si, Download for Mac now opens the three Open Anyway steps for the first launch, with a picture. The install guide shows the same steps. (#413)

### Fixed
- **Take over says when you're already controlling the browser in another window.** It tells you to press Hand back there, instead of retrying every second. When other chats are browsing, the Hand back button's tooltip says "Hand back first to switch browser". (#429, #434, #412)
- **Undo for a ready-made team names the exact archived chat it keeps**, including a -2 or -3 when that name was taken. (#433, #435)
- **A Jira ticket whose lead can't prepare a brief says why.** A brief is prepared only on Claude or Codex with tool checks on, and the card says so. The brief toggle and See the review now name their ticket. (#427, #431)
- **Show it once.** A failed draft shows a plain sentence instead of the engine's error. An empty trial reply says so. A draft that fails its checks says what went wrong in plain words. A start page that doesn't load records the page you were on. A password or code field you leave by typing an address is still recorded as a masked step. Readable path names in recorded addresses are no longer scrubbed. (#426, #430, #437)
- **A GitLab address without .git now works**, just as a GitHub address does. (#428)
- **After "folder in use", a ready-made team's main button says Pick another folder** instead of Try again. (#411)
- **Telegram says "your message wasn't run" only for your own message**, not when a routine or a Jira task hit the spending stop. (#416)
- Three flaky tests are steady again. (#414, #415, #432)

## [Mac 0.7.5] - 2026-11-07

### Added
- **This Mac and your servers, side by side.** The Mac and Linux app now opens This Mac and every server you add, each in its own window, all at the same time. Nothing relaunches to change place. **Add a server…** in the menu bar takes an address or a sign-in link. A server stays listed, and signed in, until you remove it, so you never type it again. The menu bar lists each place with what's waiting there, or "Sign in to see what's waiting" or "Couldn't reach it". A link to another listed place opens that place's window; other links open in your browser. **Remove a server** asks first, then signs the app out on that server, so it disappears from that server's signed-in devices. When a server can't be reached, its window says why, with Try again and Remove this server…. **Run kwant on this Mac** (on by default) can be turned off if you only use servers. The list lives in `~/.kwnt/desktop-places.json` and holds addresses only, never a token. (#388, #389)
- **Ready-made teams.** Create an Inbox, Sales or Coding team in one step. The preview shows who's in it, lets you rename them, and names any clashes, its skills, its routine (off until you turn it on) and what the team will never do. Create makes the bots, the team chat, the starter skills and the routine together, and one Undo removes all of it. **Suggest members from the code** reads a team's repo and suggests 2 to 6 bots, each with a reason and the paths it saw, and says plainly when it can't read or can't tell. (#396, #398)
- **Work from Jira tickets.** Dev mode can connect Jira Cloud or Data Center (off by default; until you connect it, nothing changes). Tickets that match your rule appear on the Dev desk's Tickets tab. A bot reads each one, writes a brief with its sources and any questions, and waits for your OK before it works. The card follows the ticket through review to landed, and shows **Matches the ticket** only when every done-when line is met. A token Jira rejects, an address with no Jira, a token that sees no projects, and Jira asking kwant to slow down each get their own message. (#393, #394, #395)
- **Watch live.** A globe on a chat's row shows that its bot is using the browser right now; click it to watch the page. **Watch** on the working strip does the same. Each chat's live view has its own `/live` address, and a notification can open it directly. With two or more chats browsing, the panel's name becomes a switcher, with the chats that need you first. (#397)
- **Telegram.** Pair one Telegram chat with a space (off by default). Write to your bots from Telegram, and get their replies and what needs you (questions, approvals, steps only you can do, and stuck bots) on your phone. Answer questions with a tap or a reply. With **Allow approvals from Telegram** on, some approvals get **Allow once** on the phone, checked again when you tap; the rest open in kwant, with the reason. The bot token stays in the vault and never appears in replies, logs or a bot's context. When the daily spending stop holds a message you sent from Telegram, the chat says so once: press Continue in kwant, then send it again. Unpair has an Undo, and Disconnect deletes the token. (#399, #403)
- **Show it once.** Hold Take over and show a bot a task once while kwant records the steps. Passwords, one-time codes, card details, secrets and anything filled in by a saved login or a script are recorded as placeholders, never as their text. kwant drafts a skill from the steps, you review and edit them, and **Try it once** runs it in the bot's chat before you approve it. The trial never changes the skill. Picks from a dropdown are recorded like any other step, and each field is named by its own label. (#402, #400, #407)
- **Install Claude Code in one click.** When Claude Code, Codex or Grok's command-line tool is missing and kwant can install it, the start picker and the engine cards show **Install** instead of a link and a Re-check. When it's done, sign-in follows straight away. If it fails, kwant says so, with Try again and the old link. (#406)

### Changed
- **A quieter working line on the phone.** The "… is getting started" line is now one small line with space above the message box, and the Ask buttons above the box are smaller. Both are just as easy to tap. Desktop is unchanged. (#405)

### Fixed
- **The Dev mode switch no longer gets stuck in "settling."** A timer that fired a moment early left the switch ignoring every press. (#391)
- **After "Which is it?" in a forge connection form, keyboard focus lands on the first choice** every time, even on a slow machine. (#401)

## [Mac 0.7.4] - 2026-11-07

### Added
- **Daily spending stop.** Settings › All spaces › Usage can cap what all bots together use in a day, in fresh tokens and in dollars (dollars count only engines that report a cost). Both are off by default. Over the cap no new turn starts, from a person message, a hand-off, a routine, a goal, a mission task, AutoFix or a connected agent; turns already running finish. Chats get one notice a day with Continue, routines, missions and AutoFix skip with `spend_stopped` without counting as failures, Needs you shows one item, and the first hold each day sends one notification. Goal checks keep running, since they use no tokens. A turn that fails mid-way counts the tokens its engine reported so far (Claude CLI and API engines). The day follows your time zone and survives a restart. In the app, the two limits sit beside today's use, the chat notice and the Needs-you item have Continue today, a tap on the notification opens that item (any other notification about no bot opens home), and a run the stop skipped reads as a skip, not an error. (#375, #382)
- **Use kwant from your coding agent.** Claude Code, Codex, Cursor and other MCP clients can ask your bots for work through `POST /api/mcp/agents` and get the reply back. Each connection is made in Settings › All spaces › Coding agents, which lists them with their spaces, bots, created date and last use, shows recent activity, and gives copyable setup for Claude Code, Codex and Cursor. Each has its own `kag_` token (shown once, stored only as a hash), reaches only the spaces and bots you pick, and is revoked at once. The agent is never the person: its messages are marked as the agent's, it can't approve anything (it sees `waiting_on_person`), and its token gets a 403 on every other route. Each connection gets up to 60 asks an hour and 3 turns at once, and its turns count toward the chain budget and the spend stop. See [docs/agents-connect.md](docs/agents-connect.md). (#376, #378)
- **Dev mode on GitLab, Gitea, Forgejo and Codeberg.** Add the server as a connection in Loose ends (kwant asks it which forge it runs) and its merge requests or pull requests get review cards with their CI, like GitHub's. A repo with no forge, or no token for it, gets a review card for each pushed branch that's ahead of the watched one, with no CI and no Post. Posting reviews is still GitHub only. Forge requests take the same address checks as git fetches and never follow redirects. (#377)
- **GitLab, Gitea and Forgejo in the app.** Loose ends adds a GitLab, Gitea or Forgejo server with its address and a token (with an optional "Which is it?" when the server can't tell), and says plainly when that server is already connected. Dev desk repo rows show their forge, and a GitLab, Gitea or Forgejo repo with no connection gets a Connect GitLab (or Gitea, or Forgejo) button that opens the same form in place. Review cards show GitLab's MR !7, say that posting there comes in a later update, and a branch with no forge reads as a pushed branch. Team settings' line under Git Repo URL names GitLab, Gitea and Forgejo too. (#379)

### Changed
- **Bots don't paste your keys back to you.** When you give a bot a key, password or token, it still does what you asked with it, but in its reply it calls it by name or by its last 4 characters instead of writing it out in full. (#381)

### Fixed
- GitHub Enterprise: paste your server's address as it is (github.yourcompany.com or yourcompany.ghe.com); kwant finds the API itself. Repos on yourcompany.ghe.com now match their connection in Dev mode. (#380)
- **"Ask only when risky" now asks before a bot adds a new package.** `npm install left-pad` used to run with no card, even though it downloads code that runs on your computer. Now adding a package the project doesn't list yet asks first: `npm install <name>`, `pnpm add`, `yarn add`, `bun add`, `cargo add`, `uv add`, `poetry add`, `go get`. A plain `npm install` of what the project already lists still runs on its own, and the approvals guide now says the same thing in both places. `npm exec`, `pnpm dlx`, `yarn dlx` and `bun x` also ask when an option comes first (`npm --prefix app exec …` used to slip through); `npm run x` now asks too. It also asks when an unusual option or a workspace name sits in front (`npm --loglevel silent install left-pad`, `yarn workspace app add x`), for starters that download and run a package (`npm create vite`, `npm init vite`, `yarn create …`), for `deno run` of a web address, `uv run --with`, `uv pip sync` and `dotnet add package`, and for a pip or npm the bot set up inside its own folder (`v/bin/pip install x`). (#381)

## [Mac 0.7.3] - 2026-11-07

### Added
- NVIDIA preset for custom servers: free models from build.nvidia.com (#365).
- **Dev mode reads any git repo.** Repos on GitLab, Gitea or any git server, and team folders with no remote, are watched with git, and what lands there shows on the Dev desk. Reviews, CI checks and Post to GitHub still work on GitHub repos only. The server needs git 2.31 or newer; without it, the desk says "Needs git on the server". (#366, #368)
- **Connect GitHub in one place.** Every Connect GitHub (the Dev desk's status line and empty state, the Dev mode toast, Dev mode setup and Team settings) opens the same GitHub form right where you pressed it: a popover on the desktop, a sheet on the phone. It no longer jumps to Loose ends. The GitHub row in Loose ends says "Also used by Dev mode".
- **Team settings say what Dev mode does with the repo.** Under Git Repo URL, one line: watched with GitHub connected, watched but needs Connect GitHub for reviews, can be watched once Dev mode is on, or read with git (reviews need GitHub).
- **Videos in chat, without the wait.** MP4, MOV and WebM files up to 100 MB can be attached and shared by bots (other files stay at 20 MB), and they play right in the chat (no autoplay), falling back to the file card when the browser can't play them. The type comes from the file's bytes, not its name. A file kwant can't take is refused the moment it's dropped, with one line naming what works; anything that gets past the browser is refused by the server right after its first bytes instead of after the whole upload. A dropped connection or a 502/503/504 retries by itself twice (after 1 s, then 3 s) before showing Retry. Upload chips show "5.2 of 8.0 MB". With ffmpeg on the server, a bot reading a video gets its length and size and up to 6 frames; without ffmpeg it is told to install it. (#372, #373)

### Changed
- **Dev mode reads commit history with git, not GitHub's API.** Each watched repo gets a copy in kwant's data folder, up to 1 GB each; a bigger repo reads "Too big to read". Repo addresses that point at this server, link-local addresses or cloud metadata addresses are refused, and https reads are pinned to the address that was checked. A team folder whose .git points somewhere else is refused. GitHub PRs, checks and logins still come from GitHub. (#366)
- **Saving a token or password while some bots don't ask first is a choice, not a wall.** The card "Before you save the token" explains the risk and offers **Save it on this server**, **Use Bitwarden** or **Make every bot ask first**. You make the "Save it on this server" choice once for the server, and a bot can never make it for you; the warning that such passwords are exposed stays. Archived spaces, and the bots in them, no longer count. Turning approvals off, or restoring an archived space that doesn't ask, with passwords on this server offers the same one-time choice. (#370, #371)
- After a wrong master password on bitwarden.com or bitwarden.eu, the Bitwarden form asks whether the account is on the other one. (#371)
- A token form waiting on Bitwarden or approvals checks again when you come back to the window, so connecting Bitwarden in another tab unblocks it. (#371)

### Fixed
- **Connect in the Bitwarden form works again.** Inside the GitHub, email and approvals forms, Connect (or Enter) reloaded the page and sent nothing; it now connects. (#371)
- **Connecting Bitwarden works with accounts whose key salt isn't their email.** kwant now uses the salt Bitwarden's server reports, and also reads the account key from Bitwarden's newer login reply. Each failed connect or unlock logs one line with what went wrong, the HTTP status and the server's host. That line never includes the email, password or codes. (#370)
- A custom server's models that have no name now show their id in the model picker instead of "[redacted]" (#365).
- A watched repo whose server lost git now reads "Needs git on the server", with the install tip, instead of "Can't read it right now. Trying again." (#374)

## [Mac 0.7.2] - 2026-11-06

### Added
- **Dev mode watches every team's repo.** A space no longer has one watched repo. Dev mode watches each team's
  repo (its repo link, or its folder when that folder is a git checkout), up to 10 per space. When there's more
  than one, every card shows its repo, and Landed and Reviews filter by repo (All · app · site). Each repo is
  checked on its own: a repo that loses its GitHub connection or can't be found shows on its own row with one fix
  (**Connect GitHub**, **Link a repo** or **Remove**), and the others keep going. The production floor, the command
  guards, approvals and the daily review limit stay the same for the whole space. **Switch** is gone, because
  there's nothing to switch between. (#359, #356, #362)
- **What Dev mode is, in the app.** Dev mode and Approvals have their own rows under the space header. The **?**
  next to Dev mode says in plain words what it does, as a popover on the desktop and a sheet on the phone, with a
  link to the guide. (#360)

### Changed
- **A new Dev mode switch.** It's a track with a knob and the word Off, On or **Off?**. The first press to turn
  it off shows **Off?**, and a second press within 5 seconds turns it off. Escape or waiting keeps it on. (#360)
- **The Approvals row shows the approval mode,** and "Off for N bots" when some bots skip approvals. The amber
  Dev mode pill in the sidebar and on the desk is gone. (#360)
- **GitLab, Gitea and other git hosts are read from 0.7.3,** not 0.7.2 as 0.7.1 said. Until then the desk names
  them, and the production floor and guards work for them.
- **Once 0.7.2 runs, don't go back to 0.7.1:** Dev mode stops making new cards there (nothing is lost; updating
  again fixes it). (#359)

### Fixed
- **The Dev desk badge and the "what landed" rollup each keep their own seen time.** Opening the desk clears the
  new reviews badge, and **Mark seen** starts the rollup over. Before, opening the desk also emptied the rollup, so
  it almost always said "Nothing landed since you last looked". (#357)
- **Opening the Dev desk from a link clears the new-reviews badge** without a reload, and a review that arrives
  while the desk is open still counts. (#361)

## [Mac 0.7.1] - 2026-11-06

### Added
- **Post to GitHub.** A Dev mode review card can go onto its pull request as one GitHub review comment, posted as
  you and pinned to the commit that was reviewed. Findings you didn't dismiss become comments on their lines, and
  the rest go in the review's text. Only your press posts: kwant never approves, requests changes or merges, and a
  bot can't post. Secrets are never posted. If your GitHub token can only read, the card says so, and if the pull
  request got new commits, nothing is posted and a new review is on its way. Posting needs **Pull requests: Read and
  write** on the token; reading still works with read access. (#340, #338) Guide: docs/dev-mode.md.
- **A new reviews badge.** The Dev desk row shows how many reviews are ready since you last opened the desk, on the
  phone and the desktop alike. (#344, #348)

### Changed
- **Dev mode turns on with one press and finds the repo itself.** There's no setup dialog. kwant looks at the
  space's teams: each team's repo link, or its folder when that folder is a git checkout. It reads this on your
  machine with no network, and a token in a remote URL is dropped, never logged or stored. A short note says what it
  found, with one fix and **Undo**. If no GitHub connection can read the repo, **Connect GitHub** takes you to
  Connections once, and Dev mode picks the repo up after that with no off and on. **Switch** lists the repos it
  found, with **Type a repo** last. GitLab, Gitea and other hosts are named, and kwant reads them from 0.7.2.
  Turning on never fails: with no repo, the production floor and the command guards still work. (#348, #344)
- **Turning Dev mode off takes two presses.** The first lifts the cover, and the second, within 5 seconds, turns it
  off. Escape, clicking elsewhere or waiting keeps it on. The off note has **Turn back on**. (#343, #344)
- **The Dev desk has a new look.** Landed cards show the commit, the pull request link (or "Direct push"), a
  diffstat for each file and a tests line. Review cards show the branch flow, a "reading the diff" line while the
  review is written, a light for each security check, and an LGTM stamp when there's nothing to fix. The production
  floor card, the desk header and its status light match. (#339, #341, #346, #347)

### Fixed
- **Payments always ask for crypto wallet sends and swaps.** A tool whose arguments carry an amount and an address
  or a crypto asset now counts as a payment, so it asks in every approval mode, even with approvals off or after
  "always allow". This catches wallet tools such as Incentiv's `send_transfer` and `send_swap`, which could run
  without a card before. Tools named with `token`, `coin` or `asset` no longer ask by their name alone. (#342, #349)
  Guide: docs/payments.md.
- **A reply that waits on your approval says "Waiting for your OK"** instead of showing a loading skeleton. (#336)
- **The production floor card reads as a sentence**, such as "git push sends new commits to main.", instead of "This
  is runs deploy.sh…". (#335)

## [Mac 0.7.0] - 2026-11-05

### Added
- **Dev mode.** Point a space at one GitHub repo and branch with the switch in the space header. It has a safety
  cover, so turning it on takes two presses, and the first time it opens a short setup. kwant reads the repo
  **read only** and writes nothing to GitHub. The space gets a **Dev desk** at the top of the sidebar with two tabs:
  - **What landed**: one plain-words card per merge to the watched branch, a **Since you last looked** roll-up,
    **Mark all seen**, and **Draft release notes** from everything since the last tag.
    A commit that reached the branch without a pull request gets a normal card with a link to the commit. (#331)
  - **Reviews**: one card per open pull request, written by a bot that didn't write the code (on a different
    engine when the space has one). It shows a rule-based risk badge with its reasons, whether the PR does what
    its task asked, whether tests were weakened, and findings you can **Fix it** (sent to the bot that wrote the
    PR) or **Dismiss**. A merge gets the **Verified** sticker only when CI is green, another bot reviewed it in
    kwant, and every finding is fixed or dismissed. (#313, #312, #314, #315, #321, #333)
  - **Before you turn it on:** Dev mode reads GitHub through the Loose ends GitHub connection. kwant's built-in
    password store only saves that token while every space and bot is on **Ask before running commands** (new
    installs start on **Ask only when risky**). Switch them to Ask, or connect Bitwarden. While the token is
    saved, approvals can't go back to Off or Ask only when risky. (docs/dev-mode.md, #329)
- **Secret and package checks on reviews.** Each review runs Gitleaks over the PR (pinned and checksum-verified)
  and checks that every new package really exists in its registry. A found secret or a made-up package always
  makes the card High risk, and the secret itself is never shown. (#316)
- **The production floor.** In a Dev mode space, pushes to the watched or a protected branch, force pushes,
  deleting branches or tags, deploy commands, destructive data commands and using a connection you marked
  **production** always ask first. There's no "always allow". A step that can change production data can't be
  allowed until the space has a backup from the last 10 minutes: the card's **Back up first** takes one. (#313,
  #314)
- **The Idea jar.** Drop an idea in from the sidebar's **+**, the phone's **Jar** tab or `/idea` in any composer.
  When a bot is free, it peeks at one idea and writes its take: a verdict, why, the effort, the risks, a short plan
  and its questions. **Do it** turns a take into a draft mission that still waits for your OK. **Later**,
  **Edit**, **Look now** and **Delete** (with Undo) are on every idea. Bots look at up to 3 ideas per space a day
  by default (Settings changes it, 0 turns it off). (#320, #324, #323, #330)
  Guide: docs/idea-jar.md. (#329)

### Changed
- **Bots can't act on text from a pull request or an idea.** Dev mode cards and idea takes run with no tools at
  all, on every engine: no MCP servers, no browser, none of the engine's own tools. A turn that can't run that way
  fails instead. (#319, #322)
- **The board's Live now row fades at the edge on a phone** while there's more to scroll. (#318)

### Fixed
- **The phone's Undo pop-up no longer covers the tab bar** in the Idea jar, and the jar's Settings row always
  shows. (#330) Screen readers hear "Undo" once on that pop-up, not twice. (#332)
- **Ideas sent with `?space_id=` land in that space.** (#329)
- **Small links on the phone Dev desk are easier to tap.** (#331)
- **codex runs at the reasoning effort you chose.** kwant passed the effort under a key codex ignores, so every
  codex turn ran at codex's default. (#325)

## [Mac 0.6.13] - 2026-11-05

### Changed
- **More room to read on a phone.** While you type, the thread bar, pins and hints step aside and the header shrinks
  to one line. The composer is a single row, **Message {name}**, that opens up when you tap it. The header's second
  line is a thread picker (**Direct chat ▾**) that opens a sheet with the bot's threads and **New thread**. The hint
  row under the composer is gone on touch screens. (#307)
- **The phone Chats tab lists everything you talk to.** **Needs you** comes first, in amber, saying what each bot
  wants (**Wants to open a pull request**, **Asked you a question**, **Needs you in the browser**). Then come
  Working, Channels, Team chats and Direct chats, in taller rows. Each bot row has one **⋯** that opens its member
  sheet. (#308)
- **Approval and question cards fit a phone.** The approval card says **Approval needed** in one sentence, with a
  full-width **Allow**. Tool names are written in words, and a bot's steps fold to **Steps · N**. Question cards
  have larger choices and **Your own answer…**. Inbox titles wrap, the engine chip shows only the model, and inline
  code wraps instead of running off the screen. (#309)
- **The mission board on a phone.** **Live now** comes first, then the lanes as tabs, then **This week** folded to
  one line. The **Needs you now** tile is now **Board tasks waiting on you**. (#311)

### Fixed
- **Taking over a bot's browser on a phone.** The page takes the size of the overlay, with a **Pinch to zoom · drag
  to move** hint. The bot gets its own page size back however you close it: hand back, Back, tapping outside, or a
  dropped connection. With two views open, the last resize wins. (#310)

## [Mac 0.6.12] - 2026-11-05

### Fixed
- **A CAPTCHA is asked in the right chat.** The **Human check needed** card now comes up in the chat of the bot whose
  browser call met the check, even when a team's bots share one browser, and in the thread it was working in when a
  bot runs two threads at once (else its channel or direct chat). It never goes to another bot or thread. Trying to
  use a browser that is waiting on you now says why. (#298, #299)
- **The CAPTCHA card is shorter.** Once the bot's turn has ended, an open card shows one line: the bot carries on by
  itself once it's solved, and nothing you do there is passed to it. On a phone the card's top line wraps as a
  sentence and its icons keep their size. (#302, #304)
- **Bot names no longer break inside a word.** In the sidebar and the **Add member** list, a name wraps only between
  words or after a hyphen, on up to two lines, and a word too long for the line ends in "…". "Needs you" on a bot's
  row is now a compact amber hand with a count, and the line under the name says **Needs you in the browser**.
  (#301, #305)
- **A 👍 or 👎 is told to a bot once.** A reaction made in the same second as the bot's reply could be told again on
  its later turns. (#303)

## [Mac 0.6.11] - 2026-11-04

### Added
- **👍 and 👎 on a bot's messages, and Reply.** Every finished bot message has 👍, 👎 and **Reply** next to
  **Copy markdown**. When the bot's newest message asks you something, the thumbs read **Yes, go ahead** and **No**,
  and picking one answers it: the bot carries on without you typing. Anywhere else a reaction is feedback the bot
  reads on its next turn in that chat; after a 👎 it says what it would change. A 👍 or 👎 never approves an approval
  card, a payment, a human step or a decision card, which keep their own buttons. **Reply** puts the message in a
  "Replying to" chip in the composer, and the bot is told which message you mean. Your message shows a one-line
  quote; click it to jump to the original. In a room, a reply goes to the bot that wrote the message unless you
  @mention another. (#296, #292)
- **Every CAPTCHA a bot meets is handed to you.** A **Human check needed** card now comes up wherever a check stops a
  bot, including a page it opened from a link you sent, a bot using its own web tools (it reopens the page in its
  browser so you get the card) and a browser step that failed on the check. Detection catches more walls (Amazon,
  "make sure you're not a robot", new Cloudflare pages, DuckDuckGo, Turnstile) and no longer fires on articles or
  addresses that merely mention a CAPTCHA. While you're solving it, the bot stays off that browser. kwant never
  solves or bypasses a check itself. (#295)

### Fixed
- **An audit no longer shows up in a bot's own chat.** An audit's challenge and rebuttal follow your Approvals setting,
  an unanswered audit card closes after 5 minutes, and answering it late no longer starts an ordinary turn in that
  bot's chat. The challenger is picked from the owner's team and sees the owner's result. (#291)
- **Typing during a browser take-over in the Mac app.** Keys no longer carry a Windows-only key code, and the page is
  told it has focus while you're in control. If typing still does nothing for you on a Mac, please tell us. (#293)
- **Live thinking and the activity list keep secrets masked.** A running step's thinking text and raw tool arguments
  stay out of the activity list and the live stream, credential objects and lists are masked whole, and a secret
  split across chunks, or written with a space between the key and the value, is held back until it can be masked.
  Saved text was already masked. (#286, #288, #294)
- **Hovering a bot in the sidebar no longer wraps its name or makes the row jump.** The edit and remove buttons sit
  over the status line instead of pushing the name. (#290)
- **The selected space's ring and its unread badge are no longer cut off** at the top of the spaces rail. (#289)
- **Taking over a browser:** a background tab is no longer mistaken for a stuck one and reloaded, a frame inside a web
  component is checked like any other, an address like `localhost:5173` opens as a web page, and `tel:` and `sms:`
  links are refused as links to another app. (#287)

## [Mac 0.6.10] - 2026-11-04

### Fixed
- **Taking over a bot's browser works again after a page tries to open another app.** A link to an app, such as
  TikTok's QR sign-in or an app-store link, made Chrome wait on a hidden "Open this app?" prompt, so your clicks and
  keys did nothing, even after a reload. kwant now stops those links before Chrome asks and tells you so in a banner.
  If a tab is already stuck when you open it, kwant steps it to a blank page and straight back, at most 3 times a
  minute, and says the page was reloaded. A bot asked to open such a link is told it opens another app. (#280)
- **No extra click after you switch windows during a take-over.** A mouse button held while the window lost focus
  is now let go, so the next press doesn't give the page an extra click. (#280)
- **The take-over picture keeps up.** A picture Chrome drew while your connection was busy is sent as soon as it's
  free, so a page that then stays still no longer shows an old picture. The address and title follow the page as
  soon as it navigates, the cursor shape matches where the pointer stops, and input sent before you take control
  says "Take control of the browser first." (#275, #277)
- **A one-off follow-up card shows its date in your local time** ("once on Fri, Nov 6 at 03:00 PM"), not the raw
  ISO time. **"AutoFix retries it now." goes away** once the task is verified, waiting on a check or cancelled. (#283)
- **The working line no longer says "getting started" between steps,** and after a reload it still shows what the
  bot is using, with steps that ran before the reload. (#284)

## [Mac 0.6.9] - 2026-11-04

### Added
- **You can use a bot's browser when you take it over.** Click the bot's page, or press **Take over**, and it opens on
  a large stage at its real size, with back, forward, reload, the address and **Hand back**. Clicks, double-clicks,
  right-clicks, hover, scrolling and the full keyboard work, with copy, paste and input methods; on a Mac, Cmd
  shortcuts reach the page as Ctrl. Drop-down lists open as kwant's own menu and page dialogs as a card you answer.
  A sign-in card's **Open browser** goes straight into control. On a phone the page fills the screen. (#270, #274)
- **Bots open a website's sign-in page instead of refusing.** Asked to log in to an account of yours, a bot opens the
  site's sign-in page, carries on if you're already signed in, and otherwise posts a card so you sign in yourself.
  Bots never ask for a password or one-time code in chat. One card per site: a second turn waits on the open card,
  and after Decline the bot says what it couldn't do instead of asking again. (#269, #273)
- **A "needs you" nudge.** When a question or approval waits in a chat you aren't looking at, a pill drops from the
  top of the web app (Esc dismisses it, a click opens the chat), the tab shows the count and a "!" icon, and an
  installed app gets a badge. The Mac menu-bar icon plays a short animation once per new item and shows a small note
  under it; the Linux app changes its tray icon and shows a notification. **Show nudges** in the tray menu turns the
  app's nudges off. (#267, #268)
- **The Linux AppImage updates with AppImage tools and lists in software centers.** The AppImage carries update information for AppImageUpdate, and the release ships `kwant_x86_64.AppImage.zsync` next to it. The AppImage and the .deb carry AppStream metainfo (`si.kwant.kwant`). These were the two warnings from the AppImage catalog's test. The in-app updater is unchanged.

### Changed
- **A refreshed look.** A new app shell, sidebar and Bot home, avatar moods and stickers, and a new conversation
  stream: each reply's header shows the bot's avatar, who picked it and the engine, a live strip shows a bot at work,
  reply actions share one style, and decision cards say "Decided: …" with the reason. (#264, #266)

### Fixed
- **The bot's page stays 1280×800 after a navigate.** An error reply from Chrome no longer drops the page's
  connection, which shrank the page to 1280×713 until kwant restarted. (#272)

## [Mac 0.6.8] - 2026-11-03

### Added
- **Bots learn from their earlier tasks.** Before similar work, each bot sees what went wrong on its tasks in the last
  30 days: a check that failed after hand-in, a turn that stalled or was denied, and every time you sent a task back
  with a reason. Task briefs get up to 8 lines, chats, routines and hand-offs up to 5. The lines come from kwant's own
  records, so a bot can't write its own, and a check's command shows only when it has no link, path or access word.
  1 task in 5 goes without, so the effect can be compared. On by default; turn it off in Settings with
  **Learn from earlier work**. A bot's **Memory** tab lists its lessons, with ×N for repeats and **View task**.
- **Goals that stopped holding are lessons too.** When a "Keep this true" goal made from a bot's finished task is
  confirmed not met, that bot's briefs and chats say so until the goal holds again.
- **Bots check their work before hand-in.** A task with an approved check asks its bot to run the checks itself and
  fix what fails before moving it to review. The task's activity shows "It ran its checks before hand-in".
- **Bots keep your corrections.** When you correct how a bot did something in a way that would apply again ("use a
  table", "always cc Sam"), it saves that as a memory without asking and applies it later.

### Fixed
- **"Compare Lidl and Edeka" in #general no longer asks who should answer.** A close call with no matching words goes
  to the Concierge, and a message nobody's role matched no longer shows "matched" words.
- **A task's cost and model count only its own calls.** A chat with the same bot while it worked on a task is no
  longer billed to the task.

## [Mac 0.6.7] - 2026-11-03

### Changed
- **Comparing two options gets a table.** Bots are asked to answer "Compare A with B" as a table, a column each and a
  row per point, with every header cell filled, so kwant draws it as a comparison card.
- **A link in a table cell counts as its text.** The 200-character cell limit counts what you see, so a table with
  long source links still becomes a card. A cell holds at most 1,000 characters in all.

### Fixed
- **Smart Results draws fewer wrong cards.** Phone numbers and version numbers aren't number tiles, and a recap of
  weekdays isn't steps. `4,100` reads as four thousand one hundred when the whole column groups that way. Two series on
  very different scales aren't drawn on one axis, values out of range stay text, and a card link with a user name or
  password is refused.
- **A table or list a bot points at must match the reply exactly:** every row and step, in order, with the same
  numbers. Anything else falls back to the reply's own table.
- **Long table cells end in an ellipsis**, with the full text on hover or focus, and a chart's caption isn't repeated
  when the reply already says it.
- **A file preview counts only real lines,** so trailing blank lines no longer mark a short file as truncated.
- **Goals: clearer checks and fewer false alarms.** A page over 5 MB is "can't check", not "not met". A redirect is
  still not followed, and the reason names where it points. A changed file shows both the expected and the actual
  hash. One dropped connection no longer flips a met goal that passed last time; two in a row do, and an error right
  after a failure shows "can't check" at once. A notice you turned off isn't counted against the daily cap. Deleting a goal closes its open "Restore" mission and cancels its tasks, keeping the history.
  The goal tool's schema now matches what it accepts (`json_value` needs a `pointer`; `contains` is listed).

## [Mac 0.6.6] - 2026-11-03

### Changed
- **Accounts that can't take a turn sit apart in Order to use.** Engines that aren't installed or aren't signed in
  are listed under "Not in the order", with no number and no arrows. When you move an account, they're placed after
  the ones you ordered, so an engine you install or sign in later joins at the bottom instead of jumping to the top.
- **"Out until" names its time zone.** When every account is out, the message reads "Every model is out until
  09:00 CET; I'll answer then.", in the time zone saved in Settings (else the computer's), with its abbreviation. A
  zone kwant can't read falls back to UTC.
- **GitHub releases are named "kwant 0.6.6 for Mac and Linux"**, with separate Mac and Linux sections in the notes.

### Fixed
- **One notification per failing task.** With AutoFix on, a task that fails and is retried notifies once, for its
  final outcome, instead of once per attempt.
- **A wide file preview stays inside its message.** A shared file with a wide table scrolls inside the chat bubble
  instead of stretching it past the screen.
- **Goals refuse a latency check that can never pass.** "Latency under 0 ms" is refused with a plain message when you
  create or edit a goal, or when a bot proposes one.

## [Mac 0.6.5] - 2026-11-03

### Added
- **Smart Results.** When a bot's reply holds a table, a numbered list or a set of figures, kwant draws it as a card
  under the text: a comparison, a chart, metric tiles, facts, cards, findings, steps, a checklist or a timeline, a
  task's checks, or a preview of a shared file. Each card has Evidence (where the data came from), Show as text and
  Copy data, and "Ask about this" puts a row into your message. The reply text is never changed, and anything kwant
  can't draw cleanly stays as the original text.
- **Goals.** Above the Mission board, say what should stay true (a page answers, a command succeeds, a file exists)
  and kwant keeps checking it. One quiet line shows while everything is OK. When a goal fails, kwant opens one
  "Restore" mission, investigates on its own and offers a fix: Fix it, Not now, or Always fix this goal. Nothing runs
  until you create or approve a goal.
- **Automatic model failover.** A bot that hits a usage or session limit moves to the next account that still works,
  across Claude, Codex, Grok and Custom API, in the order you set in Settings › This space › Accounts › Order to use.
  The chat shows one quiet line per outage, and the bot goes back to its own account after the reset. When every
  account is out, your message waits and is answered at the earliest reset. A bot with failover off stays on its own
  account.

### Changed
- **Everything is on by default.** AutoFix, the Swarm Auditor, Flight School, Skill Foundry, Automation Discovery and
  the Truth Ledger now start on (the Ledger in full, not shadow), on a fresh install and on an existing one where you
  never changed them. Nothing you saved changes: if you switched one off, or picked "suggest" or "shadow", it stays
  that way. The caps are the same as before (AutoFix 25% recovery budget, 5 audits a day, the Foundry and Discovery
  daily caps), and token and task limits stay off.
- **Flight School starts every bot at Act.** New bots no longer start in Sandbox, so turning Flight School on adds no
  approval cards: it keeps scorecards and proposes tiers, and only you lower or raise a bot. You can still pick a
  lower start for new bots in Settings.

### Fixed
- **A limit message is never shown as the bot's reply.** "You've hit your session limit · resets 3am (Europe/Berlin)"
  and other clock-style resets are now read as a limit, with the reset time in its own time zone.
- **No task tool without the task board.** With the Truth Ledger on and the board switched off, bots were still
  offered `task_cite_fact`; it is now offered (and accepted) only while the board is on.

## [Mac 0.6.4] - 2026-11-02

### Added
- **Laya picks the right bot more often.** A message goes to a bot only when its words fit that bot's role, name,
  title or description, and in #general a question no specialist fits goes to the Concierge.
  On a close call between two bots you get a card to pick one, or "Answer generally". Each routed reply says in
  plain words why that bot answered, and a bot can hand back a message that isn't its area.
- **"Wrong bot?"** under a routed reply sends your message to the bot you choose. Laya remembers the correction, so a
  similar message later goes there too.
- **Good for / Not for.** Tell Laya what each bot should and shouldn't get, on the create form and in the bot's
  settings. The lists are kept when a bot is copied, exported or imported.
- **Browser sites.** In a bot's settings, choose which sites its browser may open, which it never opens, and whether
  it may reach local and private network addresses. A bot can't change its own rules.

### Changed
- When a team lead hands work to several teammates, it waits for every result and answers once, even when it hands
  off in separate steps or you press Stop.
- Escape keeps what you typed: an editor in Settings with unsaved changes stays open, and the bot editor and
  Manage team close on Escape. Desktop Settings sits beside the space rail, and removing a team member asks first.

### Fixed
- Saving two things at once no longer fails now and then with "database is locked".
- A link such as tiktok.com/@name is no longer taken for an @mention of a teammate.
- The updater uses a newer zip library, which clears three security alerts. They affected only Windows builds,
  which kwant doesn't ship yet.

## [Mac 0.6.3] - 2026-11-01

### Changed
- **One Inbox.** "While you were away" is now the **Inbox**, with the unread badge, and Loose ends is its second tab.
  The top of the sidebar is Search, Inbox, Mission board and **More** (Parallel Universe). Install app is a tip you
  can dismiss. Old links and bookmarks open the new places.
- **One bot list.** Bots are listed once, grouped by team with the lead first and bots without a team at the end.
  Long names wrap to two lines instead of being cut off, and Edit and Remove appear when you point at a row.
- **One space switcher.** The rail on the left switches spaces. The header shows the space's name, a short line
  ("4 bots · no account yet") and a gear for its settings. The phone has one switcher.
- **One Settings.** Settings has two tabs. **This space** holds its accounts, API keys, the Ollama address, Routines
  and Connections. **All spaces** holds usage, the Mission board, notifications, Flight School, the computer,
  signed-in devices and Install app. The gear in the header opens This space and the gear on the rail opens All spaces.
- Grok has an Install link when it isn't on this computer. When an account fails, the reply now points to
  **Settings › This space › Accounts**.

## [Mac 0.6.2] - 2026-11-01

### Changed
- **The Mission board is on from the start.** New installs, and installs that never changed the
  setting, now show the board, give bots the mission tools and put hand-offs, routine runs and Loose
  Ends on it. If you switched it off, it stays off (**Settings → Mission board**). Bots propose a
  mission only when you ask for a plan or tracked work, never for an ordinary request. A finished
  hand-off goes to Review and the bot that handed it out checks it in the turn it already takes when
  the result comes back (one reminder at most). Flight School, the Truth Ledger, AutoFix, automation
  suggestions and the auditor keep their own switches and stay off until you turn them on.
- **Pick one way to start.** Adding an account now opens with three choices: Sign in with Claude,
  Sign in with ChatGPT (through Codex) or Paste an API key (Anthropic, OpenAI or xAI). Engines that
  aren't installed are folded under "Not available on this computer" with an Install link, and their
  switches appear only once something works.
- **A welcome in the first chat.** An empty chat shows your bots, says that Laya picks who answers and
  has one Add an account button. Suggested prompts wait until an account works.
- **Replies start with one line.** A bot's reply shows its name and the time, with a Details arrow
  for the model, account, tokens and steps ("Details · a step failed" when one did). The note about
  when an engine shares its thinking is gone.
- **A cleaner bot list.** The Laya and engine tags are gone from every row in the sidebar and the
  phone's Bots tab, so names get the room; the engine is in the name's tooltip.
- **New installs start in "My space"** (violet, with a house). Existing spaces keep their name, icon and
  colour. The setup banner and the bar above the app no longer look like warnings.
- Line icons instead of emoji for Bot browser and Pin. "Out of quota until 8:15 PM" in your local time
  instead of a raw timestamp. A tool's command line sits behind Details in Connections. Monospace only
  for code.

## [Mac 0.6.1] - 2026-11-01

### Added
- **Linux app (beta).** The desktop app now also comes for Linux on x86_64, as a `.deb`
  (`kwant_amd64.deb`, Ubuntu 22.04+ or Debian 12+) and an AppImage (`kwant_x86_64.AppImage`), in the
  same GitHub release as the Mac app. It updates itself in the app like the Mac app does: it checks the
  same signed `latest.json`, which now also lists `linux-x86_64-appimage` and `linux-x86_64-deb`, and
  refuses an update whose signature doesn't match. The `.deb` asks for your password to install an
  update. Beta: tested in containers on Ubuntu 22.04, Ubuntu 24.04 and Debian 12, not yet on real
  desktops, so the tray icon, Wayland and HiDPI may vary. No ARM Linux and no Windows yet.

## [Mac 0.6.0] - 2026-11-01

### Added
- **Flight School: bots earn more freedom, and only you grant it (Mission Control Phase C4).** With
  `flight_school` on (off by default), each bot gets a scorecard per kind of work: verified tasks,
  first-try rate and what it still needs for the next tier. A bot that qualifies can ask for a higher
  tier; the request shows on the board under "Needs you" and in the bot's settings with its scorecard,
  and you Grant or Decline it (with an optional reason). Only you can decide; a bot gets a 403. If two
  tabs answer at once, one wins and the other says someone got there first. Taking a tier back is still
  one tap and applies at once. Payments and high-risk approvals always ask you, whatever the tier.
- **Truth Ledger on (Mission Control Phase C2).** With `truth_ledger` set to `on`, bots read their memory
  from the shared list of facts. When two facts disagree (for example "4 GB" vs "12 GB" of RAM) they are
  flagged as disputed until you settle them: the board shows both side by side with why they clash,
  and you pick "Keep this one" or "Not a conflict". Facts are labelled Unconfirmed or Disputed, show
  their evidence and the tasks that rely on them, and a task resting on a changed or disputed fact says
  so. Only you can confirm, reject or settle facts. With the ledger `off` or `shadow`, what bots see is
  byte-for-byte what 0.5.1 showed them, checked against a saved copy.
- **Insights: verified results per week and their cost.** Under the week strip, the board shows verified
  results per active week over the last 8 weeks, and the cost of each verified result. Failed runs count
  in the cost. When some runs reported no cost it says so ("Based on N verified results that reported a
  cost; M runs reported none"), and with no reported cost at all it says "Not reported", never $0.
- **kwant.si blog, ready for posts.** `scripts/build_site.py` now builds a blog from Markdown files in
  `site-src/blog/` (static, no new dependencies, CSP unchanged): `/blog/` lists the posts, each post has
  breadcrumbs, reading time, related posts and a try-kwant box, plus BlogPosting and breadcrumb JSON-LD,
  article meta, a sitemap entry and an item in `/blog/feed.xml` (RSS). A `compare` block makes comparison
  tables that turn into one card per row on phones. Posts marked `draft: yes` are left out everywhere;
  `--drafts` previews them locally. The Blog link in the header and footer appears with the first published
  post, so the live site is unchanged until then. `check_site.py` checks blog pages and the feed.
  Post links may only point to http(s), mailto, this site or an in-page anchor; anything else
  (`javascript:`, `data:`, `//host`, …) stays plain text. Links whose address has parentheses work.

### Changed
- **kwant.si covers 0.5.** The home page says "New in 0.5" (bots bring receipts, status dots, smarter
  browsing, suggested routines, off by default). The features page has "New in 0.5"
  sections for web citations, browser steps, numbered controls, asking before paying, status dots,
  suggested routines, routine checks, the Truth Ledger preview (off by default) and the star card. The
  Browser, Routines and Bots & teams docs cover them, and /llms.txt mentions citations.
- **kwant.si home page, focused.** One main button in the hero, Download for Mac; Linux, VPS and Docker
  get a text link to the quickstart. Under the install box, a release line ("0.5.1 released Oct 31 · 10
  releases since Oct 25 · AGPL-3.0") that `build_site.py` reads from the `## [Mac X.Y.Z] - date` headings in
  this file; `check_site.py` fails if the built page is behind them, so a release must rebuild the site.
  The home page is about 30% shorter: Parallel Universe, "Bots that grow with you", the phone section and
  "Works with what you already have" moved to the features page (`#parallel`, `#more`, `#phone`,
  `#works-with`), and a "More in kwant" strip on the home page links to each. Old home links to
  `#parallel`, `#more` and `#phone` land on that strip.

## [Mac 0.5.1] - 2026-10-31

### Added
- **Star on GitHub, asked nicely.** After real use (5 finished turns and 2 days since this device
  first opened the app) a small card says "kwant bots run on coffee and GitHub stars ⭐" with
  Star on GitHub, Maybe later (asks again in 2 weeks) and Don't ask again. It never shows on first
  run or while a bot needs you, a question or an approval waits. After a star or Don't ask again it
  never comes back. App settings has a quiet "Star kwant bots on GitHub" link. It is all kept in
  this device's storage; nothing is sent anywhere.
- **kwant.si:** every page's footer says "kwant runs on coffee and GitHub stars. Toss one our way ⭐",
  and the home page's closing panel has a Star on GitHub card. Plain links, no GitHub widget, so the
  Content-Security-Policy is unchanged.

## [Mac 0.5.0] - 2026-10-31

### Added
- **Bot status dots.** The dot on each bot's avatar in the sidebar now says what the bot is doing:
  green Available, a pulsing Working dot, amber Needs you, a hollow Queued ring, and grey Can't run.
  A bot with a running turn never shows green, in the open chat included, and hovering or a screen
  reader gives the status in words. The line under the name says "Working here" for the open chat.
- **Truth Ledger, shadow mode (Mission Control Phase C1).** A new `truth_ledger` setting (off by
  default; `shadow`, or `on`, which behaves like shadow for now) lets you see every bot note as a fact
  with where it came from. Notes a bot wrote after reading a web page, a file or another tool, and
  imported notes, show as proposed until you accept or reject them; your own and the bot's other notes
  are accepted. Nothing the bots see changes yet. Only you can read or decide facts; bots get a 403.
- **Routines can say what a good run is.** A routine can carry a Flight School class, a description
  of a good result and checks. Each run's board task gets them, with the checks already approved, so a
  run that passes its checks is verified on its own. Only the person sets the class and the checks; a
  bot that tries gets a 403. Routines without them run as before. This is the first step of
  Automation Discovery (Mission Control Phase D4).
- **Automation Discovery can preview routines from your habits.** With Automation Discovery on in
  Settings (off by default), a scan of a space looks at the board tasks you made over the last 120 days
  and finds ones you ask for daily, on weekdays, weekly on up to three days or monthly, in your time
  zone across daylight-saving changes. It says which routine it would suggest (bot, schedule, first
  run, checks, follow-up steps) and why every other repeated task gets none. Only habits that were
  mostly verified, mostly done by one bot and not already covered by a routine, on or off, qualify.
  Tasks made by bots, routines, hand-offs or chats never count. The scan is a preview: it creates no
  offer and no routine yet. This is step 2 of Automation Discovery.
- **Automation Discovery suggests routines you can accept or dismiss.** With it on, each space is
  scanned once an hour (or when you ask) and new suggestions are kept, at most 2 a day (you can change
  that) and 5 waiting per space, each with one notification. A suggestion shows its schedule, first
  run, checks, the tasks it came from and what the bot may do when it runs. Accept makes the routine,
  with your changes to the name, schedule, bot, delivery, acceptance or checks; Dismiss stops it being
  suggested for 30 days. Nothing is made without Accept, and only you can see, accept or dismiss
  suggestions. Suggestions whose habit stopped are withdrawn; one whose habit changed (another bot,
  days or time) is updated in place, without a second notification and without using up the day's
  suggestions. Undoing the delete of a
  suggested routine keeps it marked as suggested. Exports now carry a routine's class and acceptance,
  and its checks when they hold no secrets. This is step 3 of Automation Discovery; the screens come
  next.
- **Suggested routines in Routines, and a switch in Settings.** Settings > Mission board has "Suggest
  routines from repeated tasks" (off by default) and how many new suggestions a day (0–10). Routines
  lists each suggestion with its bot, rhythm, first run, the tasks it learned from (with their days),
  what the bot may do when it runs (its Flight School tier, when it asks you, what past runs changed),
  and which checks it keeps or leaves out and why. Accept opens the routine form to edit it first,
  then says when it first runs; checks can only be unticked, and masked check details are never
  editable. Dismiss says the suggestion is hidden for 30 days. If it was already handled elsewhere, the
  list refreshes and says so. Preview and Scan now show what was found and, in plain words, why other
  repeated tasks weren't suggested. When suggestions are paused (the switch or the board is off, or no
  time zone is set), the section says why and how to fix it. Routines added this way carry a
  "Suggested for you" badge, a small line shows the last 30 days, and "A routine was suggested" joins
  the notification toggles. This is step 4 of Automation Discovery.

### Changed
- **Bots cite what they read on the web, with links that open the page at the quote.** A bot passes
  the exact words (or a block id from its read) and kwant checks they are on the page once, word for
  word, and returns the quote, its address and a link that opens the page with it highlighted. A
  quote that isn't on the page, or is on it more than once, is refused with the reason, so a bot
  can't make one up. A link never opens at a lookalike higher up the page (the same words with
  other capitals or accents, like "résumé" for "resume"): kwant adds nearby words to the link, or
  refuses when nothing tells the two apart. Bots are told to back web facts with these links. No
  model calls.
- **Bots don't re-read a page that hasn't changed, and find controls on crowded pages.** When a bot
  reads its browser page again and nothing changed since its last look, it gets a one-line
  "unchanged" instead of the whole page. On a page with more than 40 controls, the bot can say what
  it looks for ("add to cart bike light") and the matching controls are listed first, by plain word
  matching with no extra model call; their numbers stay the same.
- **Bots see what each browser step changed, and stop going round in circles.** After every click,
  key or typing, the bot gets one line saying what changed: the page it went to, or the new and gone
  lines. If its last 3 steps changed nothing, or it asks a 3rd time in a row for the same click that
  changed nothing, it is told to stop and try something else. The page text bots read now keeps its line breaks.
- **Bots click page controls by number, and never through a banner.** The page a bot reads lists
  its buttons, links and fields as numbered refs with their role (`[9] button "Add to cart" · Sauce
  Labs Bike Light`), naming the product or row when several share a name. A bot clicks or types by
  ref, so the click hits exactly that control (scrolled into view, also inside frames). If it has
  gone, been hidden or renamed, or a cookie banner or dialog covers it, nothing is clicked and the bot
  gets a fresh list with the reason. Clicking by label still works.
- **Browser checkouts ask before paying, also behind a plain "Continue".** Before a bot clicks or
  presses Enter or Space in its browser, kwant reads the page: the button the click would really hit, card
  number or CVC fields, a payment provider's card frame (Stripe, Braintree, Adyen, …) and forms that
  post to a checkout. Any of these gets the payment card in every approval mode, as before for
  "Pay" buttons and checkout addresses. Bots using the browser through the shell can't show a card,
  so they leave that step to you. Clicks by screen position are now for your live view only.
- **kwant.si footer says "Made in Germany with ❤️".** The line sits under the trademark note on every
  page; screen readers read it as "Made in Germany with love".

### Fixed
- **A Review action survives closing the tab.** Mark verified, Send back or Dismiss on the Mission board
  waits 6 seconds for Undo. Closing, reloading or backgrounding the page in that window used to drop the
  action; now it is sent then, with `keepalive`, and still only once.
- **Only routine runs fold on the Review column.** Worked-ahead and loose-end cards with the same title
  can be different work, so they stay separate cards and "Dismiss N older" never covers them.
- **A hand-off card the lead reviewed no longer loses its fixed result.** When the lead's review sent
  work back and the lead's earlier results turn ran late, that turn put the card back in Review while the
  teammate was still fixing it, and the fix's result was never attached. The lead's turn now also makes a
  hand-off's card if the board hasn't seen it yet, so the lead reviews it right away instead of minutes
  later. Both races made `handoff_review_test` fail now and then on CI.
- **Truth Ledger: outside facts can't be laundered or erased.** A bot editing a note that ever came
  from outside text, or re-adding its exact text after deleting it, lands it as proposed again, even
  after you accepted an earlier version. Only you can take a fact out of "outside", and your decision
  can't be overruled afterwards. Facts and their history can no longer be deleted except by deleting
  their bot or undoing their import.
- **A CAPTCHA nobody solved is always reported as timed out.** When the time limit ran out, the bot
  could sometimes be told to keep waiting for a step that was already over, if the page watcher was
  slow on a busy machine. The bot's own wait now closes the step as timed out once the limit has
  passed, so the bot moves on straight away.

## [Mac 0.4.1] - 2026-10-30

### Changed
- **kwant.si covers 0.4.0.** The home page says "New in 0.4.0" (screenshots for bots, leads reviewing
  hand-offs, @mentions in results handing work on, no default token limits). The features page has
  sections for these and for Performance, the Swarm Auditor with open risks and the Skill Foundry. The
  Mission board, Bots & teams, Browser and Skills docs cover them, with the hand-off caps and Settings →
  Usage → Hand-offs per request. The site also gains /llms.txt and the Grok Bot comparison page.

### Fixed
- **Suggested routine names no longer keep the date.** A suggestion made from "Pay supplier invoices
  for October" is now called "Pay supplier invoices", and "Weekly status report 26 Oct" becomes
  "Weekly status report". Words every source task shares, like "Q4", stay. Skipped habits in a scan
  are named the same way. Suggestions already waiting keep their name until their habit changes.
- **One card per hand-off line.** A lead's message that hands the same teammate several lines (five
  `@Frontend, please …` lines) now makes one task and board card per line instead of one card for the
  whole message. The per-teammate cap (4) still applies; the rest wait for Continue and are sent once.
- **Team hand-offs share one folder for checks and audits.** A hand-off card from a team's channel
  now checks files, keeps checkpoints and runs its audit in the team's folder, where its owner wrote
  them. Before, it looked in the owner's own folder, and the Swarm Auditor's challenger in its own,
  so it could miss a file the owner had written (the challenger found no `index.html`).

## [Mac 0.4.0] - 2026-10-29

### Added
- **Performance Market (report-only).** kwant now records how each finished task went: who did it, on
  which model, how long it took, its tokens and cost, whether it ended verified, and how often you had
  to step in. Earlier finished tasks are filled in once on upgrade. `GET /api/performance` groups this
  by task class and bot (and model) with a 95% confidence range on the verified rate and flags groups
  with fewer than 5 tasks. It doesn't change who gets work: Laya still routes.
- **Performance on the Mission board.** Under the board (All work), a Performance section shows, per
  kind of work and bot (or model), how many tasks finished, the verified rate with its likely range
  ("56% (27–81%)"), median time and tokens, cost per task and how often you stepped in. Filter by kind
  of work, bot and period (30 days, 90 days, all time); groups with fewer than 5 tasks say "few tasks".
  It's report-only and only you can see it.
- **Swarm Auditor (off by default).** With `auditor` on in Settings, a high-priority task, or one no
  outside check will judge, gets one challenge when it reaches review: a teammate outside the owner's
  lead loop lists concrete risks with evidence, the owner answers once, and what stays unresolved is
  listed on the task until you close it. An audit never verifies, fails or moves a task, and "no risks
  raised" isn't a pass. Both turns ask before changing anything; at most 5 audits a day by default.
  `GET /api/tasks/:id/risks`, `GET /api/risks`, `POST /api/tasks/:id/audit`, and
  `POST /api/tasks/:id/risks/:risk_id/resolve`.
- **Open risks on tasks.** An audited task's panel lists each audit (who challenged, how far it got,
  its tokens) and each risk with its evidence and the owner's answer, with Resolve and Dismiss for you.
  Board cards show how many risks are still open. While an audit waits on one of your approval cards,
  the task says "Audit waiting for your answer" with a link to it. Settings has the Auditor switch and
  its daily limit.
- **Skill Foundry (off by default).** With `skill_foundry` on in Settings, when a bot has 3 or more
  verified tasks of one kind of work (70% of them verified, in 60 days), it drafts a skill from them:
  the steps, the inputs, checks that judge the result, the example tasks and the tools it uses. Each
  draft is replayed as a dry run on up to 3 of its examples in a scratch copy of their folder, where
  nothing outside that folder runs, and the report sits on the draft for you to enable, edit or reject.
  Listed tools are shown, never granted. Versions of a skill can be rolled back.
  `GET /api/skills/foundry`, `POST /api/skills/foundry/:cluster/draft`, `POST /api/skills/:id/replay`,
  `POST /api/skills/:id/rollback`, `GET /api/skills/:id/foundry`. At most 2 drafts a day by default.
- **Audit model in Settings.** With the auditor on, an **Audit model** picker sets which model audits
  use: Fast (the default and cheapest), Balanced, Deep, or the same model as the bot. A value the
  server rejects is flagged next to the picker in plain words.

### Changed
- **The hand-off token limit is now off by default.** A request no longer pauses after 200k fresh
  tokens of bots handing work to each other; the hand-off count caps (4 per bot, 16 per request, with
  Continue) still stop loops. Set a limit in Settings → Usage → Hand-offs per request (No limit, a quick
  pick or Custom) and it pauses and offers Continue as before. On upgrade, a stored limit still at the
  old 200k default is switched off once; any other number you set stays.
- **Audits run on the fast model by default.** The Swarm Auditor's challenge and rebuttal turns now use
  the engine's cheap, fast model (for Claude, Haiku at medium effort) instead of the bot's default. The
  new `auditor_model` setting picks `fast` (default), `balanced`, `deep`, or `bot` for the bot's usual
  model.
- **Kinds of work read as words.** The Performance section and Flight School show a task class such as
  `code-review` as "Code review" instead of its raw name.

### Fixed
- **One approval card per audit challenge.** When the auditor's call was allowed but then refused for
  its input (usually the task's own id given as evidence), the bot's corrected call asked again, so one
  challenge could need two cards. The corrected call now goes through on the first card (at most two
  corrections per stage), and the task's own id is no longer refused as evidence.
- **No raw `[DECISIONS]` text in older channel replies.** Replies saved in a team channel could end with
  the bot's raw `[DECISIONS] … [/DECISIONS]` block. The chat now hides it and shows its choices as
  read-only chips (a line it can't read is dropped, never shown); a block being typed live is hidden too.
- **Choices in channels show as chips, not raw text.** A bot's `[DECISIONS] …` block in a team
  discussion or a "While you were away" post now becomes choice chips you can change, as in direct
  chats. A garbled block (two choices on one line, no closing tag, in a code fence) is removed, never shown.
- **The bot browser no longer opens addresses it guessed.** A message with "open" or "browser" and a
  folder path like `/Users/…/dev/KORB` sent the browser to that path on the site already open
  (`github.com/Users/…`, a 404), and a bot reply that mentioned a server like `registry-1.docker.io`
  opened it on its own. Before a turn the browser now opens only a full `http://` or `https://` link in
  the message, and a reply never moves it. A file path or `file://` address given to the browser is
  refused with a note to read local files with file tools.
- **Hand-off cards no longer pile up in Review.** When a teammate finishes a hand-off, the bot that
  handed it out reviews the result in its next reply: a pass verifies the card, a fail sends the work
  back to the teammate with the reason. Only that bot's review counts (the teammate still can't approve
  its own work), and until it reviews, the card says "Waiting for <bot> to review". A bot that doesn't
  review gets one reminder (one for all the cards of a batch); a card it never got to see (one blocked when the hand-off finished, or one
  caught by a restart) gets its own review turn. A one-way hand-off, whose result nobody is asked about,
  is closed ("Notice, no review needed", shown as Closed, not Verified) instead of waiting in Review. Each hand-off's card
  is named after what was asked of that teammate, not after your message, so two hand-offs to one bot
  no longer look like duplicates.
- **Bots can see the page, not just read it.** Bots now have a `browser_screenshot` tool that returns
  the browser page as a picture, so a designer bot can check layout, colours and spacing. It can take
  the shot at a set width (390 for a phone, 1280 for a desktop) and puts the browser back to its own size
  afterwards. Like the other browser tools, it waits while you sign in, solve a CAPTCHA or have control.
- **A teammate's result now hands on its @mentions.** In a team channel, when a teammate's result
  @mentions another teammate ("@Frontend could switch to …"), that teammate gets the task even if the
  lead doesn't pass it on. It follows the same caps as the lead's mentions (Continue past them), never
  hands work back to someone earlier in the same chain, and skips mentions that only credit someone.
  The lead is resumed once with all of these results.
- **"@Frontend why didn't you answer QA" goes to Frontend.** A message that @mentions exactly one
  teammate goes to that teammate even if it names others without an @. Two @mentions still go to
  the lead.
- **A restart no longer leaves an audit running.** An audit cut off mid-turn by a restart ends
  `interrupted` and says so in the task's history; one still waiting to start runs after the restart
  (or is skipped if the auditor was turned off).
- **A read letter always shows its updated case.** Opening a document right as it finished reading
  could show the case still titled "Letter (reading…)".
- **"Answer in chat" works when that chat is already open.** On the Mission board, "Answer in chat" and
  "Open the chat it came from" now close the board and show the chat even when it's the one already
  selected underneath; before, nothing visible happened.
- **An expired card on the Away page is a plain notice.** Answering a card the bot stopped waiting for
  shows the server's "This card expired: … Ask the bot again." as a neutral notice instead of an error.

## [Mac 0.3.0] - 2026-10-29

### Added
- **Add a connection from the Connections page.** A new **+ Add connection** button in the header offers
  a tool server (opens Tools straight on adding one), an engine account, or an app through Composio. Empty
  groups link to adding one there, and the row buttons now say **Manage tools** or **Manage accounts**.

### Changed
- **kwant.si covers 0.2.0.** The home page has a "New in 0.2.0" strip, the features page has sections
  for the Mission board, Flight School and connecting apps with new screenshots and three short clips
  (Sandbox, AutoFix, Connect), and there are new docs pages for the Mission board and Flight School.
- **No token limit by default.** New tasks and missions no longer get a hidden 50k (task) or 200k
  (mission) token budget, so ordinary work stops landing in Needs you as "Out of budget". A budget of
  0 means no limit; you can still set one on a task or mission, or as a default in Settings
  (`mission_default_task_budget_tokens`, `mission_default_budget_tokens`). Existing tasks and missions
  still on the old automatic limit have it removed; limits you set yourself stay. A task already
  blocked for its budget stays in Needs you until you remove its limit and unblock it.
- **Token limits on screen.** With no limit, a task or mission shows plain usage ("64.9k tokens used")
  and no bar. **Set a limit** next to Cost on a task, and under the mission's cost, offers 50k, 200k,
  1M or a custom amount; **Change** and **Remove limit** take it from there. A task stopped by its
  limit gets **Remove limit and continue**, on its board card and in its panel, plus **Raise limit**.
  Settings → Usage has a **Token limits** group for the default on new tasks and missions, "No limit"
  unless you pick one.
- **Unblocking or retrying a hand-off card carries the work on.** A hand-off card sent back to Ready
  used to sit there because nothing runs hand-offs from the board. Now the teammate picks it up again in
  the hand-off's own thread ("carry on from where you stopped") and the card is back to working, or it
  goes to review if the hand-off had already finished while the card was blocked. A hand-off cut short
  by two restarts now fails its card so it offers Retry, and a card that can't carry on is blocked with
  the reason. Cards already stuck in Ready are picked up automatically.
- **Teams can hand on more before kwant pauses them.** One teammate can now be asked by mention up to 4
  times per message (was 2), and one message can start up to 16 hand-offs (was 8). Past that, instead of
  "Send a new message to go on", the chat shows a notice with a Continue button (or say "continue").
- **The pause notice reads plainly and continues in one click.** It now says "Paused after 16 hand-offs
  so it doesn't loop. Continue?", lists who's waiting, and its **Continue** button hands the turn on
  straight away. Once continued (by the button or by typing "continue") it says who it went to.
- **Mission board owners show their avatar.** Board cards, the task panel and "How tasks connect" show
  the owner's bot avatar, the same one as in the sidebar and chat, instead of a letter circle. A bot
  that no longer exists still shows its initials.

### Fixed
- **Board notes aren't lost when kwant is busy.** A task's notes (such as "the hand-off finished;
  unblock to review its result") could be dropped with "database is locked" while other work was
  saving at the same moment. A hand-off that fails before the board sees it start now gets its card
  too, failed so it offers Retry.
- **"Answer in chat" on a task opens the right chat.** It used to open the chat the task came from
  (usually the lead's), not the chat where the task's owner asked; on a hand-off task it was missing.
  Now it opens the owner's hand-off thread or chat where the card is.
- **Cards survive a restart.** An approval card still waiting when kwant restarted used to give an
  error when you answered it. Now Allow resumes the work in the chat that asked, and a card more than
  a day old says it expired so you can ask the bot again. Payments still ask every time.
- **"What went wrong" names the token limit.** When a task stops at its token limit, the box now says
  "Remove or raise the task's token limit, then retry it." instead of "Raise the task's budget".

## [Mac 0.2.0] - 2026-10-28

### Added
- **Flight School: give each bot only as much freedom as it has earned.** With the new `flight_school`
  setting on (off by default), you can set a bot's tier per kind of task: Observe (every change asks),
  Sandbox (it may change files in its task folder when kwant took a checkpoint it can undo; commands that
  can change things ask, while read-only ones in its own folder, such as `ls` or `cat`, run without
  asking) or Act (its normal approvals). A tier only adds approval cards, even with approvals off, and
  payments still always ask. Lowering a tier applies from the bot's next action. Bots already there keep
  Act; bots hired after you switch it on start at Sandbox. A bot on Codex or a custom engine that is below
  Act doesn't run its task, because kwant can't see its own tools.
- **Flight School on screen.** Settings has the Flight School switch and the tier new bots start at, and
  says plainly that bots you already have stay at Act and payments always ask. A bot's settings show its
  tier for all work and per kind of work, where each tier comes from, the recent changes and a one-click
  Revoke. With it on, a task shows its kind of work (which you can change) and its bot's tier, an
  approval card says when the bot's tier asked, and a task whose engine can't be held to its tier sits in
  Needs you and says what to do. With it off, nothing on screen changes.
- **kwant can tell when an app finished connecting through Composio.** A new person-only
  `GET /api/connections/composio/apps/:slug/status` answers whether you've signed in to the app, so the
  connection card can show "Connected" once you have.
- **Bots try the way round before saying "not possible".** Bots can now read a public page's HTML with a
  new `page_source` tool: meta description, canonical, robots, Open Graph tags, headings, image alt text
  and structured data, which reading a page normally leaves out. When a bot lacks access to an app such
  as Google Search Console, it offers you a connection card instead of stopping, and carries on with the
  rest. Bots are told to try the fallback first, such as the PageSpeed website when the API is
  rate-limited.
- **Connect an app from a bot's card.** When a bot offers a connection (such as Google Search Console),
  its card has a Connect button. It opens the app's sign-in in your browser (in the Mac app too), shows
  "Connected" once the sign-in finishes, and offers to open the sign-in again. Without a usable Composio
  connector, the card says what's missing and opens Connections instead.
- **Payments always ask.** A bot's tool call that looks like paying now shows an approval card even
  with approvals off, even when "Ask only when risky" finds it safe, and even after "Always this
  session". Allowing a payment covers that one call. kwant recognises payment apps and Composio
  actions (Stripe, PayPal, Square, Wise, Coinbase and others), commands that post to payment
  services or send crypto, and in its browser pay buttons, any click on a checkout page and typed
  card numbers. It can't catch everything, such as a plain "Continue" on an unusual checkout page or a
  card a site already saved: see `docs/payments.md`. Sending, deleting, publishing and signing in still
  run without asking when approvals are off.
- **Approvals: the risks are said before they turn off.** Choosing "Don't ask" for a space or a bot
  now says plainly that bots can then send messages and emails, delete files or data, publish and sign
  in to your accounts without asking, that payments still ask you first, and that bots with access to
  money or accounts are better kept on "Ask" or "Ask only when risky". Nothing changes until you press
  Turn off approvals; Cancel (or Escape) keeps the current setting. While approvals are off, a note next
  to the setting keeps saying so.
- **Approvals: payment cards say why.** A card for something that looks like a payment says so and
  why ("This looks like a payment: …"), and offers only Allow Once and Deny: allowing a payment covers
  that one payment, so there is no "Always" button on it. Other cards are unchanged.
- **Mission board: AutoFix, change approvals and restore.** A failed task shows why it failed in plain
  words, what AutoFix plans, its tries and what retries cost, with Retry now and Don't retry. Proposed
  changes to a check, the acceptance or a routine appear in Needs you with before and after, and only
  you can approve them. A task's checkpoints can be previewed and restored from its panel; a restore
  puts the task on hold until you press Run, or pick "Restore and run again". Settings has an AutoFix
  switch (off by default) and the retry budget; Insights counts what AutoFix fixed.
- **Mission Control: AutoFix (backend).** Every failed task now records why it failed, with secrets
  masked. Turn on the new `autofix` setting (off by default, or "suggest" to approve each retry) and
  kwant retries what is safe to retry: after a temporary error it waits 1, 5, then 25 minutes; after a
  failed check it runs again with the check's output. Retries stay within the task's attempts and a
  recovery budget (25% of the task's budget by default). Sign-in problems, budget overruns and denied
  actions are never retried; they ask you instead. Bots can propose changes to a check, the acceptance
  or a routine, and nothing changes until you approve. The board UI follows separately.
- **Mission Control: checkpoints and restore (backend).** kwant snapshots a task's folder before and
  after each run, and on demand. You can preview and restore a checkpoint: only the files that task's
  runs changed are written back, after a safety checkpoint you can restore in turn. What the bot did
  outside the folder (commands, web, messages) is listed as not undone. Every tool call of a task's
  turns is now recorded with its effect. Snapshots stay private on the server. The board UI follows
  separately.
- **Mission board: "May be invalid" flags, redo copies and how tasks connect.** A flagged task shows
  a "May be invalid" badge and the reason on its card, waits under **Needs you**, and stays Verified
  until you pick Still valid, Redo or Cancel on the task (Cancel is off for a verified task). Redo on a
  verified task makes a copy that starts running on its own; the copy links back with "Copied from". A
  new **How tasks connect** view lists a mission's tasks step by step, with open flags and how many
  tasks further down weren't flagged, plus a **Check files now** button. In Review, an optional check
  waiting for you now uses the same quiet grey row as on Verified.
- **Mission Control: work graph and "may be invalid" flags (backend).** When a verified task's evidence
  file changes or disappears, or a verified task is redone, kwant flags that task and the started tasks
  that directly depend on it as "may be invalid". Their state never changes, and only you decide:
  still valid, redo, or cancel. Redo forks the task, so verified history stays untouched. New
  endpoints serve the mission's graph (`/api/missions/:id/graph`), flags, forks and an on-demand drift
  scan. Fork, retry and resolving a flag accept an `Idempotency-Key`, so a double Redo makes one
  copy. The board UI follows separately.
- **Mission Control (preview, off by default).** One task board for everything bots work on: planned
  missions, team hand-offs, routine runs, Loose Ends you take on and work-ahead posts. A task counts as
  **verified** only when an outcome check passes (a command, a URL, a file, a teammate's review with
  evidence, or you), never on the bot's own word. Missions have a token budget that claims can't
  exceed, tasks wait for the tasks they depend on, and anything waiting on you shows under **Needs
  you**. Turn it on with `mission_board` in settings. API: `docs/mission-control.md`.
- **Mission board.** One board per space with Ready, Working, Needs you, Review and Verified. Each
  card shows its owner, cost and checks. Its evidence receipt lists every check with its result and
  says "Not checked" when nothing has run. A strip shows this week's verified tasks, false successes
  and blocked work. Turn it on in Settings → Mission board. It works on phone and desktop.

### Changed
- **Only you change what goes into a bot's prompt.** Approving, rejecting, making or editing a skill,
  writing a bot's notes, and changing team or channel instructions are now refused when a bot calls the
  API with its own token; bots keep proposing skills and saving their own notes with their tools.
  Notes that came in with an import are labelled "imported" for the bots instead of "written by the
  person".
- **Mission Control: a restore no longer starts the task again by itself.** A restored task that could
  run waits until you press Run; "restore and run again" keeps the old behaviour. A restore conflict
  names another task only when that task's own file edits wrote the file; otherwise it says "changed
  outside this task".
- **An optional check never shows as needing you.** While a required check is still running, an
  optional check waiting for your OK no longer counts in "Needs you now" or shows the amber "Waiting
  for you" block on the receipt. You can still allow it from its row.
- **A card says "Needs you" only when a check that counts waits for your OK.** A task whose required
  check is still running while an optional check waits now reads as still checking, with a grey
  "1 optional check waiting" note. The quiet "Not run" optional check on a verified task has a grey
  icon instead of the amber hand.
- **A task's spend shows up the moment it is verified.** When a bot hands a task in partway through
  its turn, the tokens used so far land on the task and mission right away; the rest of the turn is
  added when it ends, so nothing is counted twice. Before, a just-verified task showed 0 tokens for a
  few seconds. Engines that report usage only at the end (Codex, Grok, custom CLIs) still add it then.
- **Mission board checks read plainly.** A card counts only the checks that count, so a Verified
  task with an optional check still waiting says "Check passed" and "1 optional check waiting" instead
  of "1 of 2 checks passed". Once a task is Verified, that check's button is a quieter "Run this
  optional check".
- **Deciding for you costs fewer tokens.** Before deciding a choice itself, a bot now hears at most one
  teammate, and only when the choice or an open check names that teammate.
- **Mission API: `checks_summary.required_needs_approval`.** Counts the required checks waiting for
  your OK, so a card can tell "needs you" from "a required check is still running while an optional
  one waits".
- **"Run this optional check" runs it.** Approving an optional check on a Verified task now runs the
  check and records whether it passed or failed, with its output. The task stays Verified either way
  and its spend doesn't change. Before, the check was only approved and never ran.

### Fixed
- **A waiting approval card's Deny / Allow buttons no longer hide under the message box.** When a
  card's details arrived a moment after it appeared, or the message box grew, the chat didn't scroll
  with it, so on a phone the buttons sat below the box until you scrolled. While you follow the chat it
  now stays pinned to the bottom. If you've scrolled up to read, it stays where you are and shows an
  "Approval waiting" button above the message box that takes you to the card.
- **A task no longer sits in "Working" with no bot on it after you answer a card.** When you allowed an
  action on a task's card, the bot's "done, please review" right after it could be refused as "waiting
  on you", and the task then stayed in Working with nothing running it. Answering a card now moves the
  task back at once, and a bot's hand-in or the end of its turn no longer waits for that.
- **VM browser containers no longer pile up and come back after a reboot.** Each kwant data folder
  started its own browser container set to restart with Docker, and nothing removed it, so test and
  eval instances left dozens running. The container now never restarts on its own and is stopped when
  kwant shuts down. At startup and every 10 minutes kwant removes browser containers whose data folder
  is gone and stops ones unused for 30 minutes (`KWNT_BROWSER_IDLE_MINUTES`). It starts again on the
  next browser request; bots' cookies are kept.
- **Mission board: "To fix" no longer repeats the failure's name.** A usage-limit failure read "Usage
  limit reached" on its badge and again at the start of "To fix"; "To fix" now starts with what to do.
- **Mission board: AutoFix hides passwords without hiding command names.** A check's command name or a
  file path is no longer shown as `[redacted]`, short passwords after a flag like `--key` or `-p` (for
  mysql, sshpass, redis-cli) are hidden, and a stray `]` no longer appears. A sign-in or usage-limit
  card says what to do once instead of repeating the failure.
- **Mission board: "Needs you now" matches the Needs you column.** The tile counted only questions and
  approvals, so failed tasks waiting on a fix showed 0 next to a full column. It now counts the column's
  cards, and a task whose check waits for your OK sits in Needs you. A failure's panel says the summary,
  what to fix and whether AutoFix retries once each, instead of up to three times.
- **Mac app: sign-in pages open in your browser.** Outside pages, such as a Google or Cloudflare
  sign-in, no longer take over the kwant window with no way back. The window only shows kwant; every
  other link opens in your default browser. Connecting an MCP server, a Composio app or Claude still
  finishes: the app notices the sign-in by itself, and the browser tab says to go back to kwant.
- **Mission Control: racing Redo requests make one copy, and restore refuses unknown forced paths.**
  Two Redo requests on the same flag at the same moment, without an `Idempotency-Key`, could each make
  a copy; now the flag is claimed in the same step as the copy, so one wins and the rest get 409. A
  restore whose `force_paths` names a path the preview doesn't list is now refused with 422 naming the
  path, instead of being ignored.

## [Mac 0.1.3] - 2026-10-26

### Added
- **Bots decide instead of asking you to pick.** When a reply ends by asking you to choose between
  options that can be undone (a design direction, wording, an approach), the bot first finishes the
  job: it runs the checks it said were still open, hears up to two teammates, picks, applies it, and
  tells you what it chose, why, and how to change it. Each choice shows as a chip with **Change**.
  Bots still ask before anything that can't be undone, reaches someone outside, costs money or needs a
  password or sign-in, and when you say you want to pick yourself. App settings has a switch for it.
- **Bots learn how you decide.** Your answers to question cards and your changes to the bots' choices
  are kept per space, and bots use them to predict your next pick instead of asking.
- **Bots work ahead in quiet chats.** When a chat has gone quiet for a couple of hours with open
  items, its lead bot does the next safe, undoable step on its own (a check, a draft, a summary) and
  leaves one "While you were away" message with what it did and what it expects you'll want next. It
  never sends, posts, pays or signs in, stays silent when nothing is worth doing, works each chat at
  most once until you write again, and is capped per space per day. App settings has a switch for it.
- **Questions say why only you can answer.** A bot's question card now says why it needs you and what
  it checked first; a question without a reason goes back to the bot to decide itself.
- **See and change what bots decided.** A bot's choice shows as a chip, for example "Decided: B: Wax
  seal", with the reason and who it asked first; **Change** lists the other options and the bot redoes
  what depended on it. While the team is deciding, the chat shows "Team is deciding…" instead of a
  half-written reply, and work done while you were away arrives as a quiet, folded message. App
  settings has a **Bots on their own** section with both switches and a daily limit.

### Fixed
- **The Gmail and Figma notes in Add a server no longer cover the next section.** Opening a "via
  Composio" app stretched its card and laid the explanation over the apps below it.

## [Mac 0.1.2] - 2026-10-26

### Added
- **Update banner in the Mac app.** When a new Mac version is out, a slim bar at the top says
  "kwant bots X.Y.Z is ready" with **Update and restart** and **What's new** (that version's notes).
  It shows download progress, then "Restarting…", then "Updated to X.Y.Z". If the update fails, it
  shows why, with **Try again** and **Download manually**, and the current app keeps working.
  Hiding the bar hides it for that version only. App settings → About shows the running version and
  has **Check for updates**. Nothing shows outside the Mac app, and phones get only the About row.
  In the Mac app, App settings → Notifications has an **App updates** switch for the update notification.
- **Vibration on Android phones.** The web app gives a short buzz when you send a message, answer a
  question or approval card, press **Solve it**, **Done**, **Skip** or **Hand back**, and when a puzzle
  is solved, with a different buzz for errors. A bot reply arriving while the app is on screen gives a
  light double buzz, once per reply and at most one every 3 seconds. A **Vibration** switch in App
  settings turns it off; it starts off when the phone asks for reduced motion. iPhones and desktops have no web vibration.
- **Hand-offs that wait for each other.** When a bot's reply asks one teammate to go "once @Analyst
  has the numbers" (also "after", "when … has finished", "wait for"), that teammate starts only when
  the other has finished, and gets its result. Other teammates in the same reply still start right
  away. If the first one fails or asks you something, the waiting one doesn't start, and the chat says why.
- **One list of questions.** When two or more bots ask you something after one message, the team
  lead (or the bot that started) posts one numbered list of everything they need. Your answer goes
  to the lead, which passes each part on; bots waiting on a question card continue directly.
- **Reminders when a bot waits on you.** When a bot's reply ends by asking you something, or it asks
  with a question card (also Claude's own question tool, which now shows as a card you can answer),
  it reminds you once in the same chat after 24 hours and sends a notification. Writing in that chat
  or answering the question cancels the reminder. Set the delay with `waiting_follow_up_hours` in
  settings (0 turns reminders off). `GET /api/waiting` (you only, never a bot) lists everything bots
  are waiting on you for.
- **See what a reply really cost.** Each reply now shows its fresh tokens (new input, cache writes
  and output) instead of a total padded with cheap cache reads; hover for the full split and the cost
  when the engine reports one. Claude sign-in bots now appear in a bot's **Usage** tab too, and
  **App settings → Usage** lists fresh and cached tokens and cost per day and bot.
- **Token budget per request.** When bots handing work to each other go over it (200k fresh tokens
  by default, 0 turns it off) for one of your messages, they pause with one notice in the chat;
  press **Continue** or say "continue" to let them go on.
- **Updates inside the Mac app.** kwant bots for Mac checks for a new version on start and every 6 hours
  and tells you once per version. **Update to x.y.z…** in the menu bar (or in the web app) downloads
  it, checks its signature, replaces the app and restarts it. If anything goes wrong, the running
  version keeps working. Versions before this one need one last download by hand.

### Changed
- A bot reply that ends with a closing line such as "Anything else?", "Should I continue?" or
  "Want me to also…?" (and now also "Happy to help further?", "Any other questions?", "What else can
  I do for you?") no longer pulls the person's next message back to that bot. Real questions
  ("Which city are you in?") still do, unless the next message clearly fits another bot better.
- UK places (London, Belfast, Jersey, Guernsey, Isle of Man) get metric units with road distances
  and speeds in miles and mph.
- A short message with an attachment ("what's the total on this?" plus a PDF) no longer gets the
  deepest, slowest model tier on its own; asking for depth ("do a deep dive") still does.

### Fixed
- Invisible characters (zero-width, bidi overrides, Unicode tags) are stripped from the city setting.
- A CAPTCHA step now holds the browser before the step appears, so a bot can't act on the page in between.

### Security
- Only the person can check for or install a Mac app update: `POST /api/app/update/check` and
  `/install` refuse a bot's turn token. Bots can still read `GET /api/app/update`.
- Only the person can switch which computer the bots run on (Settings → Computer) or open their
  browser as a window: `PUT /api/settings/computer` and `/api/settings/computer/window` now refuse
  a bot's turn token, like `POST /api/settings`.
- Changing app-wide settings (`POST /api/settings`) is person-only. Bots change the settings they
  are allowed to through their `settings_update` action.

## [Mac 0.1.1] - 2026-10-26

### Added
- **CAPTCHA hand-off.** When a bot hits a CAPTCHA (TikTok slider, reCAPTCHA, hCaptcha, Cloudflare
  Turnstile and others), it stops and notifies the person. **Solve it** opens the page full screen,
  zoomed in on the puzzle, with drag, pinch and keyboard support on phones. The bot continues by itself
  once the puzzle is solved, and skips the site after a time-out (10 minutes by default, in Settings).
  No solving services, browser disguises or proxies. Ordinary "I'm not a robot" boxes and look-alike
  pop-ups don't raise a step.
- Bots see the person's time zone and city, use local units (metric outside the US, Liberia and
  Myanmar) and local sources.
- New routines report their first run in the person's time zone, for example
  "first run: Mon 26 Oct 07:00 Europe/Berlin".
- Web Push: the installed web app gets notifications while it's closed.
- Sign in from another device: one-time sign-in links, a QR code under Settings → "Add a phone or
  browser", an approve prompt on a signed-in device, and a revocable list of signed-in devices.
- People can create and regroup channels; Laya routes every new channel.
- Team-aware suggested prompts in chat.

### Changed
- The kwant.si mascot is the icon of the Mac app, its menu bar and the web app.
- The Mac install window has a light background and a drag arrow to Applications.
- A person's answer goes to the bot that asked; an @mention still wins.
- Steadier routing: Laya gets 4 s before kwant falls back to keywords (`KWNT_LAYA_TIMEOUT_MS`), every
  fallback is logged with its reason, generic verbs such as "send" no longer pick a bot, and greetings
  go to the bot that spoke last or the channel's lead.
- Every screen fits phone widths.
- The web app bundles its fonts and loads nothing from other servers.
- License: AGPL-3.0 plus commercial licenses (see [COMMERCIAL.md](COMMERCIAL.md)). Earlier versions
  stay under MIT/Apache-2.0.

### Fixed
- Handles with a dot, such as "@mr.absurdia", are no longer cut short or answered with "Not sent to …".
- Bot replies show without reopening the chat.
- `kwnt token` prints a one-time link and never the API token.

### Security
- The browser cookie folder is readable only by its owner (`0700`).

## [Mac 0.1.0] - 2026-10-25

First public release of kwant for Mac: one universal app for Apple silicon and Intel Macs (macOS 11 or
later) that runs the kwant server and its interface, with a menu-bar icon. It uses the same data folder
as `kwnt serve` (`~/.kwnt`).

[Mac 0.5.0]: https://github.com/alexsergivan/kwant/releases/tag/mac-v0.5.0
[Mac 0.4.1]: https://github.com/alexsergivan/kwant/releases/tag/mac-v0.4.1
[Mac 0.4.0]: https://github.com/alexsergivan/kwant/releases/tag/mac-v0.4.0
[Mac 0.3.0]: https://github.com/alexsergivan/kwant/releases/tag/mac-v0.3.0
[Mac 0.2.0]: https://github.com/alexsergivan/kwant/releases/tag/mac-v0.2.0
[Mac 0.1.3]: https://github.com/alexsergivan/kwant/releases/tag/mac-v0.1.3
[Mac 0.1.2]: https://github.com/alexsergivan/kwant/releases/tag/mac-v0.1.2
[Mac 0.1.1]: https://github.com/alexsergivan/kwant/releases/tag/mac-v0.1.1
[Mac 0.1.0]: https://github.com/alexsergivan/kwant/releases/tag/mac-v0.1.0

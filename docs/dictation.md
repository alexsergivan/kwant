# Dictation

The message box's mic button records the person's voice and turns it into text in the text box,
where they read and edit it. Nothing reaches a bot before they press Send, and nothing is stored:
the recording stays in memory for the one call, with no attachment, file, chat message or memory.

## On this computer

Settings › This space › Apps & accounts › Dictation, or the mic itself while dictation isn't set up,
offers to install a small speech model on the computer kwant runs on (`kwnt setup --only dictation`
does the same). It never installs by itself. Once it's there every space's mic uses it, before any
OpenAI key, and a recording goes nowhere else. A phone uses it too: it sends the sound to your kwant.
**Remove** in Settings goes back to the OpenAI key.

- It is [whisper.cpp](https://github.com/ggml-org/whisper.cpp)'s `whisper-cli` and the multilingual
  Whisper base model (57 MB), both pinned and checked by SHA-256, in `<data>/dictation`. Before the mic
  uses them kwant tries them on a second of silence (`src/whisper.rs`).
- Whisper makes up words for silence and noise ("you", "Thank you."), so whisper.cpp's voice detection
  (Silero VAD, 885 KB, pinned too) first leaves out what has no voice, keeping a second on each side of
  one. With no voice at all the text is empty.
- Linux (x64, arm64) and Windows (x64) get whisper.cpp's own build. whisper.cpp publishes none for a
  Mac, so there kwant installs `whisper-cpp` with Homebrew; without Homebrew, install that first. Any
  `whisper-cli` already on the PATH is used as is. It isn't in the Docker image yet.
- The page sends 16 kHz mono WAV (`audio/wav`; anything else gets 415 `bad_audio_type`). While the
  person speaks it also sends the last 15 seconds again and again and shows the words above the box.
  The text that lands in the box is the whole recording's, made once they stop.
- The words are written in the language spoken, never translated. Told another language, Whisper
  translates into it, so the mic sends `lang` only when the person chose one (Settings › This space ›
  Apps & accounts › Dictation: English, Deutsch, Français, Español, Italiano, Русский, Polski, Português,
  Nederlands, 简体中文, 日本語), or once Whisper was sure (p 0.9 or more) of the language it heard in 3
  seconds or more of the same recording; that one then holds for the rest. On a few seconds Whisper
  often guesses wrong (German heard as Danish or Turkish), so a recording under 4 seconds with no
  language chosen or heard goes with the browser's language; longer ones are left to Whisper. A code
  Whisper doesn't know is left to its own detection.
- Chinese is written in simplified characters: heard as Chinese, the recording is turned into text again
  with a prompt in simplified Chinese (also sent to OpenAI as `prompt` when `lang` is `zh`).
- Each recording runs one process, stopped after 5 minutes; nothing stays in memory in between.

## With an OpenAI key

The words come from the space's own OpenAI account, in this order (hybrid recall's embeddings use
the same one, from the same code, `src/server/openai_key.rs`; recall then falls back to Ollama,
which has no speech-to-text):

1. An enabled OpenAI API-key account of the space (an `api_key` profile on Codex) with a key.
2. The host's OpenAI key (Settings, else `OPENAI_API_KEY`), unless This machine is off for Codex
   in the space.

Neither is used while the OpenAI API engine is turned off. OpenAI's
`POST /v1/audio/transcriptions` gets the recording with the model `gpt-4o-mini-transcribe`, and
`whisper-1` if OpenAI says the first doesn't exist for the key.

## `GET /api/spaces/:id/transcribe`

Whether the mic button can work in this space. Reads only the database and the data folder:
no network call. `source` is `local` (Whisper on this computer) or `openai`.

```json
{"available": true, "source": "openai", "why": null}
```

```json
{"available": false, "source": null, "why": "Add an OpenAI API key in Apps & accounts to dictate."}
```

`why` is one of:

- `Add an OpenAI API key in Apps & accounts to dictate.`
- `This machine is turned off for OpenAI in this space, so its key isn't used. Add an OpenAI API key to this space in Apps & accounts to dictate.`
- `The OpenAI API is turned off in Apps & accounts. Turn it on to dictate.`

404 `{"error": "no such space", "code": "no_space"}` for an unknown space.

## `POST /api/spaces/:id/transcribe[?lang=xx]`

The recording is the raw body. `Content-Type` is `audio/webm`, `audio/mp4`, `audio/mpeg`,
`audio/wav` or `audio/ogg` (also `audio/x-m4a`, `audio/m4a`, `audio/mp3`, `audio/x-wav`,
`audio/wave`); parameters such as `;codecs=opus` are fine. `lang` is an optional two-letter
ISO-639-1 code (`en`, `de`) of the language spoken; leave it out unless you know it. At most 25 MB.

```
POST /api/spaces/spc_default/transcribe?lang=en
Content-Type: audio/webm;codecs=opus

<recording bytes>
```

200:

```json
{"text": "Book a table for four on Friday at seven.", "lang": "en", "source": "openai"}
```

`lang` is the language the text is in: the one sent, or the one Whisper on kwant's computer heard;
`null` when neither is known.

Only the person can dictate: a bot's turn token (its own tools or an MCP session) gets 403.

At most 2 recordings are read and sent to OpenAI at a time; one more waits up to 30 s for its
turn **before its body is read**, so a waiting recording holds no memory, and one that gets 429
`busy` is never read. A call keeps one copy of the recording: the upload to OpenAI sends that same
buffer between the form fields (for the fallback model too), with its `Content-Length`. So at most
2 × 25 MB of recordings are in memory at once.

Every refusal is `{"error": "<a sentence for the person>", "code": "<code>"}`; 409
`no_transcriber` also has `why`. In the order they are checked:

| Status | `code` | `error` |
|---|---|---|
| 403 | `forbidden` | `only the person can dictate` |
| 404 | `not_found` | `no such space` |
| 409 | `archived` | `this space is archived; restore it first` |
| 413 | `too_large` | `The recording is over 25 MB. Record a shorter message.` (a declared `Content-Length` over 25 MB, before any byte is read) |
| 415 | `bad_audio_type` | `Send the recording as audio/webm, audio/mp4, audio/mpeg, audio/wav or audio/ogg.` (on this computer: `Dictation changed since this page opened. Reload the page, then try again.`) |
| 400 | `bad_lang` | `lang must be a two-letter language code such as en.` |
| 409 | `no_transcriber` | the `why` from GET, also as `why` |
| 429 | `busy` | `Other recordings are being turned into text. Try again in a moment.` (no slot within 30 s; the body isn't read) |
| 400 | `interrupted` | `The recording was interrupted.` (the upload broke off, or sent nothing for 15 s) |
| 413 | `too_large` | as above, at the byte that passes 25 MB |
| 400 | `empty_audio` | `The recording is empty.` |
| 502 | `transcriber_failed` | one of the reasons below |

On this computer the one 502 reason is `kwant's computer couldn't turn the recording into text.`; the log says
why. With an OpenAI key, the 502 reasons are (OpenAI's own error text is never passed on, since its 401 quotes part of the key):

- `The OpenAI key was refused.` (401, 403)
- `OpenAI is limiting this key, or its quota is used up. Try again in a minute.` (429)
- `The recording is too large for OpenAI.` (413)
- `OpenAI couldn't read this recording.` (400, 404, 415, 422)
- `OpenAI had a problem. Try again in a minute.` (other statuses)
- `OpenAI didn't answer in time. Try again in a minute.` (60 s per model tried, so up to 2 minutes
  when the fallback model runs)
- `OpenAI couldn't be reached.`
- `OpenAI's answer couldn't be read.`

The key never appears in an answer or a log line. The log has one line per recording
(`dictation transcribed` or `dictation failed`, with the space, size, model or reason). When
OpenAI can't be reached, one more line has the connection error, without its address.

## Tests

`KWNT_OPENAI_API_BASE` points dictation at another OpenAI address, only in builds with the
`test-seams` feature (as `cargo test` builds). `tests/transcribe_test.rs` uses a stub server; no
test calls the real API.

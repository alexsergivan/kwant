// chat-column-760 (#1816): on wide screens the stream and the floating composer are one centred column with shared
// left and right edges. One width (--kw-size-chat-max from look.json, Tailwind max-w-chat) feeds both, so the two can't
// drift. Own messages stay right-aligned inside it; tables and code in a bot reply may grow to --kw-size-chat-wide,
// centred on the column, once the log is wide enough. Phone and the hidden-chat composer (max-w-3xl) are unchanged.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';

const read = (p) => readFileSync(new URL(`../${p}`, import.meta.url), 'utf8');
const chat = read('src/components/ChatView.tsx');
const look = JSON.parse(read('src/styles/look.json'));
const lookCss = read('src/styles/generated/look.css');
const tw = read('tailwind.config.js');
const modern = read('src/styles/modern.css');

test('one token: the column width lives in look.json and Tailwind reads it as max-w-chat', () => {
  assert.equal(look.size.chatMax, 896, 'the composer width the app already ships');
  assert.equal(look.size.chatWide, 1100, 'wide tables and code');
  assert.match(lookCss, /--kw-size-chat-max:896px;/);
  assert.match(lookCss, /--kw-size-chat-wide:1100px;/);
  assert.match(tw, /maxWidth:\s*\{[^}]*chat:\s*'var\(--kw-size-chat-max\)'/);
});

test('the log centres everything in it on the chat column: its side padding is what is left around the token', () => {
  assert.match(chat, /className=\{`kw-chat-log relative flex-1 overflow-y-auto px-3 py-4 sm:py-6 /, 'phone keeps px-3; sm up the class pads');
  assert.doesNotMatch(chat, /overflow-y-auto px-3 py-4 sm:p-6/, 'no fixed 24 px sides left');
  const rule = /@media \(min-width: 640px\) \{\s*\.kw-chat-log \{([^}]*)\}/.exec(modern)?.[1] ?? '';
  assert.match(rule, /padding-left: max\(1\.5rem, \(100% - var\(--kw-size-chat-max\)\) \/ 2\);/);
  assert.match(rule, /padding-right: max\(1\.5rem, \(100% - var\(--kw-size-chat-max\)\) \/ 2 - 6px\);/, 'gives back the 6 px scrollbar');
  assert.match(rule, /scrollbar-gutter: stable;/, 'same edges with or without a scrollbar');
});

test('no message row has its own narrower or wider cap that could drift from the column', () => {
  assert.doesNotMatch(chat, /max-w-5xl/, 'the old 1024 px rows without mx-auto');
});

test('own messages stay on the right inside the column; bot replies are marked for wide content', () => {
  assert.match(chat, /w-full rounded-xl focus:outline-none \$\{onYourSide \? 'ml-auto flex-row-reverse justify-start'/);
  assert.match(chat, /'flex-1 max-w-4xl items-start'\}`\} data-chat-reply=\{onYourSide \|\| isUser \? undefined : ''\}>/);
  assert.match(chat, /flex-1 max-w-4xl" data-chat-reply="">/, 'the live reply too');
});

test('the composer, its chips, status and hint lines use the same column; hidden chat keeps max-w-3xl', () => {
  assert.doesNotMatch(chat, /max-w-4xl mx-auto/, 'no second number left in ChatView');
  assert.match(chat, /kw-composer relative \$\{chatHidden \? 'max-w-3xl' : 'max-w-chat'\} mx-auto/);
  assert.equal([...chat.matchAll(/\$\{chatHidden \? 'max-w-3xl' : 'max-w-chat'\} mx-auto/g)].length, 3, 'box, idea line, hint line');
  assert.ok([...chat.matchAll(/max-w-chat mx-auto/g)].length >= 5, 'chips row and status lines');
  for (const f of ['WorkingStrip', 'NeedsYouStrip', 'BotBudget', 'ChatStart']) {
    const src = read(`src/components/${f}.tsx`);
    assert.doesNotMatch(src, /max-w-4xl/, `${f} sits in the same column`);
    assert.match(src, /max-w-chat/, f);
  }
});

test('wide tables and code may grow to 1100 px, centred on the reply, only on a wide log', async () => {
  assert.match(chat, /el\.style\.setProperty\('--kw-chat-room', `\$\{w\}px`\);\s*el\.toggleAttribute\('data-chat-wide', chatWide\(w\)\);/);
  assert.match(chat, /export const CHAT_WIDE_MIN = 1000;/);
  assert.match(modern, /\.kw-chat-log\[data-chat-wide\] \{\s*--kw-wide-spill: max\(0px, \(min\(var\(--kw-size-chat-wide\), var\(--kw-chat-room\) - 100px\)/);
  assert.match(modern, /\.kw-chat-log\[data-chat-wide\] \[data-chat-reply\] \.kw-wide \{[^}]*margin-inline: calc\(-1 \* var\(--kw-wide-spill\)\);/);
  // a lazy row clips its paint (content-visibility), so the row holding the wide block bleeds out by the same spill
  assert.match(modern, /\.kw-chat-log\[data-chat-wide\] > \.kw-row-lazy:has\(\[data-chat-reply\] \.kw-wide\) \{[^}]*width: calc\(100% \+ 2 \* var\(--kw-wide-spill\)\);[^}]*padding-inline: var\(--kw-wide-spill\);/);
  assert.match(modern, /\.kw-wide > \* \{\s*width: max-content;\s*min-width: calc\(100% - 2 \* var\(--kw-wide-spill\)\);\s*max-width: min\(100%, var\(--kw-size-chat-wide\)\);/);
  assert.match(read('src/components/ScrollTable.tsx'), /<div className="kw-wide my-3\.5">\s*<div className="relative">/);
  assert.match(read('src/components/CodeBlock.tsx'), /<div className="kw-wide my-3\.5">\s*<div dir="ltr" className="rounded-xl /);
});

test('the log is measured on its border box, so a Panel or window change above the column still re-measures', async () => {
  // QA D1 (#2043): above ~944 px the log's content box is always the chat column (the side padding takes the rest),
  // so a content-box observer never fires when the Panel opens; the border box changes with the log itself.
  assert.match(chat, /const w = el\.clientWidth;/);
  assert.match(chat, /ro\.observe\(el, \{ box: 'border-box' \}\);/);
});

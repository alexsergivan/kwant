// user-messages-read-well (#1811): what a message the person typed shows as. Only code fences, inline code, links
// and @mentions are picked out; everything else stays exactly as typed (a literal * or _, a "# " at a line start,
// "1." lists, HTML). Nothing here is ever rendered as HTML: every piece is plain text the component draws.

export type PlainBlock = { kind: 'text'; text: string } | { kind: 'code'; lang: string; value: string };
export type PlainInline =
  | { kind: 'text'; value: string }
  | { kind: 'code'; value: string }
  | { kind: 'link'; value: string; href: string }
  | { kind: 'mention'; value: string };

const FENCE_OPEN = /^ {0,3}(`{3,}|~{3,})[ \t]*([^\s`]*)[^`]*$/;
const FENCE_CLOSE = /^ {0,3}(`{3,}|~{3,})[ \t]*$/;

/** The text cut into plain stretches and fenced code blocks. A fence left open runs to the end, as in markdown. */
export function plainBlocks(text: string): PlainBlock[] {
  const out: PlainBlock[] = [];
  const lines = (text ?? '').replace(/\r\n?/g, '\n').split('\n');
  let prose: string[] = [];
  const flush = () => {
    // The newline next to a fence belongs to the fence, not to the text: drop blank edge lines.
    while (prose.length && !prose[0].trim()) prose.shift();
    while (prose.length && !prose[prose.length - 1].trim()) prose.pop();
    if (prose.length) out.push({ kind: 'text', text: prose.join('\n') });
    prose = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const open = FENCE_OPEN.exec(lines[i]);
    if (!open) {
      prose.push(lines[i]);
      continue;
    }
    const mark = open[1];
    const body: string[] = [];
    let j = i + 1;
    for (; j < lines.length; j++) {
      const close = FENCE_CLOSE.exec(lines[j]);
      if (close && close[1][0] === mark[0] && close[1].length >= mark.length) break;
      body.push(lines[j]);
    }
    flush();
    out.push({ kind: 'code', lang: open[2].toLowerCase(), value: body.join('\n') });
    i = j;
  }
  flush();
  return out;
}

const URL_RE = /\bhttps?:\/\/[^\s<>"'`]+/gi;
const MENTION_RE = /(@[a-zA-Z0-9_-]+)/g;

/** A URL as typed, without the sentence's own punctuation after it ("see https://x.y/a." links https://x.y/a). */
function trimUrl(url: string): string {
  let u = url;
  for (;;) {
    const last = u[u.length - 1];
    if (/[.,;:!?*_~]/.test(last)) u = u.slice(0, -1);
    else if (last === ')' && (u.match(/\(/g)?.length ?? 0) < (u.match(/\)/g)?.length ?? 0)) u = u.slice(0, -1);
    else if (last === ']' && (u.match(/\[/g)?.length ?? 0) < (u.match(/\]/g)?.length ?? 0)) u = u.slice(0, -1);
    else return u;
  }
}

function withMentions(text: string, out: PlainInline[]) {
  for (const part of text.split(MENTION_RE)) {
    if (!part) continue;
    if (/^@[a-zA-Z0-9_-]+$/.test(part)) out.push({ kind: 'mention', value: part });
    else if (out.length && out[out.length - 1].kind === 'text') (out[out.length - 1] as { value: string }).value += part;
    else out.push({ kind: 'text', value: part });
  }
}

function withLinks(text: string, out: PlainInline[]) {
  let at = 0;
  for (const m of text.matchAll(URL_RE)) {
    const href = trimUrl(m[0]);
    if (!/^https?:\/\/[^/]/i.test(href)) continue;
    withMentions(text.slice(at, m.index), out);
    out.push({ kind: 'link', value: href, href });
    at = (m.index ?? 0) + href.length;
  }
  withMentions(text.slice(at), out);
}

/** One plain stretch cut into text, `code`, links and @mentions. An unmatched backtick stays a backtick. */
export function plainInline(text: string): PlainInline[] {
  const out: PlainInline[] = [];
  let at = 0;
  let i = 0;
  while (i < text.length) {
    if (text[i] !== '`') {
      i++;
      continue;
    }
    let n = 1;
    while (text[i + n] === '`') n++;
    // The closing run has exactly the same length.
    let j = i + n;
    let close = -1;
    while (j < text.length) {
      if (text[j] !== '`') {
        j++;
        continue;
      }
      let k = 1;
      while (text[j + k] === '`') k++;
      if (k === n) {
        close = j;
        break;
      }
      j += k;
    }
    if (close < 0) {
      i += n;
      continue;
    }
    let code = text.slice(i + n, close);
    if (code.length > 2 && code.startsWith(' ') && code.endsWith(' ') && code.trim()) code = code.slice(1, -1);
    if (!code.trim()) {
      i = close + n;
      continue;
    }
    withLinks(text.slice(at, i), out);
    out.push({ kind: 'code', value: code });
    i = at = close + n;
  }
  withLinks(text.slice(at), out);
  return out;
}

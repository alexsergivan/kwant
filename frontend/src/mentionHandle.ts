/** The longest @handle a bot gets; the server's MAX_HANDLE_CHARS (src/router/tags.rs). */
export const MAX_HANDLE_CHARS = 24;

/**
 * The word a bot called `name` is @mentioned by: ASCII letters and digits only, so a mention always reads whole.
 * Spaces, symbols and emoji split words; each word after the first starts with a capital ("Shop helper" →
 * "ShopHelper", "qa_bot" → "qaBot", "Customer Success & Ops 🚀" → "CustomerSuccessOps"). Accents are folded
 * ("Zoë" → "Zoe") and letters with no ASCII form are left out. At most MAX_HANDLE_CHARS, cut after a whole word.
 * A name with no ASCII letter or digit keeps its legacyHandle.
 * Mirrors the server's `mention_handle` (src/router/tags.rs); both are tested against
 * tests/fixtures/mention_handles.json at the repo root. Matching stays case-insensitive.
 */
export function mentionHandle(name: string): string {
  const words: string[] = [];
  let word = '';
  for (const c of Array.from(name)) {
    if (/\p{M}/u.test(c)) continue;
    if (/[\p{Alphabetic}\p{N}]/u.test(c)) {
      word += c.normalize('NFD').replace(/[^A-Za-z0-9]/g, '');
    } else if (word) {
      words.push(word);
      word = '';
    }
  }
  if (word) words.push(word);
  let out = '';
  for (let i = 0; i < words.length; i++) {
    const w = i === 0 ? words[i] : words[i][0].toUpperCase() + words[i].slice(1);
    if (out.length + w.length > MAX_HANDLE_CHARS) {
      if (i === 0) out = w.slice(0, MAX_HANDLE_CHARS);
      break;
    }
    out += w;
  }
  return out || legacyHandle(name);
}

/**
 * The handle a bot had before names-and-handles: its whitespace-separated words joined, each after the first
 * capitalised, symbols and all. The server still routes it, so a saved prompt that wrote it keeps working.
 */
export function legacyHandle(name: string): string {
  const words = name.trim().split(/\s+/).filter(Boolean);
  return words
    .map((w, i) => {
      if (i === 0) return w;
      const chars = Array.from(w);
      return chars[0].toUpperCase() + chars.slice(1).join('');
    })
    .join('');
}

/** Whether teammates can @mention a bot by this handle: false for a name with no ASCII letter or digit. */
export const isMentionable = (handle: string) => /^[A-Za-z0-9]+$/.test(handle);

// Swaps English UI text for another language as React renders it: whole text nodes and the
// placeholder, title and aria-label attributes that exactly match a dictionary entry (or one of its
// patterns). Only a node's value changes, never the tree, so React keeps working on the same nodes.
// Text people and bots wrote (chat replies, code, fields being typed in) is skipped.

export interface Dict {
  exact: Record<string, string>;
  /** Tried in order when no exact entry matches; `$1`… in the replacement as in String.replace. */
  patterns?: Array<[RegExp, string]>;
  /** Tried after those, for placeholder, title and aria-label only. */
  attrPatterns?: Array<[RegExp, string]>;
}

const SKIP = 'script,style,pre,code,textarea,input,[contenteditable="true"],[translate="no"],.markdown-content,[data-plain-text]';
const ATTRS = ['placeholder', 'title', 'aria-label'];

export function translateText(s: string, d: Dict, attr = false): string | null {
  const t = s.trim();
  if (!t || t.length > 300) return null;
  let out: string | undefined = d.exact[t];
  if (out === undefined) {
    for (const [re, rep] of [...(d.patterns ?? []), ...((attr && d.attrPatterns) || [])]) {
      if (re.test(t)) {
        out = t.replace(re, rep);
        break;
      }
    }
  }
  if (out === undefined || out === t) return null;
  return s.slice(0, s.indexOf(t)) + out + s.slice(s.indexOf(t) + t.length);
}

const skipped = (el: Element | null) => !!el?.closest(SKIP);

function textNode(n: Text, d: Dict) {
  if (skipped(n.parentElement)) return;
  const out = translateText(n.nodeValue ?? '', d);
  if (out !== null) n.nodeValue = out;
}

function attrs(el: Element, d: Dict) {
  for (const a of ATTRS) {
    const v = el.getAttribute(a);
    if (v === null) continue;
    // a field's own placeholder is UI text even though the field's value is skipped
    if (a !== 'placeholder' && skipped(el)) continue;
    const out = translateText(v, d, true);
    if (out !== null) el.setAttribute(a, out);
  }
}

function walk(root: Node, d: Dict) {
  if (root.nodeType === 3) return textNode(root as Text, d);
  if (root.nodeType !== 1) return;
  const el = root as Element;
  attrs(el, d);
  if (skipped(el)) return;
  const doc = el.ownerDocument;
  const it = doc.createTreeWalker(el, 1 | 4);
  for (let n = it.nextNode(); n; n = it.nextNode()) {
    if (n.nodeType === 3) textNode(n as Text, d);
    else attrs(n as Element, d);
  }
}

/** Translates the page now and keeps translating what React adds or changes. */
export function translatePage(doc: Document, d: Dict): MutationObserver {
  walk(doc.body, d);
  const title = translateText(doc.title, d);
  if (title !== null) doc.title = title;
  const obs = new MutationObserver((records) => {
    for (const r of records) {
      if (r.type === 'characterData') textNode(r.target as Text, d);
      else if (r.type === 'attributes') attrs(r.target as Element, d);
      else r.addedNodes.forEach((n) => walk(n, d));
    }
  });
  obs.observe(doc.body, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ATTRS });
  return obs;
}

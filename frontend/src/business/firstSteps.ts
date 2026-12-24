// A new business's first two steps, in order and on their own: Otto's business plan is filed in the space's
// Documents, then WebBuilder gets it and builds the whole website.
// Filing goes through the person's own session (spaceDocsApi): the server lets no bot write a document.
import { useEffect, useRef, useState } from 'react';
import { problemText } from '../components/SpaceDocsTab';
import { spaceDocsApi } from '../spaceDocs';
import { errText, type DeskProps } from './apps';
import { ensureBot, lastMessages, loadState, readyEngines, sendTo, type Business } from './otto';
import { pickStyle, styleById, type WebStyle } from './styles';

/** The plan in one of Otto's replies: from its title line to the end. Null when the reply only talks about it. */
export function planIn(text: string): string | null {
  const at = text.search(/^# Business plan\b/im);
  if (at < 0) return null;
  const plan = text.slice(at).replace(/\n```\s*$/, '').trim();
  return (plan.match(/^## /gm)?.length ?? 0) >= 4 ? plan : null;
}

/** The document's name, within what the docs folder takes (no folders, no "..", at most 200 bytes). */
export function planName(business: string, n = 1): string {
  const clean = business
    .replace(/[\p{C}/\\]/gu, ' ')
    .replace(/\.{2,}/g, '.')
    .replace(/\s+/g, ' ')
    .trim();
  return `Business plan - ${[...clean].slice(0, 40).join('').replace(/[.\s]+$/, '')}${n > 1 ? ` ${n}` : ''}.md`;
}

/** Files the plan under a free name: a document already there is never replaced. */
async function filePlan(spaceId: string, business: string, text: string): Promise<string> {
  for (let n = 1; n <= 20; n++) {
    const file = new File([text], planName(business, n), { type: 'text/markdown' });
    const r = await spaceDocsApi.add(spaceId, file);
    if (r.ok) return r.doc.name;
    if (r.kind !== 'exists') throw new Error(r.detail || problemText(r.kind, file));
  }
  throw new Error(problemText('failed', { name: planName(business), size: 0 }));
}

/** A filed document's text, as the person last left it. */
export async function docText(spaceId: string, name: string): Promise<string> {
  const p = await spaceDocsApi.page(spaceId, name, 1);
  if (typeof p === 'string') throw new Error(`${name}: ${p}`);
  return `${p.text_before}${p.match}${p.text_after}${p.cut_after ? '\n\n…' : ''}`;
}

/** The style Otto named in the plan ("Style: bento"), else the one that fits the business's own words. */
export function planStyle(b: Business, plan: string): WebStyle {
  const named = /^[-*\s]*\**Style\**:\**\s*`?([a-z0-9-]+)/im.exec(plan)?.[1];
  return styleById(b.styleId) ?? styleById(named?.toLowerCase()) ?? pickStyle(`${b.name} ${b.brief}`);
}

export const siteTask = (b: Business, doc: string, plan: string, style: string) => `Build the whole website for "${b.name}" now, start to finish, on your own. Otto hands you this with the business plan below; everything you need is in this message, so don't look anything up. Don't ask questions first; where the plan leaves a choice, take the best one and say so at the end.
Style: ${style} (use the style skill in your instructions).

What to make
- index.html, privacy.html, 404.html and one page for each further page in the plan's website brief, all linked to each other; then favicon.svg, robots.txt and sitemap.xml.
- Every page stands alone: its CSS in a <style> tag, icons and pictures as inline SVG, system fonts. Nothing loaded from another site, no trackers. Everything works without JavaScript.
- Finished copy, in the language of the plan. What only the person knows (address, phone, email, VAT number, photos, reviews) is a visible placeholder in [square brackets]. Never invent it, nor reviews, clients or results.
- Contact is a mailto: or tel: link, not a form that sends nowhere.

How to deliver
- If you can write files, work in a site/ folder inside your own folder. Write each file with your file tool, one at a time, never through the shell: a long shell command stops until the person approves it.
- As soon as the pages are written, share each file with share_file under exactly its file name, index.html last. The person sees the site on their desk from those files.
- Only then check every link and page against your skill's budgets, with any script of yours kept inside your folder. Share a file you correct again, under the same name.
- Don't publish it, buy a domain or open an account. End with the list of placeholders to fill in and ask where it should go live.

The business plan (also in Documents as "${doc}"):

${plan}`;

// ---- The site WebBuilder shared ----

export interface SiteFile {
  id: string;
  name: string;
  url: string;
}

/** The newest copy of each file the bot shared, index.html first; empty until index.html is there. */
export function siteOfFiles(list: Array<SiteFile & { source?: string }>): SiteFile[] {
  const seen = new Set<string>();
  const files = list.filter((f) => f.source === 'agent' && /\.(html?|css|js|svg|xml|txt|png|jpe?g|webp)$/i.test(f.name) && !seen.has(f.name) && seen.add(f.name));
  if (!seen.has('index.html')) return [];
  return files.sort((a, b) => Number(b.name === 'index.html') - Number(a.name === 'index.html') || a.name.localeCompare(b.name));
}

/** Whether a bot stopped at an approval card: nothing moves until the person answers it. */
export async function waitsForPerson(botId: string): Promise<boolean> {
  const r = await fetch('/api/approvals', { cache: 'no-store' });
  const list = r.ok ? await r.json() : [];
  return Array.isArray(list) && list.some((a) => a.kwant_id === botId && (a.status === 'pending' || a.status === 'waiting'));
}

export async function siteFiles(botId: string): Promise<SiteFile[]> {
  const r = await fetch(`/api/attachments?context_id=${encodeURIComponent(botId)}`, { cache: 'no-store' });
  if (!r.ok) return [];
  const list = await r.json();
  return Array.isArray(list) ? siteOfFiles(list) : [];
}

/** A page for the preview frame: it may load nothing from outside, and its links to other pages go nowhere
 *  (they'd open kwant's own address); #links still scroll. The frame's sandbox stops scripts. */
export function previewDoc(html: string): string {
  const head = `<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:"><base href="about:srcdoc">`;
  const at = /<head(\s[^>]*)?>/i.exec(html) ?? /<html(\s[^>]*)?>/i.exec(html) ?? /<!doctype[^>]*>/i.exec(html);
  if (!at) return head + html;
  const end = at.index + at[0].length;
  return html.slice(0, end) + head + html.slice(end);
}

// ---- Moving on by itself ----

const EVERY_MS = 6000;

/** Runs the steps while the desk is open; `err` stops them until `retry`. */
export function useLaunch(d: Omit<DeskProps, 'openTool' | 'openSheet' | 'launch'>): { err: string | null; retry: () => void } {
  const [err, setErr] = useState<string | null>(null);
  const now = useRef(d);
  now.current = d;
  const { id, stage } = d.biz;
  const here = !!d.biz.ottoId && d.kwants.some((k) => k.id === d.biz.ottoId);
  useEffect(() => setErr(null), [id]);
  useEffect(() => {
    if (!here || err || (stage !== 'plan' && stage !== 'filed')) return;
    let alive = true;
    let busy = false;
    const step = async () => {
      const { spaceId, kwants, engines, lang, t, patchBiz, update, onBotsAdded } = now.current;
      // Another tab of this desk may already have moved it on.
      const b = loadState(spaceId).businesses.find((x) => x.id === id);
      if (!b || !alive) return;
      if (b.stage !== stage) return patchBiz(id, () => b);
      if (stage === 'plan') {
        const plan = (await lastMessages(b.ottoId!, 20).catch(() => [])).filter((m) => m.sender_role === 'kwant').map((m) => planIn(m.text)).filter(Boolean).pop();
        if (!plan || !alive) return;
        const by = t('planBy', { date: new Date().toLocaleDateString(lang) });
        const planDoc = await filePlan(spaceId, b.name, `${plan}\n\n_${by}_\n`);
        patchBiz(id, (x) => ({ ...x, planDoc, stage: 'filed' }));
        return;
      }
      const plan = await docText(spaceId, b.planDoc!);
      if (!alive) return;
      const style = planStyle(b, plan);
      const b2: Business = { ...b, styleId: style.id };
      const bot = await ensureBot('site', b2, kwants, await readyEngines(engines), lang);
      if (!kwants.some((k) => k.id === bot.id)) onBotsAdded([bot]);
      // Kept before the task goes out, so a retry uses this bot instead of making a second one.
      patchBiz(id, (x) => ({ ...x, styleId: style.id, bots: { ...x.bots, site: bot.id } }));
      await sendTo(bot.id, siteTask(b, b.planDoc!, plan, style.name));
      patchBiz(id, (x) => ({ ...x, stage: 'site' }));
      update((s) => ({ ...s, launches: { ...s.launches, [bot.id]: Date.now() } }));
    };
    const tick = async () => {
      if (busy || document.visibilityState !== 'visible') return;
      busy = true;
      try {
        // One tab at a time. shortcut: no lock on a plain-http address (no navigator.locks), so two tabs open there could file twice.
        if (navigator.locks) await navigator.locks.request(`kwnt.business.${id}`, { ifAvailable: true }, (l) => (l ? step() : undefined));
        else await step();
      } catch (e) {
        if (alive) setErr(errText(e));
      } finally {
        busy = false;
      }
    };
    tick();
    const iv = window.setInterval(tick, EVERY_MS);
    return () => {
      alive = false;
      window.clearInterval(iv);
    };
  }, [id, stage, here, err]);
  return { err, retry: () => setErr(null) };
}

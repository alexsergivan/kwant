// Business desk: the site chip finds the business's own address in its brief, the suggested tasks
// follow how the business started and skip tools that already have a bot, and personas stay lean.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`export { siteOf, suggestions } from './src/business/apps.ts'; export { ottoPersona, botPersona, SPECS, modelInText, pickModel, kickoff, planAsk, readyEngines } from './src/business/otto.ts'; export { planIn, planName, planStyle, siteOfFiles, previewDoc, siteTask } from './src/business/firstSteps.ts'; export { lean } from './src/business/lean.ts';`);
const biz = (start, bots = {}) => ({ id: 'b', name: 'Forno', start, brief: '', styleId: null, ottoId: null, bots, created: 0 });

test('siteOf reads a bare domain or a full address, and nothing else', () => {
  assert.equal(m.siteOf('hexstudio.it — agenzia web'), 'https://hexstudio.it');
  assert.equal(m.siteOf('see http://a.example.com/x, thanks'), 'http://a.example.com/x');
  assert.equal(m.siteOf('a bakery in Padova, no site yet'), null);
});

test('suggestions: three open tools, in the order that fits the start, turning with skip', () => {
  assert.deepEqual(m.suggestions(biz('find')), ['idea', 'research', 'brand']);
  assert.deepEqual(m.suggestions(biz('site', { research: 'k1' })), ['leads', 'social', 'ads']);
  assert.notDeepEqual(m.suggestions(biz('idea'), 1), m.suggestions(biz('idea'), 0));
  assert.deepEqual(m.suggestions(biz('idea', { research: 1, brand: 1, site: 1, leads: 1 })), ['social', 'ads']);
});

test('personas: no front matter, the approval rule once, Otto without the idea skill', () => {
  const b = biz('idea');
  const otto = m.ottoPersona(b, 'en');
  assert.doesNotMatch(otto, /^Goal$/m, 'the idea skill lives with IdeaLab');
  for (const spec of Object.values(m.SPECS)) {
    const p = m.botPersona(spec, b, 'en');
    assert.doesNotMatch(p, /^---$/m, spec.name);
    assert.equal(p.match(/Never without the person's OK/g)?.length, 1, spec.name);
  }
});

test('modelInText: a model named in the task, the longest name winning; nothing named, nothing picked', () => {
  const engines = [
    { id: 'claude', status: 'ready', models: [{ id: 'claude-opus-5-5', label: 'Opus 5.5', default: false }, { id: 'claude-sonnet-5-5', label: 'Sonnet 5.5', default: true }, { id: 'claude-haiku-5-5', label: 'Haiku 5.5', default: false }] },
    { id: 'codex', status: 'signed_out', models: [{ id: 'gpt-5', label: 'GPT-5', default: true }] },
  ];
  assert.equal(m.modelInText('Scrivi i post, usa Haiku', engines), 'claude/claude-haiku-5-5');
  assert.equal(m.modelInText('with opus 5.5 please', engines), 'claude/claude-opus-5-5');
  assert.equal(m.modelInText('use gpt-5', engines), null, 'an engine that cannot run now');
  assert.equal(m.modelInText('a sonnetto shop', engines), null, 'only whole words');
  assert.equal(m.modelInText('just do it', engines), null);
});

test('pickModel: the newest Opus and Sonnet the account lists, by its own order', () => {
  const engines = [{ id: 'claude', status: 'ready', models: ['claude-opus-5-6', 'claude-sonnet-5-6', 'claude-opus-5-5', 'claude-sonnet-5-5'].map((id) => ({ id, label: id, default: false })) }];
  assert.equal(m.pickModel('deep', engines), 'claude/claude-opus-5-6');
  assert.equal(m.pickModel('balanced', engines), 'claude/claude-sonnet-5-6');
});

test('readyEngines: a list still being checked is read again, so the bot gets its model', async (t) => {
  const claude = { id: 'claude', status: 'ready', models: [{ id: 'opus', label: 'Opus 5.6', default: true }] };
  t.mock.method(globalThis, 'fetch', async () => Response.json({ engines: [claude] }));
  assert.equal(m.pickModel('deep', await m.readyEngines([{ ...claude, status: 'checking', models: [] }])), 'claude/opus');
  assert.equal(fetch.mock.callCount(), 1);
  await m.readyEngines([claude]);
  assert.equal(fetch.mock.callCount(), 1, 'a list that is ready is used as it is');
});

const PLAN = '# Business plan: Forno\n\n## Summary\nBread.\n## The offer\nx\n## Customers\ny\n## Website brief\n- **Style:** bento\n';

test('planIn: the whole plan from its title on; talk about a plan, or one with hardly any parts, is not one', () => {
  assert.equal(m.planIn(`Here it is.\n\n${PLAN}`), PLAN.trim());
  assert.equal(m.planIn(`\`\`\`markdown\n${PLAN}\`\`\``), PLAN.trim());
  assert.equal(m.planIn('I will write the "# Business plan: Forno" next.'), null);
  assert.equal(m.planIn('# Business plan: Forno\n\n## Summary\nto follow'), null);
  // Any other opening makes the server ask Otto for mockups after the plan (router/delivery.rs CHANGE_VERBS).
  for (const start of ['idea', 'site', 'find', 'fuzzy']) assert.match(m.kickoff({ ...biz(start), brief: 'an idea' }), /^(Write|Create) /, start);
  assert.match(m.siteTask(biz('idea'), 'x.md', PLAN, 'Bento grid'), /^Build /);
  assert.match(m.ottoPersona(biz('idea'), 'it'), /"# Business plan: Forno"/, 'Otto knows the title line');
  assert.match(m.planAsk(biz('idea')), /"# Business plan: Forno"/, 'an Otto made before this step is told');
});

test('planName: a name the documents folder takes, a new one for a second plan', () => {
  assert.equal(m.planName('Forno Rossi'), 'Business plan - Forno Rossi.md');
  assert.equal(m.planName('Forno', 2), 'Business plan - Forno 2.md');
  assert.equal(m.planName(' ../a\\b\n..c. '), 'Business plan - . a b .c.md');
  assert.ok(new TextEncoder().encode(m.planName('🍞'.repeat(300), 20)).length <= 200);
});

test('planStyle: the person’s pick, then the one Otto named, then the brief', () => {
  assert.equal(m.planStyle({ ...biz('idea'), styleId: 'clay' }, PLAN).id, 'clay');
  assert.equal(m.planStyle(biz('idea'), PLAN).id, 'bento');
  assert.equal(m.planStyle({ ...biz('idea'), brief: 'una rivista di cultura' }, 'Style: none-such').id, 'editorial');
});

test('siteTask carries the whole plan, and publishing still waits for the person', () => {
  const task = m.siteTask(biz('idea'), 'Business plan - Forno.md', PLAN, 'Bento grid');
  assert.ok(task.endsWith(PLAN));
  assert.match(task, /Don't publish it/);
});

test('siteOfFiles: the bot’s newest copy of each file, index first, nothing before index.html is there', () => {
  const f = (id, name, source = 'agent') => ({ id, name, source, url: `/${id}` });
  assert.deepEqual(m.siteOfFiles([f(1, 'privacy.html')]), []);
  const got = m.siteOfFiles([f(4, 'index.html'), f(3, 'privacy.html'), f(2, 'index.html'), f(1, 'mine.html', 'user')]);
  assert.deepEqual(got.map((x) => x.id), [4, 3]);
});

test('previewDoc: the no-network rule comes before anything the page loads', () => {
  for (const html of ['<!doctype html><html><head lang="x"><link href="https://a.b/c.css"></head></html>', '<!doctype html><link href="https://a.b">', '<link href="https://a.b">']) {
    const out = m.previewDoc(html);
    assert.ok(out.indexOf('Content-Security-Policy') < out.indexOf('<link'), html);
  }
  assert.match(m.previewDoc('<header>x</header>'), /^<meta/, '<header> is not <head>');
});

test('a magnetic button leans toward the mouse and lets go; touch never moves it', () => {
  const doc = new JSDOM('<main><button data-magnetic><span>Go</span></button><p>x</p></main>').window.document;
  const [page, b, p] = ['main', 'button', 'p'].map((s) => doc.querySelector(s));
  b.getBoundingClientRect = () => ({ left: 100, top: 50, width: 200, height: 40 });
  const move = (target, pointerType = 'mouse') => m.lean({ target, currentTarget: page, pointerType, clientX: 300, clientY: 70 });
  move(b.firstChild, 'touch');
  assert.equal(b.style.getPropertyValue('--bz-mx'), '');
  move(b.firstChild);
  assert.equal(b.style.getPropertyValue('--bz-mx'), '3.0px');
  move(p);
  assert.equal(b.style.getPropertyValue('--bz-mx'), '');
});

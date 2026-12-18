// Business desk: the site chip finds the business's own address in its brief, the suggested tasks
// follow how the business started and skip tools that already have a bot, and personas stay lean.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`export { siteOf, suggestions } from './src/business/apps.ts'; export { ottoPersona, botPersona, SPECS, modelInText } from './src/business/otto.ts';`);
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

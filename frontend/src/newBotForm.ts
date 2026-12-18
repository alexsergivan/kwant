// The New bot form asks for a name and a job first (36g new-bot-name-first). These two helpers pick the
// avatar from the job until the person picks one, and say when editing a bot should open "More options".
import type { AgentFormData } from './components/NewAgentModal';
import { jobTitle } from './names';
import { parsePick } from './engines';

/**
 * Words in a job that point at one of AVATAR_STYLES, from ModernAvatar's own name rules plus a few plain
 * job words. A word matches at the start of a word ("test" matches "testing", not "latest").
 */
export const JOB_AVATAR_WORDS: Array<[string, string[]]> = [
  ['quizmaster', ['quiz', 'trivia']],
  ['desk', ['support', 'customer', 'front desk', 'help desk', 'reception', 'inbox', 'email', 'booking', 'appointment']],
  ['security', ['security', 'secure', 'vulnerab', 'pentest', 'threat']],
  ['devops', ['devops', 'deploy', 'server', 'infra', 'terminal', 'shell']],
  ['tech_lead', ['tech lead', 'code', 'coding', 'engineer', 'programm']],
  ['architect', ['architect', 'system design']],
  ['fast', ['speed', 'quick', 'fast']],
  ['designer', ['design', 'ux', 'ui']],
  ['data', ['data', 'analy', 'spreadsheet', 'sql', 'chart', 'metric']],
  ['qa', ['qa', 'test', 'bug']],
  ['product', ['product', 'roadmap']],
  ['writer', ['writ', 'docs', 'blog', 'article', 'newsletter', 'proofread']],
  ['research', ['research', 'scien', 'study']],
  ['teacher', ['teach', 'tutor', 'lesson', 'homework']],
  ['marketing', ['marketing', 'seo', 'social media', 'campaign', 'advert']],
  ['legal', ['legal', 'lawyer', 'contract']],
  ['coach', ['coach', 'mentor', 'career']],
  ['traveler', ['travel', 'trip', 'flight', 'hotel']],
  ['chef', ['chef', 'cook', 'recipe', 'meal']],
  ['fitness', ['fitness', 'workout', 'trainer', 'gym']],
  ['party', ['party', 'event', 'birthday', 'wedding']],
  ['builder', ['diy', 'builder', 'handy', 'repair', 'renovat']],
  ['zen', ['wellbeing', 'mindful', 'zen', 'meditat', 'stress']],
  ['home', ['home', 'house', 'chore', 'garden']],
  ['santa', ['santa', 'christmas']],
  ['snap', ['photo']],
  ['tally', ['sign-up', 'signup', 'rsvp']],
];

const escape = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const RULES = JOB_AVATAR_WORDS.map(([id, words]) => [id, new RegExp(`\\b(?:${words.map(escape).join('|')})`, 'i')] as const);

/** The avatar style for a job (then the name): the style whose word comes first, else 'default'. */
export function avatarForJob(job: string, name = ''): string {
  for (const text of [job, name]) {
    let best: { id: string; at: number } | null = null;
    for (const [id, re] of RULES) {
      const m = re.exec(text);
      if (m && (!best || m.index < best.at)) best = { id, at: m.index };
    }
    if (best) return best.id;
  }
  return 'default';
}

/** Whether a bot being edited has something set that "More options" holds, so it opens expanded. */
export function hasCustomMoreOptions(bot: AgentFormData | null | undefined): boolean {
  if (!bot) return false;
  const title = (bot.title ?? '').trim();
  return (
    // "AI Specialist" was the default before names-and-handles; now the default is the job's first line
    (title !== '' && title !== 'AI Specialist' && title !== jobTitle(bot.persona_prompt ?? '')) ||
    (!!bot.preferred_model && bot.preferred_model !== 'auto') ||
    !!(bot.soul ?? '').trim() ||
    !!bot.profile_id ||
    bot.profile_failover === false ||
    !!bot.covers?.length ||
    !!bot.avoids?.length ||
    !!bot.browser_allowed_sites?.length ||
    !!bot.browser_blocked_sites?.length ||
    !!bot.browser_block_private_network ||
    readPromptMode(bot) === 'lean' ||
    readMemoryMode(bot) === 'off' ||
    readBrowserMode(bot) === 'off'
  );
}

/** lean-bot-prompt: how much kwant puts in the bot's system prompt. */
export type PromptMode = 'standard' | 'lean';

/** The bot's prompt mode; a missing or unknown value reads as standard, like the server. */
export function readPromptMode(bot: { prompt_mode?: string | null } | null | undefined): PromptMode {
  return bot?.prompt_mode === 'lean' ? 'lean' : 'standard';
}

/** memory-off-per-bot: whether the bot saves and reads its notes. */
export type MemoryMode = 'on' | 'off';

/** The bot's notes setting; a missing or unknown value reads as on, like the server. */
export function readMemoryMode(bot: { memory_mode?: string | null } | null | undefined): MemoryMode {
  return bot?.memory_mode === 'off' ? 'off' : 'on';
}

/** prompt-blocks-scoped (#2055 point 3): whether the bot has its own browser. */
export type BrowserMode = 'on' | 'off';

/** The bot's browser setting; a missing or unknown value reads as on, like the server. */
export function readBrowserMode(bot: { browser_mode?: string | null } | null | undefined): BrowserMode {
  return bot?.browser_mode === 'off' ? 'off' : 'on';
}

/** Whether the model runs on Ollama or a Custom API (llama.cpp, LM Studio, vLLM and other OpenAI-compatible servers). */
export function runsOnLocalModel(model: string | null | undefined): boolean {
  const family = parsePick(model).family;
  return family === 'ollama' || family === 'custom';
}

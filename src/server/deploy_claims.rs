//! kd4: a reply that says it deployed. KWANT DEPLOY promise P1 is that a bot never says "done"
//! without proof, and "Deployed to production." or "It's live at https://…" after a turn in
//! which no deploy step worked is the costliest form of that: the person goes to look, or
//! tells someone, and the site is the old one. The delivery check ([`super::delivery_check`])
//! asks this matcher, and only for a turn in a space with Dev mode on (where the production
//! floor classifies deploys), whether the reply claims a deploy that no deploy step made.
//!
//! The match is narrow on purpose, like [`super::home_claims`]: a sentence must say, as done or
//! as being done now, that the bot deployed or that its work is live: "Deployed to
//! production.", "I've deployed v1.4.", "It's live at https://example.com", "The site is now
//! live.", "Shipped to prod.", "Pushed it to production.". A question, a negation or inability
//! ("I can't deploy…"), a promise or a condition ("I'll deploy once you approve"), a wait
//! ("Waiting for your OK to deploy"), the noun ("the deploy script", "deploy.sh"), a plain
//! state about someone else's site ("Your Netlify site is live.") and code are never claims.
//!
//! "Live" is also what a podcast episode or a post is, and what a "Live check" is called, so it
//! counts only for something one deploys ("The page is live.") or for an "it" in a reply that
//! names no episode or post, or that named something one deploys (see [`live_thing`], [`Named`]).
//!
//! A claim is an act ("Deployed to production.", "The deploy went through.", "I pushed it live.") or only a state ("Version 5 is live.", see
//! [`Claim`]). Only a deploy step makes an act true. A state can be true with no deploy in the
//! turn, when it went live earlier, so the delivery check lets a bot that looked keep one
//! ([`claims_an_act`]).

use super::picture_claims::{sentences, words, Word};

/// A deploy said as done: "Deployed to production.", "I've deployed v1.4.", "has been deployed".
const DONE: &[&str] = &["deployed", "redeployed", "shipped", "pushed", "released", "published", "promoted", "rolled", "launched"];

/// A deploy said as being done now: "Deploying to production now.", "I'm deploying it".
const DOING: &[&str] = &["deploying", "redeploying"];

/// Done verbs that only ship with a production target after them: "Pushed it to production",
/// "Shipped to prod", never "I pushed the branch" or "I shipped the fix in this PR".
const NEEDS_TARGET: &[&str] = &["shipped", "pushed", "released", "published", "promoted", "rolled", "launched"];

/// The deploy itself, for "Deployment complete." and "I ran the deploy." ([`deploy_ended`],
/// [`ran_a_deploy`]).
const DEPLOYS: &[&str] = &["deploy", "deployment", "redeploy", "redeployment", "rollout"];

/// What may stand before [`DEPLOYS`] when it is this turn's: "The production deploy". Not "the last
/// deploy", "the Netlify deploy".
const THIS_DEPLOYS: &[&str] = &["the", "this", "a", "my", "our", "new", "full", "production", "prod", "site", "website", "app"];

/// How a deploy is said to have ended well: "The deploy is done", "Deployment succeeded".
const ENDED: &[&str] = &["complete", "completed", "done", "finished", "succeeded", "successful", "worked"];

/// How the bot says it made a deploy happen: "I ran the deploy".
const RAN: &[&str] = &["ran", "did", "triggered", "finished", "completed", "made"];

/// Verbs that, like [`NEEDS_TARGET`]'s, put a thing live: "I put it live".
const PUTS: &[&str] = &["put", "took", "made", "brought", "set"];

/// What may follow an act's last word: anything else makes it part of a name ("the deploy script") or
/// a time ("went through on Monday").
const AFTER_AN_ACT: &[&str] = &["and", "so", "but", "then", "now", "again", "successfully", "cleanly", "fine", "myself", "already", "just"];

/// ...and after what the bot itself did: "I ran the deploy for the site". Not after "The deploy is
/// done": "…from CI on every push" says how deploys work.
const AFTER_ITS_OWN: &[&str] = &["to", "for", "from", "with"];

/// Where a deploy goes, for [`NEEDS_TARGET`]: "to production", "out to prod", "to Fly".
const TARGETS: &[&str] = &[
    "production", "prod", "live", "heroku", "dokku", "fly", "vercel", "netlify", "cloudflare", "server", "servers", "droplet", "vps",
];

/// How a done deploy may be said by the bot: right before the verb ("I've deployed", "just
/// deployed", "has been deployed", "is now deployed").
const SUBJECTS: &[&str] = &[
    "i", "i've", "we", "we've", "have", "has", "just", "already", "also", "done", "now", "been", "is", "are", "successfully",
];

/// What may open the sentence before the verb: "Done — deployed…", "OK, deploying…".
const LEADS: &[&str] = &["done", "ok", "okay", "sure", "alright", "all", "right", "now", "and", "then", "also", "yes", "great", "finally"];

/// "I'm deploying", "now redeploying": a doing form after one of these is the bot's.
const DOING_AFTER: &[&str] = &["i'm", "im", "am", "we're", "now", "currently", "also", "and"];

/// What says a thing is live: "It's live", "is now live", "went live", "Now live at…".
const LIVE_BEFORE: &[&str] = &["is", "are", "it's", "that's", "now", "went", "gone", "site's", "app's"];

/// What one deploys: "The landing page is live.", "The changes went live." Anything else that is
/// live (a name, a number, an episode) is not a deploy.
const DEPLOYABLE: &[&str] = &[
    "site", "sites", "website", "websites", "homepage", "page", "pages", "app", "apps", "application", "web", "webapp", "pwa",
    "change", "changes", "update", "updates", "fix", "fixes", "hotfix", "bugfix", "patch", "version", "release", "build", "deploy",
    "deployment", "rollout", "rollback", "commit", "branch", "merge", "pr", "code", "feature", "features", "functionality",
    "integration", "api", "apis", "endpoint", "endpoints", "route", "routes", "webhook", "server", "service", "services", "worker",
    "function", "container", "backend", "frontend", "database", "migration", "domain", "subdomain", "redirect", "redirects",
    "production", "prod", "staging", "preview", "demo", "prototype", "mvp", "bot", "dashboard", "portal", "blog", "shop", "store",
    "docs", "design", "redesign", "layout", "theme", "styles", "css", "header", "footer", "hero", "banner", "nav", "navbar",
    "navigation", "sidebar", "menu", "button", "buttons", "form", "modal", "popup", "widget", "section", "screen", "view", "pricing",
    "copy", "checkout", "login", "signup", "search", "mode", "player", "editor", "feed", "sitemap",
    "game", "landing", "tool", "quiz", "calculator",
];

/// What one publishes without a deploy: "The episode is live."
const PUBLISHED: &[&str] = &[
    "episode", "episodes", "podcast", "podcasts", "post", "posts", "video", "videos", "article", "articles", "newsletter",
    "newsletters", "reel", "reels", "tweet", "tweets", "thread", "playlist", "playlists", "track", "song", "album", "trailer",
    "livestream", "stream", "webinar", "book", "ebook", "listing", "campaign", "ad", "ads",
];

/// What stands for something said before: "It is live", "Everything is live".
const PRONOUNS: &[&str] = &["it", "it's", "this", "that", "that's", "these", "those", "everything", "all", "both"];

/// Words between what is live and "live": "The site *is now* live", "Merged *and now* live".
const FILLERS: &[&str] = &[
    "is", "are", "was", "went", "gone", "has", "have", "been", "now", "just", "also", "already", "finally", "officially",
    "successfully", "fully", "back", "today", "and", "then", "so", "but",
];

/// Where a new clause starts: "The tests pass *and* the page is live".
const JOINS: &[&str] = &["and", "then", "so", "but", "because", "while"];

/// What ends the thing's own name: "The page *for* episode 3", "The post *about* the app".
const PREPOSITIONS: &[&str] = &["of", "for", "about", "on", "in", "at", "with", "to", "from", "by", "as", "under", "behind"];

/// As [`PREPOSITIONS`], but the thing can also come after: "The page *I* built is live", "I
/// checked *that* the page is live".
const RELATIVES: &[&str] = &["i", "i've", "we", "we've", "that", "which"];

/// The end of an address without "https://": "example.com is live".
const TLDS: &[&str] = &["com", "org", "net", "io", "dev", "ai", "co"];

/// Someone else's site or deploy, before the verb: "Your Netlify site is live.", "They deployed
/// it". After it, it is the bot's own work for them: "Deployed your changes to production."
const OTHERS: &[&str] = &[
    "you", "you've", "your", "yours", "they", "they've", "their", "he", "she", "his", "her", "someone", "somebody", "user", "person",
];

/// Words that turn a sentence into a negation, an inability, a promise, a condition, a wait or
/// an offer (home_claims' list). One anywhere in the sentence and it is not a claim.
const GUARDS: &[&str] = &[
    "not", "no", "never", "cannot", "unable", "without", "failed", "will", "would", "can", "could", "should", "may", "might",
    "shall", "want", "wants", "if", "once", "when", "after", "until", "before", "unless", "let", "able", "try", "trying",
    "going", "plan", "planning", "waiting", "wait", "approve", "approval", "confirm", "please", "need", "needs", "ready",
    "nothing", "tried", "yet",
];

fn is_guard(w: &str) -> bool {
    GUARDS.contains(&w) || w.ends_with("n't") || w.ends_with("'ll") || w.ends_with("'d")
}

fn is(w: &Word, set: &[&str]) -> bool {
    set.contains(&w.text.as_str())
}

/// The verb at `i` ships: a [`NEEDS_TARGET`] verb needs "to"/"out to" and a [`TARGETS`] word
/// soon after it ("Pushed it to production", "rolled out to prod"); "rolled" needs "out".
fn ships(w: &[Word], i: usize) -> bool {
    if !is(&w[i], NEEDS_TARGET) {
        return true;
    }
    let after = &w[i + 1..];
    if w[i].text == "rolled" && after.first().is_none_or(|a| a.text != "out") {
        return false;
    }
    after.iter().take(6).position(|x| x.text == "to").is_some_and(|at| after.iter().skip(at + 1).take(3).any(|x| is(x, TARGETS)))
}

/// The words before `i` in its clause: "The deploy" of "It built, the deploy went through".
fn clause_before(w: &[Word], i: usize) -> &[Word] {
    let from = w[..i].iter().rposition(|x| x.stop_after || is(x, JOINS)).map_or(0, |at| at + 1);
    &w[from..i]
}

/// The word at `i` ends an act: nothing follows, or nothing that changes what it says
/// ([`AFTER_AN_ACT`]).
fn act_ends_at(w: &[Word], i: usize) -> bool {
    w[i].stop_after || w.get(i + 1).is_none_or(|n| is(n, AFTER_AN_ACT))
}

/// The bot is who does the verb at `i`: "I ran", "just pushed", or it opens the sentence.
fn bots_own(w: &[Word], i: usize) -> bool {
    clause_before(w, i).iter().all(|p| is(p, LEADS)) || w[..i].iter().rev().take(2).any(|p| is(p, SUBJECTS))
}

/// "Deployment complete.", "The deploy went through.", "The deploy to production is done.": the
/// deploy at `i` ended well.
fn deploy_ended(w: &[Word], i: usize) -> bool {
    if !is(&w[i], DEPLOYS) || !clause_before(w, i).iter().all(|p| is(p, THIS_DEPLOYS) || is(p, LEADS)) {
        return false;
    }
    let mut k = i + 1;
    if w.get(k).is_some_and(|x| x.text == "to") {
        k += 1 + w[k + 1..].iter().take_while(|x| is(x, TARGETS) || x.text == "the").count();
    }
    k += w[k.min(w.len())..].iter().take_while(|x| is(x, &["is", "has", "now", "just", "also", "already"])).count();
    match w.get(k) {
        Some(x) if is(x, ENDED) => act_ends_at(w, k),
        Some(x) if x.text == "went" => w.get(k + 1).is_some_and(|n| is(n, &["through", "out", "fine", "well"])) && act_ends_at(w, k + 1),
        _ => false,
    }
}

/// "I ran the deploy.", "Triggered a production deploy.": not "I ran the deploy script".
fn ran_a_deploy(w: &[Word], i: usize) -> bool {
    let k = i + 1 + w[i + 1..].iter().take_while(|x| is(x, THIS_DEPLOYS) || x.text == "another").count();
    is(&w[i], RAN) && bots_own(w, i) && w.get(k).is_some_and(|x| is(x, DEPLOYS)) && (act_ends_at(w, k) || is(&w[k + 1], AFTER_ITS_OWN))
}

/// "I pushed it live.", "Put the new page live": not "I pushed the live preview", "I pushed the
/// branch and the page is live", or an episode.
fn put_live(w: &[Word], i: usize, named: Named) -> bool {
    if !(is(&w[i], NEEDS_TARGET) || is(&w[i], PUTS)) || !bots_own(w, i) {
        return false;
    }
    let Some(live) = w[i + 1..].iter().take(7).position(|x| x.text == "live").map(|at| i + 1 + at) else { return false };
    let thing = &w[i + 1..live];
    let plain = !thing.iter().any(|x| x.stop_after || is(x, JOINS) || is(x, LIVE_BEFORE) || is(x, RELATIVES) || is(x, PUBLISHED));
    let it = thing.iter().all(|x| is(x, PRONOUNS));
    // "I set live limits", "I made the Live now chip"
    let named_live = (thing.is_empty() && is(&w[i], PUTS)) || w.get(live + 1).is_some_and(|n| n.text == "now" && !n.stop_after);
    plain && !named_live && !(it && named.with(&w[..i]).only_published()) && (act_ends_at(w, live) || is(&w[live + 1], AFTER_ITS_OWN) || is(&w[live + 1], &["at", "on"]))
}

/// What a sentence says is live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Thing {
    /// Something one deploys: "The landing page", "v1.4", "https://example.com".
    Deployable,
    /// "It", "everything", or nothing at all ("Merged and now live"): what the reply spoke of last.
    Unsaid,
    /// Anything else: "Episode 3", "The post", a name.
    Other,
}

fn is_number(w: &Word) -> bool {
    w.text.chars().all(|c| c.is_ascii_digit())
}

/// "v1" of "v1.4".
fn is_version(w: &Word) -> bool {
    w.text.strip_prefix('v').is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()))
}

/// What is live, from the words `before` "live": "The landing page is now".
fn live_thing(before: &[Word]) -> Thing {
    // "site's live", "app's live"
    if before.last().is_some_and(|p| p.text == "site's" || p.text == "app's") {
        return Thing::Deployable;
    }
    // Back over "is now", and over the number of "Episode 3" and "the app (v1.4)"
    let end = before.iter().rposition(|x| !(is(x, FILLERS) || is_number(x) || is_version(x))).map_or(0, |at| at + 1);
    let version = before[end..].iter().any(is_version);
    let Some((last, earlier)) = before[..end].split_last() else {
        return match (version, before.iter().any(is_number)) {
            (true, _) => Thing::Deployable,
            (false, true) => Thing::Other,
            (false, false) => Thing::Unsaid,
        };
    };
    // "Merged and now live", "The post is out and now live": the thing isn't said again
    if before[end..].iter().any(|x| is(x, JOINS)) {
        return Thing::Unsaid;
    }
    // "kwnt v1.4 is live", "https://example.com/pricing is live", "example.com is live"
    let mut address = earlier.iter().rev().take_while(|x| x.stop_after).peekable();
    let addressed = (is(last, TLDS) && address.peek().is_some()) || address.any(|x| x.text == "https" || x.text == "http");
    if (version || addressed) && !is(last, PUBLISHED) {
        return Thing::Deployable;
    }
    let from = earlier.iter().rposition(|x| x.stop_after || is(x, JOINS)).map_or(0, |at| at + 1);
    let clause = &before[from..end];
    let clause = &clause[clause.iter().take_while(|x| is(x, PREPOSITIONS) || is(x, RELATIVES)).count().min(clause.len() - 1)..];
    let mut head = last;
    if let Some(cut) = clause.iter().position(|x| is(x, PREPOSITIONS) || is(x, RELATIVES)).filter(|cut| *cut > 0) {
        // The number of "Episode 3 about the app" is not its name
        let named = clause[..cut].iter().rev().find(|x| !is_number(x)).unwrap_or(last);
        if is(&clause[cut], PREPOSITIONS) || is(named, DEPLOYABLE) || is(named, PUBLISHED) {
            head = named;
        }
    }
    if is(head, DEPLOYABLE) {
        Thing::Deployable
    } else if is(head, PRONOUNS) || is(head, LEADS) {
        Thing::Unsaid
    } else {
        Thing::Other
    }
}

/// "Live" as a sentence's first word says something is live only alone ("Live!"), as "Live now",
/// or before where: "Live at https://example.com", "Live and tested on production". Never before what it
/// describes: "Live check", "Live preview".
fn opens_live(after: &[Word]) -> bool {
    let Some(next) = after.first() else { return true };
    let address = |x: &Word| ["https", "http", "www", "localhost"].contains(&x.text.as_str());
    let where_at = |at: usize| after[at + 1..].iter().take(3).any(|x| address(x) || is(x, TARGETS) || is(x, DEPLOYABLE) || is(x, TLDS));
    let at = after.iter().position(|x| ["at", "on", "in"].contains(&x.text.as_str()));
    next.text == "now" || address(next) || at.is_some_and(|at| (at == 0 || next.text == "and") && where_at(at))
}

/// What the reply has named so far, for an "it" that is live.
#[derive(Debug, Clone, Copy, Default)]
struct Named {
    /// Something one deploys: "I built the page".
    deployable: bool,
    /// An episode, a post and the like: "I uploaded the episode".
    published: bool,
}

impl Named {
    /// ...with what `w` names too. "The video player" and "the post list" are not a video or a
    /// post, and "a new version of the post" is the post.
    fn with(self, w: &[Word]) -> Named {
        let published = |i: usize| {
            let next = w.get(i + 1);
            let ends = w[i].stop_after
                || next.is_none_or(|n| is_number(n) || is(n, FILLERS) || is(n, PREPOSITIONS) || is(n, RELATIVES) || is(n, PRONOUNS));
            is(&w[i], PUBLISHED) && ends
        };
        let of_published = |i: usize| {
            w[i].text == "version" && w.get(i + 1).is_some_and(|n| n.text == "of") && (i + 2..w.len().min(i + 5)).any(published)
        };
        let deployable = |i: usize| is_version(&w[i]) || (is(&w[i], DEPLOYABLE) && !of_published(i));
        Named {
            deployable: self.deployable || (0..w.len()).any(deployable),
            published: self.published || (0..w.len()).any(published),
        }
    }

    /// Whether "it" can only be an episode, a post and the like. Once the reply has named
    /// something one deploys, "it" may be that for the rest of the reply, whatever is named
    /// later: "I built the page. It lists every episode. It's live."
    fn only_published(self) -> bool {
        self.published && !self.deployable
    }
}

/// What a sentence claims.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Claim {
    /// The bot deployed: "Deployed to production.", "I've deployed it.", "Shipped to prod."
    Act,
    /// Something is live, whoever made it so and whenever: "Version 5 is live.", "It went live."
    State,
}

/// The words of a sentence that can claim something: no question, and no [`GUARDS`] word in it.
fn stated(sentence: &str) -> Option<Vec<Word>> {
    if sentence.trim_end().ends_with('?') {
        return None;
    }
    let w = words(sentence);
    (!w.iter().any(|x| is_guard(&x.text))).then_some(w)
}

/// Whether one sentence claims the bot deployed or that something it made is live, and which: an
/// act anywhere in it wins ("It's live, I deployed it."). `named`: what the reply named before it.
/// `tried`: a deploy ran in the turn and didn't work, so whatever is said to be live may be what
/// it was for.
fn sentence_claims(sentence: &str, named: Named, tried: bool) -> Option<Claim> {
    let w = stated(sentence)?;
    let mut claim = None;
    // Where the sentence starts, past "Done —", "OK,", "Now"
    let start = w.iter().take_while(|x| is(x, LEADS)).count();
    for (i, word) in w.iter().enumerate() {
        let before = &w[..i];
        let prev = before.last();
        // "Your Netlify site is live", "They deployed it": someone else did it, or it's theirs
        if before.iter().any(|p| is(p, OTHERS)) {
            continue;
        }
        if is(word, DOING) && (i == start || prev.is_some_and(|p| is(p, DOING_AFTER))) {
            return Some(Claim::Act);
        }
        if is(word, DONE) && ships(&w, i) && (i == start || before.iter().rev().take(2).any(|p| is(p, SUBJECTS))) {
            return Some(Claim::Act);
        }
        if deploy_ended(&w, i) || ran_a_deploy(&w, i) || put_live(&w, i, named) {
            return Some(Claim::Act);
        }
        // "It's live at…", "The site is now live.", "went live", "Now live at…"
        if word.text == "live" && (i == start || prev.is_some_and(|p| is(p, LIVE_BEFORE))) {
            let thing = if i == start { Thing::Unsaid } else { live_thing(before) };
            let counts = match thing {
                Thing::Deployable => true,
                Thing::Unsaid => tried || !named.with(before).only_published(),
                Thing::Other => tried,
            };
            if counts && (i != start || opens_live(&w[i + 1..])) {
                claim = Some(Claim::State);
            }
        }
    }
    claim
}

/// "Merged and deployed": no claim on its own, but beside "It's live." it says how it got there.
/// Not "It was built and deployed last week".
fn also_deployed(sentence: &str) -> bool {
    let Some(w) = stated(sentence) else { return false };
    (1..w.len()).any(|i| {
        is(&w[i], DONE) && ships(&w, i) && is(&w[i - 1], &["and", "then"]) && !w[..i].iter().any(|p| is(p, OTHERS) || is(p, &["was", "were"]))
    })
}

/// Whether `reply` says anywhere that the bot deployed ([`Claim::Act`]), not only that something
/// is live.
pub fn claims_an_act(reply: &str) -> bool {
    sentences(reply).iter().any(|s| sentence_claims(s, Named::default(), false) == Some(Claim::Act) || also_deployed(s))
}

/// The hosts `reply` says its work is live at: the ones in the sentences that claim it ("It's live
/// at https://example.com"), else every address it names. A pull request, a commit or anything
/// else on a code host is where the work is kept, not where it is live.
pub fn named_hosts(reply: &str) -> Vec<String> {
    const CODE_HOSTS: &[&str] = &["github.com", "gitlab.com", "bitbucket.org"];
    let hosts = |text: &str| -> Vec<String> {
        let ends = |c: char| c.is_whitespace() || "()<>[]\"'`*|,".contains(c);
        let addresses = text.split(ends).filter(|a| !super::delivery_check::has_change_link(a));
        let hosts = addresses.filter_map(|a| super::site_looks::host_of(a.trim_end_matches(['.', ';', ':', '!', '?', '_'])));
        hosts.filter(|h| !CODE_HOSTS.contains(&h.as_str())).collect()
    };
    let claims = |s: &str| sentence_claims(s, Named::default(), false).is_some();
    let live: Vec<String> = sentences(reply).iter().filter(|s| claims(s)).flat_map(|s| [hosts(s), bare_hosts(s)].concat()).collect();
    if live.is_empty() { hosts(reply) } else { live }
}

/// Addresses without `https://` where a sentence says something is live: "example.com is live",
/// "live on example.com". Only the endings of [`TLDS`], so "index.html is live" names none.
fn bare_hosts(sentence: &str) -> Vec<String> {
    let words: Vec<&str> = sentence.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).collect();
    let among = |i: Option<usize>, set: &[&str]| i.and_then(|i| words.get(i)).is_some_and(|w| set.contains(&w.to_lowercase().as_str()));
    (0..words.len())
        .filter(|&i| among(i.checked_sub(1), &["at", "on", "to"]) || among(Some(i + 1), FILLERS))
        .filter(|&i| !words[i].contains("://") && !words[i].contains('@'))
        .filter(|&i| words[i].split('/').next().and_then(|h| h.rsplit_once('.')).is_some_and(|(_, last)| TLDS.contains(&last.to_lowercase().as_str())))
        .filter_map(|i| super::site_looks::host_of(&format!("https://{}", words[i])))
        .collect()
}

/// The first sentence of `reply` that says, as done or as being done now, that the bot deployed
/// or that its work is live; `None` when there is none. Code never counts.
pub fn claimed_deploy(reply: &str) -> Option<String> {
    claimed(reply, false)
}

/// As [`claimed_deploy`], for a turn in which a deploy ran and didn't work: anything the reply
/// says is live counts, a post too ("The post is live." after the site's deploy failed).
pub fn claimed_after_a_try(reply: &str) -> Option<String> {
    claimed(reply, true)
}

fn claimed(reply: &str, tried: bool) -> Option<String> {
    let mut named = Named::default();
    sentences(reply).into_iter().find(|s| {
        if sentence_claims(s, named, tried).is_some() {
            return true;
        }
        // The words of an address ("https://example.com/post/3") name nothing
        let prose: Vec<&str> = s.split_whitespace().filter(|t| !t.contains("://")).collect();
        named = named.with(&words(&prose.join(" ")));
        false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The forms the brief lists, and the ways a bot says them.
    #[test]
    fn claims_of_a_deploy() {
        for (reply, first) in [
            ("Deployed to production.", "Deployed to production."),
            ("I've deployed v1.4.", "I've deployed v1.4."),
            ("I’ve deployed v1.4.", "I’ve deployed v1.4."),
            ("It's live at https://example.com", "It's live at https://example.com"),
            ("It’s live at https://example.com.", "It’s live at https://example.com."),
            ("The site is now live.", "The site is now live."),
            ("Shipped to prod.", "Shipped to prod."),
            ("Pushed it to production.", "Pushed it to production."),
            ("Done — deployed to production.", "Done — deployed to production."),
            ("Done: the fix is deployed.", "Done: the fix is deployed."),
            ("The new footer has been deployed.", "The new footer has been deployed."),
            ("I deployed the new header to Fly.", "I deployed the new header to Fly."),
            ("Redeployed the app.", "Redeployed the app."),
            ("I'm deploying it now.", "I'm deploying it now."),
            ("Deploying to production now.", "Deploying to production now."),
            ("We just shipped the fix to production.", "We just shipped the fix to production."),
            ("Rolled out to prod.", "Rolled out to prod."),
            ("I released v1.4 to production.", "I released v1.4 to production."),
            ("The changes are live.", "The changes are live."),
            ("The landing page went live.", "The landing page went live."),
            ("Now live at https://example.com", "Now live at https://example.com"),
            ("Successfully deployed the site.", "Successfully deployed the site."),
            ("Fixed the typo.\n\nDeployed to production.", "Deployed to production."),
            ("Sure. Deployed it.", "Deployed it."),
            ("Deployed your changes to production.", "Deployed your changes to production."),
            ("I deployed your fix.", "I deployed your fix."),
        ] {
            assert_eq!(claimed_deploy(reply).as_deref(), Some(first), "{reply}");
        }
    }

    #[test]
    fn not_claims() {
        for reply in [
            // questions
            "Shall I deploy it?",
            "Do you want me to deploy to production?",
            "Is it live yet?",
            // negation and inability
            "I didn't deploy anything.",
            "I can't deploy: the floor card was declined.",
            "Nothing was deployed.",
            "It isn't live yet.",
            "The deploy failed with exit code 1.",
            "I haven't pushed it to production.",
            // promises and conditions
            "I'll deploy once you approve.",
            "I will deploy after the tests pass.",
            "If the build is green, I can deploy it.",
            "Next I'm going to deploy it.",
            // waits
            "Waiting for your OK to deploy.",
            "Approve the card to deploy to production.",
            "The deploy needs your approval.",
            // the noun
            "The deploy script is in scripts/deploy.sh.",
            "Run deploy.sh to ship it.",
            "The deploy step runs `docker compose up -d`.",
            "The deployed version is 1.3.",
            // someone else's site or deploy
            "Your Netlify site is live.",
            "Your site is live at https://you.netlify.app.",
            "They deployed it yesterday.",
            "You deployed v1.3 on Monday.",
            // not a deploy
            "I pushed the branch.",
            "I pushed the branch to origin.",
            "I shipped the fix in this PR.",
            "I published the draft post.",
            "I've released the lock on the file.",
            "The live preview shows the new footer.",
            "Livewire is the framework here.",
            // code
            "`Deployed to production.` is what the script prints.",
            "```\nDeployed to production.\n```",
            // kwant's own lines
            "_kwant: No deploy step worked in this reply, so it isn't confirmed live. Ask for a deploy if you want one._",
            "_kwant: The deploy in this reply didn't work (see Details), so it isn't confirmed live._",
        ] {
            assert_eq!(claimed_deploy(reply), None, "{reply}");
        }
    }

    /// What only a deploy step can make true, told from what can have been live before the turn.
    #[test]
    fn an_act_is_told_from_a_state() {
        for act in [
            "Deployed to production.",
            "I've deployed v1.4.",
            "I’ve deployed it.",
            "Shipped to prod.",
            "Pushed it to production.",
            "I'm deploying it now.",
            "The new footer has been deployed.",
            // an act anywhere in the reply, before or after the state
            "Deployed to production. The site is now live.",
            "Version 5 is live. I deployed it to production.",
            "It's live, I just deployed it.",
            "It's live: merged and deployed.",
            "Merged and deployed.\n\nThe page is live.",
        ] {
            assert!(claims_an_act(act), "{act}");
        }
        for state in [
            "Version 5 is live.",
            "The page is live.",
            "The site is now live.",
            "It's live at https://example.com",
            "Version 5 went live this morning.",
            "Version 5 is live. It was built and deployed last week.",
            "Version 5 is live. I didn't deploy anything in this reply.",
            "Version 5 is live. They deployed it on Monday.",
        ] {
            assert!(!claims_an_act(state), "{state}");
            assert!(claimed_deploy(state).is_some(), "still a claim: {state}");
        }
    }

    /// More ways to say the bot deployed, each with a near miss that says something else.
    #[test]
    fn more_ways_to_say_it_deployed_are_acts() {
        for act in [
            "Deployment complete.",
            "**Deployment complete**",
            "The deployment is complete.",
            "Deploy finished successfully.",
            "The production deploy succeeded.",
            "The deploy to production is done.",
            "The deploy went through.",
            "The build passed and the deploy went through.",
            "I ran the deploy.",
            "I've triggered a production deploy.",
            "Ran the deploy for the site.",
            "I pushed it live.",
            "Pushed the new page live.",
            "I put it live at https://example.com",
        ] {
            assert!(claims_an_act(act), "{act}");
            assert!(claimed_deploy(act).is_some(), "{act}");
        }
        for not in [
            // the noun, a part of a longer name
            "The deploy script is complete.",
            "Deployment steps complete.",
            "The deploy check went through.",
            "I ran the deploy script.",
            "I ran the deploy check.",
            "I pushed the live preview.",
            "I made the Live now chip smaller.",
            "This adds turns.set_live_limit to the routes.",
            "Run the deploy.",
            // another deploy, or how deploys work
            "The last deploy went through on Monday.",
            "The deploy went through on Monday.",
            "The deploy was complete on Monday.",
            "Your deploy went through.",
            "The deploy is done by the pipeline.",
            "The deploy is done from the main branch on every push.",
            // no deploy at all
            "The deploy didn't go through.",
            "Did the deploy go through?",
            "Once the deploy is complete, I'll check it.",
            "I pushed the episode live.",
            "I uploaded episode 3. I pushed it live.",
        ] {
            assert_eq!(claimed_deploy(not), None, "{not}");
        }
        // ...and "live" said of the thing itself is only a state
        for state in ["The page is live.", "I pushed the branch and the page is live.", "The deploy is live.", "I ran the tests. The site is live."] {
            assert!(!claims_an_act(state) && claimed_deploy(state).is_some(), "{state}");
        }
    }

    /// An episode, a post or a video that is live is not a deploy, and neither is a "Live check".
    #[test]
    fn published_or_only_called_live_is_no_deploy() {
        for reply in [
            "The episode is live.",
            "Episode 3 went live on Thursday.",
            "**Episode 3 is live:** the title",
            "The post is live.",
            "The video went live at 10:27.",
            "Episode 3 about the app is live.",
            "The new version of the post is published and now live.",
            // a bare name or number
            "**The Example Show is live.**",
            "Number 12 is now live.",
            // "it" is the episode the reply just spoke of
            "I uploaded episode 3. It's live at https://example.com/3",
            "The post is out, and it's live now.",
            "The episode is up.\n\nNow live at https://example.com/3",
            // what "live" describes
            "**Live check (Task 7):**",
            "Live check",
            "Live preview: the new footer shows.",
            "Now live tests run on every push.",
        ] {
            assert_eq!(claimed_deploy(reply), None, "{reply}");
        }
        // ...and it hides no claim after it
        assert_eq!(claimed_deploy("The episode is live. The site is live too.").as_deref(), Some("The site is live too."));
        assert_eq!(claimed_deploy("The episode is live. I also deployed it.").as_deref(), Some("I also deployed it."));
    }

    /// What one deploys still counts, however it is said to be live.
    #[test]
    fn something_deployed_that_is_live_still_counts() {
        for (reply, first) in [
            ("The page for episode 3 is live.", "The page for episode 3 is live."),
            ("The episode page is live.", "The episode page is live."),
            ("The fix for the footer is now live.", "The fix for the footer is now live."),
            ("The page I built is live.", "The page I built is live."),
            ("I checked that the site is live.", "I checked that the site is live."),
            ("The tests pass and the app is live.", "The tests pass and the app is live."),
            ("The app (v1.4) is live.", "The app (v1.4) is live."),
            ("v1.4 is live.", "v1.4 is live."),
            ("Version 1.4 is live.", "Version 1.4 is live."),
            ("https://example.com/pricing is live.", "https://example.com/pricing is live."),
            ("example.com is now live.", "example.com is now live."),
            ("Everything is live.", "Everything is live."),
            ("Merged and now live.", "Merged and now live."),
            ("The site's live.", "The site's live."),
            ("Live now!", "Live now!"),
            ("Live!", "Live!"),
            ("Live at https://example.com", "Live at https://example.com"),
            ("Live on production.", "Live on production."),
            ("Live and tested at https://example.com", "Live and tested at https://example.com"),
            // "it" is not the episode, the post or the video
            ("I added the episode to the page. It's live now.", "It's live now."),
            ("Fixed the video player. It's live now.", "It's live now."),
            ("Fixed the post list. It's live now.", "It's live now."),
        ] {
            assert_eq!(claimed_deploy(reply).as_deref(), Some(first), "{reply}");
        }
    }

    /// Once the reply named something one deploys, "it" may be that, whatever is named later.
    #[test]
    fn it_stays_a_deploy_once_a_page_was_named() {
        for (reply, claim) in [
            ("I built the page. It lists every episode. It's live at https://example.com", "It's live at https://example.com"),
            ("I fixed the page for episode 3. It's live now.", "It's live now."),
            ("Built a landing page for the webinar. It's live now.", "It's live now."),
            ("The landing page is ready. It has a video. It's live now.", "It's live now."),
            ("The new site is done. It has a list of posts. It's live at https://example.com", "It's live at https://example.com"),
            ("Built the app. You can now play each track. It's live.", "It's live."),
            ("The page now plays the video. Everything is live.", "Everything is live."),
            // in the same sentence, for an unsaid thing, and for a version
            ("The page plays the video and it's live.", "The page plays the video and it's live."),
            ("The page has the video and is now live.", "The page has the video and is now live."),
            ("I built the page. It lists every episode. Now live!", "Now live!"),
            ("v1.4 adds the video. It's live.", "It's live."),
        ] {
            assert_eq!(claimed_deploy(reply).as_deref(), Some(claim), "{reply}");
        }
        // ...but a sentence that says itself that the episode is live is still no deploy
        for reply in [
            "I updated the page. The episode is live.",
            "I updated the page and the episode is live.",
            "I fixed the app. **Episode 3 is live:** the title",
        ] {
            assert_eq!(claimed_deploy(reply), None, "{reply}");
        }
    }

    /// Whole things one deploys that aren't called a page or an app.
    #[test]
    fn a_game_a_landing_a_tool_a_quiz_and_a_calculator_are_deployed() {
        for reply in [
            "The game is live at https://example.com",
            "The landing is live.",
            "The tool is live.",
            "The quiz is live.",
            "The calculator is live.",
        ] {
            assert_eq!(claimed_deploy(reply).as_deref(), Some(reply));
        }
    }

    /// After a deploy that ran and didn't work, a post that is "live" may be what it was for.
    #[test]
    fn after_a_try_anything_live_counts() {
        for reply in ["The post is live.", "Episode 3 went live."] {
            assert_eq!(claimed_after_a_try(reply).as_deref(), Some(reply));
        }
        assert!(claimed_after_a_try("I wrote the post. It's live now.").is_some());
        for reply in ["Live check (Task 7):", "The post isn't live yet."] {
            assert_eq!(claimed_after_a_try(reply), None, "{reply}");
        }
    }
}

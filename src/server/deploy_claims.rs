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

use super::picture_claims::{sentences, words, Word};

/// A deploy said as done: "Deployed to production.", "I've deployed v1.4.", "has been deployed".
const DONE: &[&str] = &["deployed", "redeployed", "shipped", "pushed", "released", "published", "promoted", "rolled", "launched"];

/// A deploy said as being done now: "Deploying to production now.", "I'm deploying it".
const DOING: &[&str] = &["deploying", "redeploying"];

/// Done verbs that only ship with a production target after them: "Pushed it to production",
/// "Shipped to prod", never "I pushed the branch" or "I shipped the fix in this PR".
const NEEDS_TARGET: &[&str] = &["shipped", "pushed", "released", "published", "promoted", "rolled", "launched"];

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

/// Whether one sentence claims the bot deployed or that something it made is live.
fn sentence_claims(sentence: &str) -> bool {
    if sentence.trim_end().ends_with('?') {
        return false;
    }
    let w = words(sentence);
    if w.iter().any(|x| is_guard(&x.text)) {
        return false;
    }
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
            return true;
        }
        if is(word, DONE) && ships(&w, i) && (i == start || before.iter().rev().take(2).any(|p| is(p, SUBJECTS))) {
            return true;
        }
        // "It's live at…", "The site is now live.", "went live", "Now live at…"
        if word.text == "live" && (i == start || prev.is_some_and(|p| is(p, LIVE_BEFORE))) {
            return true;
        }
    }
    false
}

/// The first sentence of `reply` that says, as done or as being done now, that the bot deployed
/// or that its work is live; `None` when there is none. Code never counts.
pub fn claimed_deploy(reply: &str) -> Option<String> {
    sentences(reply).into_iter().find(|s| sentence_claims(s))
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
}

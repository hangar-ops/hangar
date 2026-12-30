//! Precedents: the owner's earlier decisions on the most similar cases of one automation, which a run is given as
//! data so it can follow what the owner decided before (`hangar_engine::precedents` gathers them, the prompt shows
//! them). Only decisions that carry the owner's own words count: a draft rejected with a reason, an item dropped with
//! a reason, a re-run with a note, a case closed with a reason. Nothing new is stored: they are read from where those
//! decisions already live.
//!
//! "Similar" is plain and explainable: the case itself first, then the distinctive words two situations share, rarer
//! words (across this automation's decisions) weighing more. Nothing leaves the machine to decide it.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// The most precedents a run is given.
pub const MAX: usize = 3;
/// The least weight of shared words a precedent from another case needs, from at least [`MIN_WORDS`] words: a word
/// shared by every candidate weighs 1, a rarer one more.
pub const MIN_SCORE: f64 = 2.0;
/// The fewest words a precedent from another case must share: one word in common is never enough, however rare.
pub const MIN_WORDS: usize = 2;
/// How far back decisions are read.
pub const DAYS: i64 = 365;

crate::str_enum! {
    /// What the owner decided.
    pub enum Kind {
        /// Rejected a draft, saying why.
        Rejected => "rejected",
        /// Dropped an item, saying why.
        Dropped => "dropped",
        /// Re-ran a run with a note.
        Noted => "noted",
        /// Closed a case, saying why.
        Closed => "closed",
    }
}

impl Kind {
    /// The decision as the run is told it.
    pub fn told(self) -> &'static str {
        match self {
            Kind::Rejected => "rejected a draft",
            Kind::Dropped => "dropped an item",
            Kind::Noted => "re-ran it with a note",
            Kind::Closed => "closed the case",
        }
    }
}

/// One earlier decision of the owner's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Precedent {
    pub kind: Kind,
    pub at: DateTime<Utc>,
    /// What it was about, as the run, draft, item or case was titled: outside text.
    pub situation: String,
    /// The owner's own words: their reason or note.
    pub words: String,
    /// Where it came from, for the run page: `signal:<id>`, `run:<id>` (a re-run's note) or `case:<id>`.
    pub source: String,
    /// The case it was in, if any.
    pub case_id: Option<String>,
    /// Where the owner can open it in the app (`#/inbox/<draft>?show=decided`, `#/items/<id>`, `#/runs/<id>`,
    /// `#/cases/<id>`).
    pub link: String,
}

/// Words a situation is made of rather than about, left out of matching.
const COMMON: &[&str] = &[
    "about", "after", "again", "also", "and", "are", "but", "can", "case", "could", "did", "does", "for", "from", "has", "have", "how",
    "into", "its", "new", "not", "now", "one", "our", "out", "should", "than", "that", "the", "their", "then", "there", "these", "this",
    "those", "was", "were", "what", "when", "where", "which", "who", "why", "will", "with", "would", "you", "your",
];

/// The distinctive words of a situation: letters and digits, at least three long, letter case aside, common words left
/// out.
pub fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .map(str::to_lowercase)
        .filter(|w| !COMMON.contains(&w.as_str()))
        .collect()
}

/// The precedents to give a run whose situation is `situation` (its title, inputs, event title and case), in case
/// `case_id`: those of the same case first, then the ones sharing enough distinctive words, best first, newer first
/// on a tie; at most [`MAX`]. Words of `named` (the automation's own name and id, in every one of its titles) say
/// what the automation is, never what a case is about: they never count.
pub fn pick(candidates: Vec<Precedent>, situation: &str, case_id: Option<&str>, named: &str) -> Vec<Precedent> {
    let named = words(named);
    let about = |text: &str| -> BTreeSet<String> { words(text).difference(&named).cloned().collect() };
    let mine = about(situation);
    let theirs: Vec<BTreeSet<String>> = candidates.iter().map(|p| about(&p.situation)).collect();
    // A word few decisions share says more than one in all of them.
    let mut df: BTreeMap<String, usize> = BTreeMap::new();
    for w in theirs.iter().flatten() {
        *df.entry(w.clone()).or_default() += 1;
    }
    let n = candidates.len() as f64;
    let idf = |w: &str| ((n + 1.0) / (*df.get(w).unwrap_or(&0) as f64 + 1.0)).ln() + 1.0;
    let mut scored: Vec<(f64, Precedent)> = candidates
        .into_iter()
        .zip(theirs)
        .filter_map(|(p, ws)| {
            let same_case = case_id.is_some() && p.case_id.as_deref() == case_id;
            let common: Vec<&String> = ws.intersection(&mine).collect();
            let shared: f64 = common.iter().map(|w| idf(w)).sum();
            let score = if same_case { f64::MAX } else { shared };
            (same_case || common.len() >= MIN_WORDS && shared >= MIN_SCORE).then_some((score, p))
        })
        .collect();
    scored.sort_by(|(a, p), (b, q)| b.total_cmp(a).then(q.at.cmp(&p.at)));
    scored.into_iter().take(MAX).map(|(_, p)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(kind: Kind, days_ago: i64, situation: &str, case: Option<&str>) -> Precedent {
        Precedent {
            kind,
            at: Utc::now() - chrono::Duration::days(days_ago),
            situation: situation.into(),
            words: format!("why {situation}"),
            source: format!("signal:{situation}"),
            case_id: case.map(String::from),
            link: String::new(),
        }
    }

    #[test]
    fn words_are_the_distinctive_ones() {
        let w = words("[VOTE] Release Lumen 3.2.0rc1: the KEYS file, and what's new");
        assert!(w.contains("vote") && w.contains("release") && w.contains("lumen") && w.contains("keys") && w.contains("0rc1"));
        assert!(!w.contains("the") && !w.contains("and") && !w.contains("new") && !w.contains("3"), "{w:?}");
    }

    #[test]
    fn the_same_case_first_then_shared_words_and_unrelated_ones_never() {
        let picked = pick(
            vec![
                p(Kind::Rejected, 30, "[VOTE] Release Lumen 3.1.4rc2 checksums", None),
                p(Kind::Dropped, 5, "Weekly digest of merged pull requests", None),
                p(Kind::Noted, 60, "[VOTE] Release Lumen 3.0.0rc1 signatures", None),
                p(Kind::Closed, 90, "Anything at all", Some("c1")),
            ],
            "[VOTE] Release Lumen 3.2.0rc1",
            Some("c1"),
            "",
        );
        let got: Vec<&str> = picked.iter().map(|p| p.situation.as_str()).collect();
        // The same case, then the one sharing the most words (`0rc1` too), then the other.
        assert_eq!(got, ["Anything at all", "[VOTE] Release Lumen 3.0.0rc1 signatures", "[VOTE] Release Lumen 3.1.4rc2 checksums"]);
        assert!(
            pick(vec![p(Kind::Dropped, 1, "Weekly digest of merged pull requests", None)], "[VOTE] Release Lumen", None, "").is_empty()
        );
    }

    #[test]
    fn one_shared_word_is_not_enough_and_at_most_three_are_given() {
        assert!(pick(vec![p(Kind::Rejected, 1, "Lumen newsletter", None)], "Release Lumen 3.2", None, "").is_empty(), "one word only");
        let many: Vec<Precedent> = (0..6).map(|i| p(Kind::Rejected, i, "release lumen checksums", None)).collect();
        let picked = pick(many, "release lumen checksums", None, "");
        assert_eq!(picked.len(), MAX);
        assert!(picked.windows(2).all(|w| w[0].at >= w[1].at), "newer first on a tie");
    }

    #[test]
    fn one_rare_word_is_not_enough_however_many_decisions_there_are() {
        // Among twenty decisions a word only one of them has weighs over 3, more than the least weight alone.
        let mut many: Vec<Precedent> = (0..19).map(|i| p(Kind::Rejected, i, &format!("weekly digest {i}"), None)).collect();
        many.push(p(Kind::Rejected, 30, "checksums mismatch", None));
        assert!(pick(many.clone(), "checksums of the tarball", None, "").is_empty(), "one word in common");
        assert_eq!(pick(many, "checksums mismatch in the tarball", None, "").len(), 1, "two");
    }

    #[test]
    fn the_automations_own_name_in_every_title_never_counts() {
        // Every run of "Ask the codebase (lookup)" is titled with it: those three words match any two runs.
        let noted = p(Kind::Noted, 1, "Ask the codebase (lookup): Which database migration creates the hold table?", None);
        let ask = |q: &str| format!("Ask the codebase (lookup): {q}");
        let named = "Ask the codebase (lookup) ask-lookup";
        assert!(pick(vec![noted.clone()], &ask("What is the largest JSON body the API reads?"), None, named).is_empty());
        assert_eq!(pick(vec![noted], &ask("Which database migration creates the countdown table?"), None, named).len(), 1);
    }
}

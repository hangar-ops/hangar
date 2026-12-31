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

/// Letters of other scripts that read as a Latin one (Cyrillic and Greek, lower case), mapped to it. The rest of the
/// look-alikes `NFKC` already folds (full-width, mathematical and circled letters, ligatures).
const CONFUSABLES: &[(char, char)] = &[
    ('а', 'a'),
    ('е', 'e'),
    ('о', 'o'),
    ('р', 'p'),
    ('с', 'c'),
    ('у', 'y'),
    ('х', 'x'),
    ('і', 'i'),
    ('ј', 'j'),
    ('ѕ', 's'),
    ('һ', 'h'),
    ('ԁ', 'd'),
    ('ӏ', 'l'),
    ('ԛ', 'q'),
    ('ԝ', 'w'),
    ('ɡ', 'g'),
    ('ς', 'σ'),
    ('ο', 'o'),
    ('α', 'a'),
    ('ν', 'v'),
    ('ρ', 'p'),
    ('ε', 'e'),
    ('ι', 'i'),
    ('κ', 'k'),
    ('τ', 't'),
    ('υ', 'u'),
    ('χ', 'x'),
    ('β', 'b'),
    ('η', 'n'),
    ('μ', 'u'),
];

/// `text` as matching sees it: invisible characters out, `NFKC`, lower case, and look-alike letters of other scripts
/// folded to the Latin one they pass for, so a word written with a Cyrillic `а` is the word.
pub fn fold(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    // Lower case on the whole text, so a Greek final sigma and the like come out as the language writes them.
    let lower = crate::kindex::strip_hidden(text).nfkc().collect::<String>().to_lowercase();
    lower.chars().map(|c| CONFUSABLES.iter().find(|(from, _)| *from == c).map_or(c, |(_, to)| *to)).collect()
}

/// The distinctive words of a situation: letters and digits, at least three long, letter case aside, look-alike
/// letters folded ([`fold`]), common words left out.
pub fn words(text: &str) -> BTreeSet<String> {
    words_in_order(text).into_iter().collect()
}

/// [`words`] in the order they first appear in `text`.
pub fn words_in_order(text: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3 && !COMMON.contains(w))
        .filter(|w| seen.insert((*w).to_string()))
        .map(String::from)
        .collect()
}

/// The most words a run's text inputs add to its situation: inputs are outside text, so a long one must not drown
/// the run's own title in matching.
pub const MAX_INPUT_WORDS: usize = 12;

/// The precedents to give a run whose situation is `situation` (its title, capped inputs, event title and case) and
/// whose title alone is `title`, in case `case_id`: those of the same case first, then the ones sharing enough
/// distinctive words, best first, newer first on a tie; at most [`MAX`]. A candidate scores by the share of its own
/// situation's weight the run's words match, never by the raw sum, so a run padded with the words of other decisions
/// cannot make them all outrank the real match; and the best match on the title alone always keeps one slot. Words
/// of `named` (the automation's own name and id, in every one of its titles) say what the automation is, never what a
/// case is about: they never count.
pub fn pick(candidates: Vec<Precedent>, situation: &str, title: &str, case_id: Option<&str>, named: &str) -> Vec<Precedent> {
    let named = words(named);
    let about = |text: &str| -> BTreeSet<String> { words(text).difference(&named).cloned().collect() };
    let mine = about(situation);
    let mine_title = about(title);
    let theirs: Vec<BTreeSet<String>> = candidates.iter().map(|p| about(&p.situation)).collect();
    // A word few decisions share says more than one in all of them.
    let mut df: BTreeMap<String, usize> = BTreeMap::new();
    for w in theirs.iter().flatten() {
        *df.entry(w.clone()).or_default() += 1;
    }
    let n = candidates.len() as f64;
    let idf = |w: &str| ((n + 1.0) / (*df.get(w).unwrap_or(&0) as f64 + 1.0)).ln() + 1.0;
    // The share (0..=1) of a candidate's own weight that `against` matches, when it passes the least words and weight.
    let share = |ws: &BTreeSet<String>, against: &BTreeSet<String>| -> Option<f64> {
        let common: Vec<&String> = ws.intersection(against).collect();
        let shared: f64 = common.iter().map(|w| idf(w)).sum();
        let own: f64 = ws.iter().map(|w| idf(w)).sum();
        (common.len() >= MIN_WORDS && shared >= MIN_SCORE).then_some(shared / own)
    };
    // (score, title-only score, precedent)
    let mut scored: Vec<(f64, Option<f64>, Precedent)> = candidates
        .into_iter()
        .zip(theirs)
        .filter_map(|(p, ws)| {
            let same_case = case_id.is_some() && p.case_id.as_deref() == case_id;
            let by_title = share(&ws, &mine_title);
            let score = if same_case { Some(f64::MAX) } else { share(&ws, &mine) };
            score.map(|s| (s, by_title, p))
        })
        .collect();
    let newer = |a: &Precedent, b: &Precedent| b.at.cmp(&a.at);
    scored.sort_by(|(a, _, p), (b, _, q)| b.total_cmp(a).then(newer(p, q)));
    // The best match on the title alone, if the top picks leave it out, takes the last slot.
    let best_title = scored
        .iter()
        .enumerate()
        .filter_map(|(i, (_, t, p))| t.map(|t| (i, t, p)))
        .max_by(|(_, a, p), (_, b, q)| a.total_cmp(b).then(newer(q, p)))
        .map(|(i, _, _)| i);
    let mut picked: Vec<usize> = (0..scored.len().min(MAX)).collect();
    if let Some(i) = best_title.filter(|i| *i >= MAX) {
        // The slot comes from the last pick that is no same-case precedent (those always stay).
        if let Some(at) = picked.iter().rposition(|&j| scored[j].0 != f64::MAX) {
            picked.remove(at);
            picked.push(i);
        }
    }
    let mut scored: Vec<Option<Precedent>> = scored.into_iter().map(|(_, _, p)| Some(p)).collect();
    picked.into_iter().filter_map(|i| scored[i].take()).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_title_slot_replaces_the_weakest_pick_when_three_others_score_higher() {
        let many = vec![
            p(Kind::Rejected, 1, "alpha beta gamma delta", None),
            p(Kind::Rejected, 2, "alpha beta gamma epsilon", None),
            p(Kind::Rejected, 3, "alpha beta gamma zeta", None),
            p(Kind::Rejected, 4, "theta iota", None),
        ];
        let got = pick(many, "alpha beta gamma delta epsilon zeta theta iota", "theta iota", None, "");
        assert_eq!(got.len(), MAX, "{got:?}");
        assert!(got.iter().any(|x| x.situation == "theta iota"), "the best title match keeps a slot: {got:?}");
    }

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
    fn look_alike_letters_are_the_words_they_pass_for() {
        // A Cyrillic `а`/`о`/`е`, a full-width `ｓ` and a zero-width joiner inside a word.
        let w = words("Rеlеаsе Lumеn ｓignatures ch\u{200d}ecksums");
        assert!(w.contains("release") && w.contains("lumen") && w.contains("signatures") && w.contains("checksums"), "{w:?}");
    }

    #[test]
    fn padding_a_situation_with_other_decisions_words_never_crowds_out_the_title_match() {
        let mut c = vec![p(Kind::Rejected, 5, "[VOTE] Release Lumen 3.1.0rc1 checksums", None)];
        for i in 0..8 {
            c.push(p(Kind::Rejected, 10 + i, &format!("[VOTE] Release Lumen 3.0.{i}rc1 signatures"), None));
        }
        c.push(p(Kind::Rejected, 40, "payroll zebra quartz walnut falcon ribbon", None));
        c.push(p(Kind::Rejected, 41, "marmalade kestrel obsidian tundra cobalt meadow", None));
        c.push(p(Kind::Rejected, 42, "saffron lantern gadget pewter harbor violet", None));
        let title = "[VOTE] Release Lumen 3.2.0rc1 checksums";
        let padded = format!(
            "{title}\npayroll zebra quartz walnut falcon ribbon marmalade kestrel obsidian tundra cobalt meadow saffron lantern gadget pewter harbor violet"
        );
        let got = pick(c, &padded, title, None, "");
        assert!(
            got.iter().any(|x| x.situation.ends_with("3.1.0rc1 checksums")),
            "{:?}",
            got.iter().map(|x| &x.situation).collect::<Vec<_>>()
        );
        assert_eq!(got.len(), MAX);
    }

    #[test]
    fn the_title_slot_never_takes_a_same_case_precedents_place() {
        let mut c: Vec<Precedent> = (0..3).map(|i| p(Kind::Closed, i, &format!("unrelated topic {i}"), Some("c1"))).collect();
        c.push(p(Kind::Rejected, 9, "[VOTE] Release Lumen checksums", None));
        let got = pick(c, "[VOTE] Release Lumen checksums", "[VOTE] Release Lumen checksums", Some("c1"), "");
        assert_eq!(got.len(), MAX);
        assert!(got.iter().all(|x| x.case_id.as_deref() == Some("c1")), "three of the same case fill it");
        // With room, the title match takes a slot.
        let mut c: Vec<Precedent> = vec![p(Kind::Closed, 1, "unrelated topic", Some("c1"))];
        c.extend((0..4).map(|i| p(Kind::Rejected, 1 + i, &format!("[VOTE] Release Lumen padded{i}"), None)));
        c.push(p(Kind::Rejected, 30, "[VOTE] Release Lumen checksums", None));
        let got = pick(c, "[VOTE] Release Lumen checksums", "[VOTE] Release Lumen checksums", Some("c1"), "");
        assert!(got.iter().any(|x| x.situation.ends_with("checksums")) && got[0].case_id.is_some(), "{got:?}");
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
            "[VOTE] Release Lumen 3.2.0rc1",
            Some("c1"),
            "",
        );
        let got: Vec<&str> = picked.iter().map(|p| p.situation.as_str()).collect();
        // The same case, then the one sharing the most words (`0rc1` too), then the other.
        assert_eq!(got, ["Anything at all", "[VOTE] Release Lumen 3.0.0rc1 signatures", "[VOTE] Release Lumen 3.1.4rc2 checksums"]);
        assert!(
            pick(vec![p(Kind::Dropped, 1, "Weekly digest of merged pull requests", None)], "[VOTE] Release Lumen", "", None, "").is_empty()
        );
    }

    #[test]
    fn one_shared_word_is_not_enough_and_at_most_three_are_given() {
        assert!(pick(vec![p(Kind::Rejected, 1, "Lumen newsletter", None)], "Release Lumen 3.2", "", None, "").is_empty(), "one word only");
        let many: Vec<Precedent> = (0..6).map(|i| p(Kind::Rejected, i, "release lumen checksums", None)).collect();
        let picked = pick(many, "release lumen checksums", "", None, "");
        assert_eq!(picked.len(), MAX);
        assert!(picked.windows(2).all(|w| w[0].at >= w[1].at), "newer first on a tie");
    }

    #[test]
    fn one_rare_word_is_not_enough_however_many_decisions_there_are() {
        // Among twenty decisions a word only one of them has weighs over 3, more than the least weight alone.
        let mut many: Vec<Precedent> = (0..19).map(|i| p(Kind::Rejected, i, &format!("weekly digest {i}"), None)).collect();
        many.push(p(Kind::Rejected, 30, "checksums mismatch", None));
        assert!(pick(many.clone(), "checksums of the tarball", "", None, "").is_empty(), "one word in common");
        assert_eq!(pick(many, "checksums mismatch in the tarball", "", None, "").len(), 1, "two");
    }

    #[test]
    fn the_automations_own_name_in_every_title_never_counts() {
        // Every run of "Ask the codebase (lookup)" is titled with it: those three words match any two runs.
        let noted = p(Kind::Noted, 1, "Ask the codebase (lookup): Which database migration creates the hold table?", None);
        let ask = |q: &str| format!("Ask the codebase (lookup): {q}");
        let named = "Ask the codebase (lookup) ask-lookup";
        assert!(pick(vec![noted.clone()], &ask("What is the largest JSON body the API reads?"), "", None, named).is_empty());
        assert_eq!(pick(vec![noted], &ask("Which database migration creates the countdown table?"), "", None, named).len(), 1);
    }
}

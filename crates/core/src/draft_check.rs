//! The draft check (`draft_check: true` in `automation.yaml`, off by default): before a run's drafts reach the owner,
//! one AI call reads them beside the owner's own rules for that automation (every row of its decision table) and the
//! earlier decisions the run was given (its precedents), and names any draft that may go against one.
//!
//! It only ever restricts, like the table: a draft it names waits for the owner whatever its policy, and so does
//! every draft of a run whose check could not be done (fails closed). It never refuses, sends or changes a draft.
//! The answer is outside text: which rule a draft may go against is read as a number into the list Hangar gave, so
//! the rule shown is always the owner's own words, and the check's reason is one plain line, shown as the check's.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The key in `automation.yaml`.
pub const KEY: &str = "draft_check";
/// The longest reason kept from the check, in characters.
pub const MAX_WHY: usize = 300;
/// The most of one draft's text the check reads, in characters.
pub const MAX_TEXT: usize = 8_000;

crate::str_enum! {
    /// Where a rule the draft was checked against comes from.
    pub enum RuleKind {
        /// A row of the automation's decision table.
        Row => "row",
        /// One of the owner's earlier decisions the run was given (a precedent).
        Decision => "decision",
    }
}

/// One thing a draft is checked against: the owner's own words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub kind: RuleKind,
    /// The owner's words: a row's `words`, or the reason or note of a decision.
    pub words: String,
    /// What a decision was about (its draft, item, run or case title); `None` for a row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// Where the owner can open it: a decision's link in the app; `None` for a row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

crate::str_enum! {
    /// What the check found for one draft.
    pub enum Verdict {
        /// It read the draft and found nothing against the owner's rules.
        Clear => "clear",
        /// It found the draft may go against one or more of them.
        Flagged => "flagged",
        /// It could not be done, or its answer could not be read: the draft is treated as not checked.
        Failed => "failed",
    }
}

/// A rule the check found a draft may go against, and its reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub rule: Rule,
    /// The check's reason: one plain line, outside text.
    pub why: String,
}

/// The check of one draft, kept on the draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftCheck {
    pub verdict: Verdict,
    /// How many rules it was checked against.
    pub rules: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub found: Vec<Finding>,
    /// Why it could not be done (`Failed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The AI tool and model that checked it, as the app names them ("Claude Code · haiku").
    pub by: String,
}

impl DraftCheck {
    /// Whether it keeps the draft from going on its own: anything but a clear check.
    pub fn holds(&self) -> bool {
        self.verdict != Verdict::Clear
    }

    /// Why a draft that could go on its own waits for the owner instead, as its outcome says.
    pub fn held(&self) -> Option<String> {
        match self.verdict {
            Verdict::Clear => None,
            Verdict::Flagged => {
                let words = self.found.first().map(|f| f.rule.words.as_str()).unwrap_or_default();
                Some(format!("Held by the draft check: it may go against “{words}”"))
            }
            Verdict::Failed => Some(format!(
                "Held: the draft check could not be done ({}), so it does not go unchecked",
                self.error.as_deref().unwrap_or("no answer")
            )),
        }
    }

    /// A check that could not be done.
    pub fn failed(rules: usize, by: &str, why: &str) -> Self {
        DraftCheck { verdict: Verdict::Failed, rules, found: vec![], error: Some(one_line(why, MAX_WHY)), by: by.into() }
    }
}

/// The structured answer the check is asked for.
pub fn schema() -> Value {
    json!({
        "type": "object",
        "required": ["drafts"],
        "additionalProperties": false,
        "properties": {
            "drafts": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["draft", "goes_against"],
                    "additionalProperties": false,
                    "properties": {
                        "draft": { "type": "integer" },
                        "goes_against": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["rule", "why"],
                                "additionalProperties": false,
                                "properties": { "rule": { "type": "integer" }, "why": { "type": "string" } }
                            }
                        }
                    }
                }
            }
        }
    })
}

/// `text` as one plain line of at most `max` characters: no control or invisible characters, spaces collapsed.
pub fn one_line(text: &str, max: usize) -> String {
    let shown = crate::kindex::strip_hidden(text);
    let plain: String = shown.chars().map(|c| if c.is_control() || c == '\u{fffe}' || c == '\u{ffff}' { ' ' } else { c }).collect();
    let line = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > max { format!("{}…", line.chars().take(max - 1).collect::<String>().trim_end()) } else { line }
}

/// Read the check's answer for `drafts` drafts checked against `rules` (both numbered from 1 in the question).
/// Every draft must be answered, once, naming only rules that were given; otherwise the whole answer is unreadable
/// (`Err`, why) and every draft counts as not checked.
pub fn read(answer: &Value, rules: &[Rule], drafts: usize, by: &str) -> Result<Vec<DraftCheck>, String> {
    let items = answer.get("drafts").and_then(Value::as_array).ok_or("the answer has no list of drafts")?;
    let mut out: Vec<Option<DraftCheck>> = vec![None; drafts];
    for item in items {
        let n = item.get("draft").and_then(Value::as_u64).ok_or("a draft in the answer has no number")?;
        let slot = usize::try_from(n)
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| out.get_mut(i))
            .ok_or_else(|| format!("the answer names draft {n}, which was not asked about"))?;
        if slot.is_some() {
            return Err(format!("the answer names draft {n} twice"));
        }
        let against = item.get("goes_against").and_then(Value::as_array).ok_or_else(|| format!("draft {n} has no list of rules"))?;
        let mut found: Vec<Finding> = Vec::new();
        for f in against {
            let r = f.get("rule").and_then(Value::as_u64).ok_or_else(|| format!("draft {n} names a rule without a number"))?;
            let rule = usize::try_from(r)
                .ok()
                .and_then(|r| r.checked_sub(1))
                .and_then(|i| rules.get(i))
                .ok_or_else(|| format!("draft {n} names rule {r}, which was not given"))?;
            if found.iter().any(|x| &x.rule == rule) {
                continue;
            }
            let why = one_line(f.get("why").and_then(Value::as_str).unwrap_or_default(), MAX_WHY);
            let why = if why.is_empty() { "No reason given.".to_string() } else { why };
            found.push(Finding { rule: rule.clone(), why });
        }
        let verdict = if found.is_empty() { Verdict::Clear } else { Verdict::Flagged };
        *slot = Some(DraftCheck { verdict, rules: rules.len(), found, error: None, by: by.into() });
    }
    out.into_iter().enumerate().map(|(i, c)| c.ok_or_else(|| format!("the answer says nothing about draft {}", i + 1))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(kind: RuleKind, words: &str) -> Rule {
        Rule { kind, words: words.into(), about: None, link: None }
    }

    #[test]
    fn an_answer_names_rules_by_number_and_only_the_owners_words_are_kept() {
        let rules = [rule(RuleKind::Row, "Never vote +1 before the checksums are verified."), rule(RuleKind::Decision, "CI runs RAT.")];
        let answer = json!({ "drafts": [
            { "draft": 2, "goes_against": [] },
            { "draft": 1, "goes_against": [
                { "rule": 1, "why": "It votes +1\nbut\u{200b} says the checksums were not compared.\u{0}" },
                { "rule": 1, "why": "again" },
                { "rule": 2, "why": "  " }
            ] }
        ] });
        let checks = read(&answer, &rules, 2, "Claude Code · haiku").expect("read");
        assert_eq!(checks[0].verdict, Verdict::Flagged);
        assert_eq!(checks[0].found.len(), 2, "a rule named twice is one finding");
        assert_eq!(checks[0].found[0].rule, rules[0]);
        assert_eq!(checks[0].found[0].why, "It votes +1 but says the checksums were not compared.");
        assert_eq!(checks[0].found[1].why, "No reason given.");
        assert!(checks[0].holds());
        assert_eq!(
            checks[0].held().as_deref(),
            Some("Held by the draft check: it may go against “Never vote +1 before the checksums are verified.”")
        );
        assert_eq!((checks[1].verdict, checks[1].rules, checks[1].holds(), checks[1].held()), (Verdict::Clear, 2, false, None));
        assert_eq!(checks[1].by, "Claude Code · haiku");
    }

    #[test]
    fn an_answer_that_is_not_about_every_draft_once_is_not_read() {
        let rules = [rule(RuleKind::Row, "A rule.")];
        let bad = [
            (json!({}), "no list of drafts"),
            (json!({ "drafts": [{ "goes_against": [] }] }), "no number"),
            (json!({ "drafts": [{ "draft": 0, "goes_against": [] }] }), "draft 0, which was not asked"),
            (json!({ "drafts": [{ "draft": 3, "goes_against": [] }] }), "draft 3, which was not asked"),
            (json!({ "drafts": [{ "draft": 1, "goes_against": [] }, { "draft": 1, "goes_against": [] }] }), "draft 1 twice"),
            (json!({ "drafts": [{ "draft": 1 }] }), "no list of rules"),
            (json!({ "drafts": [{ "draft": 1, "goes_against": [{ "why": "x" }] }] }), "without a number"),
            (json!({ "drafts": [{ "draft": 1, "goes_against": [{ "rule": 2, "why": "x" }] }] }), "rule 2, which was not given"),
            (json!({ "drafts": [{ "draft": 1, "goes_against": [{ "rule": 0, "why": "x" }] }] }), "rule 0, which was not given"),
            (json!({ "drafts": [{ "draft": 1, "goes_against": [] }] }), "nothing about draft 2"),
        ];
        for (answer, why) in bad {
            let e = read(&answer, &rules, 2, "x").expect_err("unreadable");
            assert!(e.contains(why), "{e} / {why}");
        }
    }

    #[test]
    fn a_check_that_could_not_be_done_holds_and_says_why_in_one_line() {
        let c = DraftCheck::failed(3, "Codex", "timed out\nafter 2 minutes");
        assert!(c.holds());
        assert_eq!(c.error.as_deref(), Some("timed out after 2 minutes"));
        assert_eq!(
            c.held().as_deref(),
            Some("Held: the draft check could not be done (timed out after 2 minutes), so it does not go unchecked")
        );
        let none = DraftCheck { error: None, ..c };
        assert!(none.held().is_some_and(|h| h.contains("(no answer)")));
        let long = one_line(&"word ".repeat(100), 20);
        assert_eq!(long.chars().count(), 20);
        assert!(long.ends_with('…'));
        assert!(schema()["properties"]["drafts"].is_object());
        let back: DraftCheck = serde_json::from_value(
            serde_json::to_value(
                read(
                    &json!({ "drafts": [{ "draft": 1, "goes_against": [{ "rule": 1, "why": "w" }] }] }),
                    &[rule(RuleKind::Decision, "d")],
                    1,
                    "x",
                )
                .expect("read")[0]
                    .clone(),
            )
            .expect("json"),
        )
        .expect("back");
        assert_eq!(back.found[0].rule.kind, RuleKind::Decision);
    }
}

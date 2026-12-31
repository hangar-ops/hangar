//! The decision table: rules the owner keeps for one automation, made from their own decisions (a precedent they
//! chose to make a rule) or written by hand, in the automation's own file:
//!
//! ```yaml
//! decision_table:
//!   - about: [vote, lumen]       # every word must be in the case: its title, inputs, event or case
//!     action: list-reply         # only drafts of this action (hold, never); left out: any draft
//!     outcome: hold              # hold | never | tell
//!     words: "Never vote +1 before the checksums are verified against the KEYS file."
//!     from: "signal:01a2…"       # the decision it came from, if any
//! ```
//!
//! A row only ever restricts what the automation does: `hold` keeps a draft that could go on its own waiting for the
//! owner, `never` keeps a draft from being proposed at all, `tell` gives the run the owner's words as a rule it must
//! follow. Nothing here can send, widen a grant or loosen a policy. When rows disagree about a draft, `never` wins,
//! then `hold`. Matching is plain and explainable: the same distinctive words precedents use
//! ([`crate::precedent::words`]), all of a row's words in the case.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// The key in `automation.yaml`.
pub const KEY: &str = "decision_table";
/// The most rows one automation keeps: a table, not a second runbook.
pub const MAX_ROWS: usize = 50;
/// The most words one row may name.
pub const MAX_ABOUT: usize = 8;
/// The longest owner's words of a row, in characters.
pub const MAX_WORDS: usize = 300;

crate::str_enum! {
    /// What a row does, strictest first.
    pub enum Outcome {
        /// A draft like this is never proposed: the run's draft is refused.
        Never => "never",
        /// A draft like this waits for the owner, even when its action could go on its own.
        Hold => "hold",
        /// The run is told the owner's words as a rule it must follow.
        Tell => "tell",
    }
}

/// One row of the table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    /// The words a case must have, every one of them.
    pub about: Vec<String>,
    /// Only drafts of this action (`hold`, `never`); `None` is any draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    pub outcome: Outcome,
    /// The owner's words: what a held or refused draft says, and what the run is told.
    pub words: String,
    /// The decision it was made from (`signal:<id>`, `run:<id>`, `case:<id>`), when it was made from one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

/// The one word Hangar matches `w` as (folded, see [`crate::precedent::fold`]), or `None` when `w` is no single word.
fn folded(w: &str) -> Option<String> {
    let mut found = crate::precedent::words(w).into_iter();
    match (found.next(), found.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    }
}

impl Row {
    /// What is wrong with the row, in the owner's terms.
    pub fn validate(&self) -> Vec<String> {
        let mut p = Vec::new();
        if self.about.is_empty() {
            p.push("`about` names no word: a row for every case is a guideline (tell) or a permission (hold, never)".into());
        }
        if self.about.len() > MAX_ABOUT {
            p.push(format!("`about` names {} words, at most {MAX_ABOUT}", self.about.len()));
        }
        for w in &self.about {
            if folded(w).is_none() {
                p.push(format!(
                    "`about`: `{w}` is not a word Hangar matches (lowercase letters and digits, three or more, not a common word)"
                ));
            }
        }
        let words = self.words.trim();
        if words.is_empty() {
            p.push("`words` is empty".into());
        }
        if words.chars().count() > MAX_WORDS {
            p.push(format!("`words` is longer than {MAX_WORDS} characters"));
        }
        if words.contains('\n') || words.contains('\r') {
            p.push("`words` is more than one line".into());
        } else if words.chars().any(|c| c.is_control() || c == '\u{fffe}' || c == '\u{ffff}') {
            p.push("`words` holds a control character".into());
        }
        if crate::kindex::strip_hidden(words) != words {
            p.push("`words` holds invisible characters".into());
        }
        if let Some(a) = &self.action
            && let Err(e) = crate::slug::validate(a)
        {
            p.push(format!("`action`: {e}"));
        }
        if let Some(f) = &self.from {
            let ok = f.split_once(':').is_some_and(|(k, id)| {
                ["signal", "run", "case"].contains(&k)
                    && !id.is_empty()
                    && id.len() <= 64
                    && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            });
            if !ok {
                p.push("`from` names no decision (`signal:<id>`, `run:<id>` or `case:<id>`)".into());
            }
        }
        if self.outcome == Outcome::Tell && self.action.is_some() {
            p.push("`action` is for hold and never: tell applies to the whole run".into());
        }
        p
    }

    /// Whether the row applies to a case whose distinctive words are `case`.
    pub fn applies(&self, case: &BTreeSet<String>) -> bool {
        // Both sides are folded: a word written with a Cyrillic letter, a ligature or a full-width one matches the
        // case's folded words, and a row written before folding existed keeps applying.
        !self.about.is_empty() && self.about.iter().all(|w| folded(w).is_some_and(|f| case.contains(&f)))
    }

    /// Whether the row decides drafts of `action`.
    fn covers(&self, action: &str) -> bool {
        self.outcome != Outcome::Tell && self.action.as_deref().is_none_or(|a| a == action)
    }
}

/// The problems of a whole table, each naming its row.
pub fn validate(rows: &[Row]) -> Vec<String> {
    let mut p = Vec::new();
    if rows.len() > MAX_ROWS {
        p.push(format!("{KEY}: {} rows, at most {MAX_ROWS}", rows.len()));
    }
    for (i, r) in rows.iter().enumerate() {
        p.extend(r.validate().into_iter().map(|m| format!("{KEY} row {}: {m}", i + 1)));
    }
    p
}

/// The rows that apply to a case described by `situation` (its title, inputs, event title and case title), in
/// table order.
pub fn applying(rows: &[Row], situation: &str) -> Vec<Row> {
    let case = crate::precedent::words(situation);
    rows.iter().filter(|r| r.applies(&case)).cloned().collect()
}

/// The row that decides a draft of `action`, among rows that apply to its case: the first `never`, else the first
/// `hold`; `None` when no row speaks for it.
pub fn for_draft<'a>(applying: &'a [Row], action: &str) -> Option<&'a Row> {
    let of = |o: Outcome| applying.iter().find(|r| r.outcome == o && r.covers(action));
    of(Outcome::Never).or_else(|| of(Outcome::Hold))
}

/// The table as a file holds it now (only this key is read; an unreadable file has none).
pub fn rows_in(src: &str) -> Vec<Row> {
    read_rows(src).unwrap_or_default()
}

/// The table as a file holds it, or why the file cannot be read for it.
fn read_rows(src: &str) -> Result<Vec<Row>, String> {
    #[derive(Deserialize)]
    struct Only {
        #[serde(default)]
        decision_table: Vec<Row>,
    }
    crate::yaml::from_str_guarded::<Only>(src)
        .map(|o| o.decision_table)
        .map_err(|e| format!("the file does not read as it should ({e}): fix it first, then change the table"))
}

/// A row as Hangar writes it: an item two spaces in, its keys four.
fn row_lines(row: &Row) -> Vec<String> {
    let quote = |s: &str| serde_json::to_string(s).unwrap_or_default();
    let mut out = vec![format!("  - about: [{}]", row.about.join(", "))];
    if let Some(a) = &row.action {
        out.push(format!("    action: {a}"));
    }
    out.push(format!("    outcome: {}", row.outcome.as_str()));
    out.push(format!("    words: {}", quote(row.words.trim())));
    if let Some(f) = &row.from {
        out.push(format!("    from: {}", quote(f)));
    }
    out
}

/// `src` with every row's `from:` taken out, the rest of the file as it was; `src` itself when no row has one. The `from`
/// ids name decisions in the home that made the table: they mean nothing to another home, and an id a bundle carries
/// would pass as one of the owner's own (#108). Refused when the table is written in a way Hangar does not edit, or
/// the file would not read back as the same rows without their `from`.
pub fn without_from(src: &str) -> Result<String, String> {
    let rows = read_rows(src)?;
    if rows.iter().all(|r| r.from.is_none()) {
        return Ok(src.to_string());
    }
    let (lf, shape) = crate::endings::split(src).map_err(|m| format!("the file {m}"))?;
    let rows: Vec<Row> = rows.into_iter().map(|r| Row { from: None, ..r }).collect();
    let text = std::iter::once(format!("{KEY}:")).chain(rows.iter().flat_map(row_lines)).collect::<Vec<_>>().join("\n");
    let out = crate::tag_edit::set_top_entry(&lf, KEY, Some(&text), &[]);
    let out = read_back(out, &rows, "written without their `from`", "take the `from` out of")?;
    crate::endings::restore(&out, shape)
}

/// Add `row` at the end of the table (the key itself, at the end of the file, when there is none yet). Refused when
/// the table is not written as a block list two spaces in, which Hangar does not edit, or the file would not read the
/// row back exactly.
pub fn add_row(src: &str, row: &Row) -> Result<String, String> {
    let row = &Row { words: row.words.trim().to_string(), ..row.clone() };
    let mut want = read_rows(src)?;
    if want.len() >= MAX_ROWS {
        return Err(format!("the table has {MAX_ROWS} rows already, the most it keeps"));
    }
    let mut lines: Vec<String> = src.lines().map(String::from).collect();
    let new = row_lines(row);
    let out = match crate::autopilot::block(&lines, KEY) {
        None => {
            let text = std::iter::once(format!("{KEY}:")).chain(new).collect::<Vec<_>>().join("\n");
            crate::tag_edit::set_top_entry(src, KEY, Some(&text), &[])
        }
        Some((start, end)) => {
            if !lines[start][KEY.len() + 1..].split(" #").next().unwrap_or_default().trim().is_empty() {
                return Err(format!("`{KEY}:` is not written in block form, which Hangar does not edit: add the row by hand"));
            }
            if let Some(why) = list_problem(&lines, start, end) {
                return Err(why);
            }
            lines.splice(end..end, new);
            crate::autopilot::join(&lines, src.ends_with('\n'))
        }
    };
    want.push(row.clone());
    read_back(out, &want, "added", "add it to")
}

/// `out` when it reads, and reads back as exactly `want`; otherwise the edit is refused and left to the owner.
fn read_back(out: String, want: &[Row], done: &str, by_hand: &str) -> Result<String, String> {
    if read_rows(&out).as_deref() != Ok(want) {
        return Err(format!("the row could not be {done} without changing another one: {by_hand} `{KEY}:` by hand"));
    }
    Ok(out)
}

/// Remove row `index` (0-based), which must still be `expect`, and the key itself when nothing is left in it.
pub fn remove_row(src: &str, index: usize, expect: &Row) -> Result<String, String> {
    let mut lines: Vec<String> = src.lines().map(String::from).collect();
    let (start, end) = crate::autopilot::block(&lines, KEY).ok_or_else(|| format!("there is no `{KEY}:`"))?;
    if let Some(why) = list_problem(&lines, start, end) {
        return Err(why);
    }
    let mut rows = read_rows(src)?;
    if rows.get(index) != Some(expect) {
        return Err("that row is not in the table as it was shown: look at the table again".into());
    }
    let items: Vec<usize> = (start + 1..end).filter(|&i| lines[i].starts_with("  - ")).collect();
    let at = *items.get(index).ok_or("that row is not in the table as it was shown: look at the table again")?;
    let mut stop = at + 1;
    while stop < end && (lines[stop].starts_with("    ") || lines[stop].trim().is_empty()) {
        stop += 1;
    }
    lines.drain(at..stop);
    rows.remove(index);
    let text = crate::autopilot::join(&lines, src.ends_with('\n'));
    let out = if rows.is_empty() { crate::tag_edit::set_top_entry(&text, KEY, None, &[]) } else { text };
    read_back(out, &rows, "removed", "remove it from")
}

/// Why the list at `start..end` cannot be edited: an item that does not start `  - ` two spaces in (a flow list, a
/// deeper indent, a tab), where Hangar writes and looks for rows.
fn list_problem(lines: &[String], start: usize, end: usize) -> Option<String> {
    let mut body = lines[start + 1..end].iter().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).peekable();
    let first_is_row = body.peek().is_none_or(|l| l.starts_with("  - "));
    (!first_is_row || body.any(|l| !(l.starts_with("  - ") || l.starts_with("    ")) || l.contains('\t')))
        .then(|| format!("`{KEY}:` is written in a way Hangar does not edit (rows start `  - `, two spaces in): edit it by hand"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(outcome: Outcome, about: &[&str], action: Option<&str>, words: &str) -> Row {
        Row {
            about: about.iter().map(|w| (*w).to_string()).collect(),
            action: action.map(String::from),
            outcome,
            words: words.into(),
            from: None,
        }
    }

    #[test]
    fn a_row_applies_when_every_word_is_in_the_case_and_never_beats_hold() {
        let rows = vec![
            row(Outcome::Tell, &["tarball"], None, "Count the files."),
            row(Outcome::Hold, &["vote", "lumen"], Some("list-reply"), "Verify the checksums first."),
            row(Outcome::Never, &["lumen", "licence"], None, "RAT runs in CI already."),
        ];
        let case = "[VOTE] Release Lumen 3.2.0rc1\nThe source tarball and its signatures";
        let these = applying(&rows, case);
        assert_eq!(these.iter().map(|r| r.outcome).collect::<Vec<_>>(), [Outcome::Tell, Outcome::Hold], "licence is not in it");
        assert_eq!(for_draft(&these, "list-reply").map(|r| r.outcome), Some(Outcome::Hold));
        assert_eq!(for_draft(&these, "review-comment"), None, "the hold names another action; tell decides no draft");
        let with_licence = applying(&rows, &format!("{case}\nlicence headers"));
        assert_eq!(for_draft(&with_licence, "list-reply").map(|r| r.outcome), Some(Outcome::Never), "never wins");
    }

    #[test]
    fn a_row_says_what_is_wrong_with_it() {
        let bad = |r: Row| r.validate().join("; ");
        assert!(bad(row(Outcome::Hold, &[], None, "x y z")).contains("names no word"));
        assert!(bad(row(Outcome::Hold, &["two words"], None, "x")).contains("not a word Hangar matches"));
        assert!(row(Outcome::Hold, &["Vote"], None, "x").validate().is_empty(), "written in capitals, it is matched folded");
        assert!(bad(row(Outcome::Hold, &["the"], None, "x")).contains("not a word Hangar matches"));
        assert!(bad(row(Outcome::Hold, &["vote"], None, "")).contains("`words` is empty"));
        assert!(bad(row(Outcome::Hold, &["vote"], None, "one\ntwo")).contains("more than one line"));
        assert!(bad(row(Outcome::Hold, &["vote"], None, "hidden\u{200b} text")).contains("invisible"));
        assert!(bad(row(Outcome::Tell, &["vote"], Some("list-reply"), "x")).contains("tell applies to the whole run"));
        assert!(bad(row(Outcome::Hold, &["vote"], None, &"x".repeat(MAX_WORDS + 1))).contains("longer than"));
        let nine = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india"];
        assert!(bad(row(Outcome::Hold, &nine, None, "x")).contains("at most 8"));
        assert!(bad(row(Outcome::Hold, &["vote"], Some("Not An Action!"), "x")).contains("`action`"));
        assert!(row(Outcome::Hold, &["vote", "0rc1"], Some("list-reply"), "Fine.").validate().is_empty());
        let many: Vec<Row> = (0..=MAX_ROWS).map(|_| row(Outcome::Tell, &["vote"], None, "x")).collect();
        assert!(validate(&many).iter().any(|p| p.contains("at most")));
    }

    #[test]
    fn rows_are_added_and_removed_in_place_and_read_back_exactly() {
        let src = "name: Vote\n# my own comment\npermissions: { default: approve }\n";
        let hold =
            Row { from: Some("signal:1".into()), ..row(Outcome::Hold, &["vote", "lumen"], Some("list-reply"), "Say \"why\": it's #1.") };
        let one = add_row(src, &hold).expect("added");
        assert!(one.starts_with(src), "the rest of the file is untouched: {one}");
        assert_eq!(rows_in(&one), std::slice::from_ref(&hold));
        let tell = row(Outcome::Tell, &["tarball"], None, "Count the files.");
        let two = add_row(&one, &tell).expect("added");
        assert_eq!(rows_in(&two), [hold.clone(), tell.clone()]);
        // Removing checks the row is still the one shown.
        assert!(remove_row(&two, 0, &tell).is_err());
        let back = remove_row(&two, 0, &hold).expect("removed");
        assert_eq!(rows_in(&back), std::slice::from_ref(&tell));
        let none = remove_row(&back, 0, &tell).expect("removed");
        assert_eq!(none, src, "the key goes with its last row");
    }

    /// A row written with look-alike letters (before words were folded) still loads and still holds.
    #[test]
    fn a_row_word_written_with_look_alike_letters_still_validates_and_applies() {
        for w in ["россия", "ｌｕｍｅｎ", "ﬁnance", "ΣΟΦΟΣ"] {
            let r = row(Outcome::Hold, &[w], None, "Wait.");
            assert!(r.validate().is_empty(), "{w}: {:?}", r.validate());
        }
        let ru = vec![row(Outcome::Hold, &["россия"], None, "Wait.")];
        assert_eq!(applying(&ru, "Релиз россия 1.0").len(), 1);
        assert_eq!(applying(&ru, "Release poccия").len(), 1, "a Latin spelling of the same letters");
        let full = vec![row(Outcome::Hold, &["ｌｕｍｅｎ"], None, "Wait.")];
        assert_eq!(applying(&full, "[VOTE] Release Lumen 3.2").len(), 1);
        let sigma = vec![row(Outcome::Never, &["ΟΔΥΣΣΕΥΣ"], None, "No.")];
        assert_eq!(applying(&sigma, "Οδυσσευς here").len(), 1, "a final sigma folds like the whole word");
        let written = vec![row(Outcome::Hold, &["οδυσσευσ"], None, "Wait.")];
        assert_eq!(applying(&written, "ΟΔΥΣΣΕΥΣ here").len(), 1, "a row written with a plain sigma matches the all-caps title");
    }

    #[test]
    fn removing_the_last_row_keeps_the_owners_comments() {
        let src = "name: A\ndecision_table:  # my rules\n  # why these rules exist\n  - about: [vote]\n    outcome: hold\n    words: one\nlifecycle: single\n";
        let r = rows_in(src)[0].clone();
        let out = remove_row(src, 0, &r).expect("removed");
        assert_eq!(out, "name: A\n# my rules\n# why these rules exist\nlifecycle: single\n");
        let off = crate::tag_edit::set_top_entry("name: A\ndraft_check: true # keep\n", "draft_check", None, &[]);
        assert_eq!(off, "name: A\n# keep\n");
    }

    /// DM-F04: a `#` in a quoted value is no comment, and the lines of a block scalar are text.
    #[test]
    fn only_real_comments_are_kept_when_an_entry_goes() {
        use crate::tag_edit::set_top_entry;
        let quoted = "name: A\nnote: \"a # b\"\nlifecycle: single\n";
        assert_eq!(set_top_entry(quoted, "note", None, &[]), "name: A\nlifecycle: single\n", "a # inside quotes is the value's");
        let block = "name: A\nnote: |\n  # not a comment\n  text\n# mine\nlifecycle: single\n";
        let out = set_top_entry(block, "note", None, &[]);
        assert!(!out.contains("not a comment") && out.contains("lifecycle: single"), "{out}");
        let kept = "name: A\nnote: x  # keep me\n  # and me\nlifecycle: single\n";
        assert_eq!(set_top_entry(kept, "note", None, &[]), "name: A\n# keep me\n# and me\nlifecycle: single\n");
        // Escaped quotes do not end a quoted value, so a # after them is still inside it; a trailing `|` in a plain
        // value is not a block indicator, so the comment lines after it are comments.
        let esc = "name: A\nnote: \"say \\\" # b\" # real\nother: 'it''s # x'\n";
        assert_eq!(set_top_entry(esc, "note", None, &[]), "name: A\n# real\nother: 'it''s # x'\n");
        let sq = "name: A\nnote: 'it''s # x' # real\nlifecycle: single\n";
        assert_eq!(set_top_entry(sq, "note", None, &[]), "name: A\n# real\nlifecycle: single\n");
        let pipe = "name: A\nnote: a |\n  # a comment\nlifecycle: single\n";
        assert!(set_top_entry(pipe, "note", None, &[]).contains("# a comment"));
    }

    #[test]
    fn comments_other_keys_spaces_and_the_cap_are_handled() {
        let src = "name: A\ndecision_table:\n  # mine\n  - about: [vote]\n    outcome: tell\n    words: one\n\n  - about: [lumen]\n    outcome: tell\n    words: two\nlifecycle: single\n";
        let spaced = row(Outcome::Tell, &["tarball"], None, "  Count the files.  ");
        let out = add_row(src, &spaced).expect("added");
        assert!(out.contains("# mine") && out.ends_with("lifecycle: single\n"), "{out}");
        assert_eq!(rows_in(&out).last().map(|r| r.words.as_str()), Some("Count the files."), "written trimmed");
        let back = remove_row(&out, 0, &rows_in(&out)[0]).expect("removed");
        assert_eq!(rows_in(&back).iter().map(|r| r.words.as_str()).collect::<Vec<_>>(), ["two", "Count the files."]);
        assert!(back.contains("lifecycle: single"));
        let full: String = (0..MAX_ROWS).map(|_| "  - about: [vote]\n    outcome: tell\n    words: x\n").collect();
        assert!(add_row(&format!("name: A\ndecision_table:\n{full}"), &spaced).expect_err("full").contains("the most it keeps"));
        assert!(add_row("name: [\n", &spaced).expect_err("unreadable").contains("does not read"));
        // Words YAML reads otherwise than they were written (a next-line control character) are never written; a row
        // that passes `validate` never has them.
        let nel = row(Outcome::Tell, &["vote"], None, "one\u{85}two");
        assert!(add_row(src, &nel).expect_err("not as written").contains("by hand"));
        assert!(nel.validate().join(";").contains("control character"));
        // A table written flush left is the owner's to edit.
        let flush = "name: A\ndecision_table:\n- about: [vote]\n  outcome: tell\n  words: x\n";
        assert!(remove_row(flush, 0, &rows_in(flush)[0]).expect_err("flush left").contains("does not edit"));
        let bad_from = Row { from: Some("javascript:x".into()), ..row(Outcome::Tell, &["vote"], None, "x") };
        assert!(bad_from.validate().join(";").contains("names no decision"));
    }

    #[test]
    fn a_table_written_another_way_is_left_to_the_owner() {
        let r = row(Outcome::Tell, &["tarball"], None, "Count the files.");
        assert!(add_row("name: A\ndecision_table: []\n", &r).expect_err("refused").contains("block form"));
        let deep = "name: A\ndecision_table:\n    - about: [vote]\n      outcome: tell\n      words: x\n";
        assert!(add_row(deep, &r).expect_err("refused").contains("does not edit"));
    }
}

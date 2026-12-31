//! The pure side of fixing a definition that does not load (#14 slice 16):
//! which kind a file is, whether a text of it loads, a problem's stable key,
//! the window of lines a model may see and change, and whether a change is
//! plain wording or can change what an automation does or may do.
//!
//! The deterministic fixes themselves are in [`crate::yaml_fix`].

use crate::layout;
use crate::registry::Problem;
use crate::spec::action::ActionsFile;
use crate::spec::connector::ConnectorsFile;
use crate::spec::doc::Scope;
use crate::spec::{AutomationSpec, Doc, DocKind, KnowledgeSpec, Settings};
use crate::yaml;

/// The kinds of definition file, from a path relative to the home.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Settings,
    Connectors,
    Actions,
    Profile,
    Automation,
    Knowledge,
    Skill,
    Guideline,
}

impl FileKind {
    /// The kind of `rel` (a path relative to the home, `/`-separated), or
    /// `None` for anything that is not a definition file.
    pub fn of(rel: &str) -> Option<FileKind> {
        let parts: Vec<&str> = rel.split('/').collect();
        let md = |p: &str| p.len() > 3 && p.ends_with(".md");
        match parts.as_slice() {
            [layout::SETTINGS_FILE] => Some(FileKind::Settings),
            [layout::CONNECTORS_FILE] => Some(FileKind::Connectors),
            [layout::ACTIONS_FILE] => Some(FileKind::Actions),
            [crate::profile::PROFILE_FILE] => Some(FileKind::Profile),
            [layout::AUTOMATIONS_DIR, _, layout::AUTOMATION_FILE] => Some(FileKind::Automation),
            [layout::KNOWLEDGE_DIR, _, layout::KNOWLEDGE_FILE] => Some(FileKind::Knowledge),
            [layout::SKILLS_DIR, _, layout::SKILL_FILE] | [layout::AUTOMATIONS_DIR, _, layout::SKILLS_DIR, _, layout::SKILL_FILE] => {
                Some(FileKind::Skill)
            }
            [layout::GUIDELINES_DIR, g] | [layout::AUTOMATIONS_DIR, _, layout::GUIDELINES_DIR, g] if md(g) => Some(FileKind::Guideline),
            _ => None,
        }
    }

    /// The heading of this kind's section in the definitions reference.
    pub fn heading(self) -> &'static str {
        match self {
            FileKind::Settings => "hangar.yaml",
            FileKind::Connectors => "connectors.yaml",
            FileKind::Actions => "actions.yaml",
            FileKind::Profile => "profile.yaml",
            FileKind::Automation => "automation.yaml",
            FileKind::Knowledge => "knowledge.yaml",
            FileKind::Skill | FileKind::Guideline => "Skills and guidelines",
        }
    }

    /// Whether a model may be shown lines of this file. Never the profile
    /// (personal values) or `hangar.yaml` (when it does not load, the home
    /// falls back to defaults with no budget caps).
    pub fn may_ask(self) -> bool {
        !matches!(self, FileKind::Profile | FileKind::Settings)
    }
}

/// The first problem `text` would have as the file `rel`, checked the way the
/// loader checks it (its real type and its `validate()`), without other files:
/// links to skills or packs are not checked. `None` when it loads.
pub fn syntax_problem(kind: FileKind, text: &str) -> Option<String> {
    syntax_problem_by(kind, text, false)
}

/// [`syntax_problem`] for a text from outside the home (a bundle, a whole automation an AI tool wrote): its YAML is
/// read under the strict alias budget, never the owner's looser one.
pub fn syntax_problem_strict(kind: FileKind, text: &str) -> Option<String> {
    syntax_problem_by(kind, text, true)
}

fn syntax_problem_by(kind: FileKind, text: &str, strict: bool) -> Option<String> {
    fn parse<T: serde::de::DeserializeOwned>(text: &str, strict: bool) -> Result<T, yaml::Error> {
        if strict { yaml::from_str_guarded(text) } else { yaml::from_str_owner(text) }
    }
    fn first(v: Vec<String>) -> Option<String> {
        v.into_iter().next()
    }
    let hint = |e: yaml::Error| crate::registry::yaml_hint(&e.to_string(), text);
    match kind {
        FileKind::Settings => match parse::<Option<Settings>>(text, strict) {
            Ok(s) => first(s.unwrap_or_default().validate()),
            Err(e) => Some(hint(e)),
        },
        FileKind::Connectors => match parse::<Option<ConnectorsFile>>(text, strict) {
            Ok(m) => m
                .into_iter()
                .flatten()
                .find_map(|(id, c)| crate::slug::validate(&id).err().or_else(|| first(c.validate())).map(|e| format!("{id}: {e}"))),
            Err(e) => Some(hint(e)),
        },
        FileKind::Actions => match parse::<Option<ActionsFile>>(text, strict) {
            Ok(m) => m
                .into_iter()
                .flatten()
                .find_map(|(id, a)| crate::slug::validate(&id).err().or_else(|| first(a.validate())).map(|e| format!("{id}: {e}"))),
            Err(e) => Some(hint(e)),
        },
        FileKind::Profile => first(crate::profile::Profile::parse(text).1),
        FileKind::Automation => match parse::<AutomationSpec>(text, strict) {
            Ok(s) => first(s.validate()),
            Err(e) => Some(hint(e)),
        },
        FileKind::Knowledge => match parse::<KnowledgeSpec>(text, strict) {
            Ok(s) => first(s.validate()),
            Err(e) => Some(hint(e)),
        },
        FileKind::Skill | FileKind::Guideline => {
            let dk = if kind == FileKind::Skill { DocKind::Skill } else { DocKind::Guideline };
            Doc::parse("x", dk, Scope::Global, std::path::PathBuf::new(), text).err()
        }
    }
}

/// A problem's key: the file, kind and id, and the message without its
/// numbers, so the same mistake keeps its key when lines move above it.
pub fn problem_key(p: &Problem) -> String {
    let msg: String = p.message.chars().filter(|c| !c.is_ascii_digit()).collect();
    format!("{}|{}|{}|{}", p.file, p.kind.unwrap_or_default(), p.id.as_deref().unwrap_or_default(), msg)
}

/// At most this many lines go to a model.
pub const MAX_WINDOW: usize = 20;

/// The 1-based, inclusive range of lines a model may see and replace: every
/// line the message names, ±3, merged; `None` when the message names no line
/// or the range would be longer than [`MAX_WINDOW`].
pub fn window(message: &str, line_count: usize) -> Option<(usize, usize)> {
    let named = crate::yaml_fix::lines_named(message);
    let lo = named.iter().min()?.saturating_sub(3).max(1);
    let hi = (named.iter().max()? + 3).min(line_count.max(1));
    (lo <= hi && hi - lo < MAX_WINDOW).then_some((lo, hi))
}

/// Whether `text` has line endings a fix cannot keep (#24): CRLF and bare LF
/// both, or a carriage return that ends no line. A fix would have to pick
/// one form for every line, so none is offered.
pub fn mixed_endings(text: &str) -> bool {
    crate::endings::split(text).is_err()
}

/// The file's lines, without line endings.
pub fn lines(text: &str) -> Vec<&str> {
    let mut v: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    if text.ends_with('\n') {
        v.pop();
    }
    v
}

/// `text` with lines `lo..=hi` (1-based) replaced by `with`, keeping the
/// file's line ending and its final newline.
pub fn splice(text: &str, lo: usize, hi: usize, with: &[String]) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let old = lines(text);
    let mut out: Vec<&str> = old[..lo.saturating_sub(1).min(old.len())].to_vec();
    out.extend(with.iter().map(String::as_str));
    out.extend_from_slice(&old[hi.min(old.len())..]);
    let mut s = out.join(nl);
    if text.ends_with('\n') {
        s.push_str(nl);
    }
    s
}

/// A character a fix may never add: control characters (tabs included), and
/// the invisible ones (line and paragraph separators, BOM, zero-width, bidi).
pub fn bad_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{0085}' | '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// The longest run of spaces, tabs or other blank characters inside a line of added text, and the deepest indent.
const MAX_GAP: usize = 8;
const MAX_INDENT: usize = 40;
/// The most blank lines in a row added text may hold.
const MAX_BLANKS: usize = 3;

/// The most consecutive blank (or blank-looking) lines in `text`.
fn blank_run(text: &str) -> usize {
    let (mut best, mut run) = (0, 0);
    for l in text.lines() {
        run = if l.trim().is_empty() { run + 1 } else { 0 };
        best = best.max(run);
    }
    best
}

/// Whether text a model wrote is padded with blank space (a long run inside a line, an indent far deeper than any
/// definition needs, a block of blank lines), so that what follows would sit past the edge of the diff the owner
/// reviews. What `old` already holds is not the model's padding: a line or a run it keeps is fine.
pub fn padded(new: &str, old: &str) -> bool {
    let known: std::collections::BTreeSet<&str> = old.lines().collect();
    let line = |l: &str| {
        let body = l.trim_start();
        if body.is_empty() {
            return false;
        }
        let (mut run, mut longest) = (0, 0);
        for c in body.chars() {
            run = if c.is_whitespace() { run + 1 } else { 0 };
            longest = longest.max(run);
        }
        l.chars().count() - body.chars().count() > MAX_INDENT || longest > MAX_GAP
    };
    new.lines().any(|l| !known.contains(l) && line(l)) || (blank_run(new) > MAX_BLANKS && blank_run(new) > blank_run(old))
}

/// `indent [- ]…key:` → the column of the key and the key.
fn key_of(l: &str) -> Option<(usize, String)> {
    let mut at = l.len() - l.trim_start_matches(' ').len();
    while l[at..].starts_with("- ") {
        at += 2;
    }
    let rest = &l[at..];
    let end = rest.find(':')?;
    let key = &rest[..end];
    let ok = !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    let after = &rest[end + 1..];
    (ok && (after.is_empty() || after.starts_with(' '))).then(|| (at, key.to_string()))
}

/// The chain of keys line `idx` (0-based) sits under, outermost first, read
/// from indentation: a key line names its own key; any other line (a block
/// value, a list entry, a flow continuation, a blank line) belongs to the
/// nearest key above it that is less indented.
pub fn path_at(lines: &[&str], idx: usize) -> Vec<String> {
    let mut path = Vec::new();
    let Some(line) = lines.get(idx) else { return path };
    let mut limit = match key_of(line) {
        Some((at, key)) => {
            path.push(key);
            at
        }
        None if line.trim().is_empty() => usize::MAX,
        None => line.len() - line.trim_start_matches(' ').len(),
    };
    for l in lines[..idx].iter().rev() {
        if limit == 0 {
            break;
        }
        if let Some((at, key)) = key_of(l).filter(|(at, _)| *at < limit) {
            path.push(key);
            limit = at;
        }
    }
    path.reverse();
    path
}

/// Whether line `idx` of a file of `kind` holds only wording: a name, a
/// description, tags, or a step's title or instructions; for a skill or a
/// guideline, its body or those front-matter fields. Everything else can
/// change what an automation does or may do.
pub fn plain_line(kind: FileKind, lines: &[&str], idx: usize) -> bool {
    let wording = |p: &[String]| {
        let p: Vec<&str> = p.iter().map(String::as_str).collect();
        match kind {
            // A step's wording, also as a broken indent reads it (a step's
            // `instructions` under its `title`).
            FileKind::Automation => {
                matches!(p.as_slice(), ["name"] | ["description"] | ["tags"])
                    || (p.len() >= 2 && p[0] == "steps" && p[1..].iter().all(|k| matches!(*k, "title" | "instructions")))
            }
            FileKind::Knowledge | FileKind::Skill | FileKind::Guideline => matches!(p.as_slice(), ["name"] | ["description"] | ["tags"]),
            _ => false,
        }
    };
    if !matches!(kind, FileKind::Skill | FileKind::Guideline) {
        return wording(&path_at(lines, idx));
    }
    if lines.first().is_none_or(|l| l.trim_end() != "---") {
        return true;
    }
    match lines[1..].iter().position(|l| l.trim_end() == "---").map(|p| p + 1) {
        // The front matter's own fences are structure; past them is the body.
        Some(end) if idx > end => true,
        Some(end) if idx > 0 && idx < end => wording(&path_at(&lines[1..end], idx - 1)),
        _ => false,
    }
}

/// Whether replacing `old_lines` (1-based `lo..=hi` of `old`) with what is at
/// `lo..lo+new_len` in `new` keeps to plain wording on both sides.
pub fn plain_change(kind: FileKind, old: &str, new: &str, changed_old: &[usize], changed_new: &[usize]) -> bool {
    let (a, b) = (lines(old), lines(new));
    changed_old.iter().all(|&l| l >= 1 && plain_line(kind, &a, l - 1)) && changed_new.iter().all(|&l| l >= 1 && plain_line(kind, &b, l - 1))
}

/// The YAML anchors (`&a`), aliases (`*a`), tags (`!t`) and merge keys (`<<`) a YAML text uses, one entry per use:
/// outside quoted strings, comments and block scalars.
fn yaml_indirections(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut block: Option<usize> = None;
    for l in lines(text) {
        let indent = l.len() - l.trim_start_matches(' ').len();
        if let Some(base) = block {
            if l.trim().is_empty() || indent > base {
                continue;
            }
            block = None;
        }
        // Quoted strings and a trailing comment are text.
        let mut code = String::new();
        let mut quote: Option<char> = None;
        let mut prev = ' ';
        for c in l.chars() {
            match quote {
                Some(q) if c == q => quote = None,
                Some(_) => {}
                None if (c == '"' || c == '\'') && matches!(prev, ' ' | ':' | '[' | '{' | ',' | '-') => quote = Some(c),
                None if c == '#' && prev == ' ' => break,
                None => code.push(c),
            }
            prev = c;
        }
        let words: Vec<&str> = code.split([' ', ',', '[', ']', '{', '}']).filter(|w| !w.is_empty()).collect();
        for w in &words {
            let w = w.trim_start_matches('-');
            if (w.len() > 1 && w.starts_with(['&', '*', '!'])) || w.starts_with("<<") {
                out.push((*w).to_string());
            }
        }
        // A block scalar's content is text: its opener is a last word of `|` or `>` and indicators.
        if words.last().is_some_and(|t| t.starts_with(['|', '>']) && t[1..].chars().all(|c| c.is_ascii_digit() || c == '+' || c == '-')) {
            let dashes = code.trim_start().split(' ').take_while(|w| *w == "-").count();
            block = Some(indent + dashes * 2);
        }
    }
    out
}

/// The first anchor, alias, tag or merge key `new` uses more often than `old` (AI-F01): each is a way for a line that is
/// not in the diff to take on a meaning the model gave it elsewhere (`network: *n`), which no look at lines can judge.
fn added_indirection(old: &str, new: &str) -> Option<String> {
    let mut held: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for t in yaml_indirections(old) {
        *held.entry(t).or_default() += 1;
    }
    yaml_indirections(new).into_iter().find(|t| match held.get_mut(t) {
        Some(n) if *n > 0 => {
            *n -= 1;
            false
        }
        _ => true,
    })
}

/// The keys of a definition that are only wording, which a fix may change without a baseline.
const WORDING_KEYS: [&str; 3] = ["name", "description", "tags"];

/// The front matter of a skill or guideline as the loader splits it (`tag_edit::split_front`, after the BOM the loader
/// also ignores): `Ok(None)` without front matter, an error when it never closes.
fn front_of(text: &str) -> Result<Option<&str>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    crate::tag_edit::split_front(text).map(|f| f.map(|(front, _)| front))
}

/// `text` as a YAML value with its wording left out, to be compared with another version of the same file; `None`
/// when the gate cannot read it. A skill or guideline is its front matter (the body is wording); the files of ids
/// (connectors, actions) lose the wording of each entry, knowledge the wording at the top. `hangar.yaml` and
/// `profile.yaml` have none: their `name` and `description` keys are values.
fn without_wording(kind: FileKind, text: &str) -> Option<yaml::Value> {
    use yaml::Value;
    let strip = |m: &mut serde_norway::Mapping| WORDING_KEYS.iter().for_each(|k| drop(m.remove(*k)));
    let mut v: Value = match kind {
        FileKind::Skill | FileKind::Guideline => match front_of(text) {
            Ok(Some(front)) => yaml::from_str_owner(front).ok()?,
            Ok(None) => Value::Null,
            Err(_) => return None,
        },
        _ => yaml::from_str_owner(text).ok()?,
    };
    match (&mut v, kind) {
        (Value::Mapping(m), FileKind::Connectors | FileKind::Actions) => {
            m.iter_mut().filter_map(|(_, e)| e.as_mapping_mut()).for_each(strip);
        }
        (Value::Mapping(m), FileKind::Knowledge | FileKind::Skill | FileKind::Guideline) => strip(m),
        _ => {}
    }
    Some(if matches!(&v, Value::Mapping(m) if m.is_empty()) { Value::Null } else { v })
}

/// An automation that grants nothing: what a file that has never loaded is compared with.
fn empty_automation() -> Option<AutomationSpec> {
    yaml::from_str("name: empty\nsteps:\n  - { title: a, instructions: b }\n").ok()
}

/// Why a model's fix may not be offered (AI-F01), or `None`. Hangar judges the parsed result, never the lines the
/// model changed (a line diff is not a gate: a removed `never`, a moved line, an anchor, a closing quote that turns text
/// into structure all escape one).
///
/// - `old` is the file as it is (it does not load), `new` the model's version, `baseline` the last version of this file
///   that loaded (`Engine::last_loaded`: this session's, or the one kept under `state/` from an earlier one), if any.
/// - An automation's `new` spec is compared with the best "before" there is: `baseline`, else `old` when it parses
///   (it only failed `validate()`), else an automation that grants nothing, with the checks Change… uses on its own
///   edits: [`crate::change::by_hand_only`] (a program Hangar runs) and [`crate::change::widening`] (anything that is
///   not wording, removed restrictions included). The last version that loaded wins over `old`: `old` may already hold
///   what the owner never meant to grant. The refusal says which it compared with.
/// - Every other kind is compared the same way after leaving out wording (`name`, `description`, `tags`, a skill or
///   guideline's body): with the baseline, nothing else may differ; without one, nothing else may be there.
/// - A text the gate cannot read is refused when it loads (`syntax_problem`): it could hold what no comparison sees.
///   One that does not load is left to the loader, which refuses it, and to Apply, which puts it back.
/// - In YAML (and in a skill's front matter), a fix may not add an anchor, alias, tag or merge key.
pub fn model_fix_refusal(kind: FileKind, old: &str, baseline: Option<&str>, new: &str) -> Option<String> {
    let cannot_judge = || {
        syntax_problem(kind, new).is_none().then(|| {
            "it loads, but Hangar cannot read it well enough to compare it with the earlier version: make that change by hand".to_string()
        })
    };
    let markdown = matches!(kind, FileKind::Skill | FileKind::Guideline);
    let (old_yaml, new_yaml) = if markdown {
        (
            front_of(old).ok().flatten().unwrap_or_default(),
            match front_of(new) {
                Ok(f) => f.unwrap_or_default(),
                Err(_) => return cannot_judge(),
            },
        )
    } else {
        (old, new)
    };
    if let Some(t) = added_indirection(old_yaml, new_yaml) {
        return Some(format!(
            "it adds `{t}`, a YAML anchor, alias, tag or merge key, which can give a line a meaning from elsewhere: make that change by hand"
        ));
    }
    let by_hand = "make that change by hand, and Hangar compares later fixes with that version";
    if kind == FileKind::Automation {
        let parse = |t: &str| yaml::from_str_owner::<AutomationSpec>(t).ok();
        let Some(n) = parse(new) else { return cannot_judge() };
        let (b, from) = match baseline.and_then(parse) {
            Some(b) => (b, "than the last version that loaded"),
            None => match parse(old) {
                Some(o) => (o, "than the file as it is (it parses but is invalid, and no version of it loaded since Hangar started)"),
                None => match empty_automation() {
                    Some(e) => (
                        e,
                        "than an automation with no grants (this file has not loaded since Hangar started, so there is nothing else to compare with)",
                    ),
                    None => return Some("Hangar has nothing to compare it with: make that change by hand".into()),
                },
            },
        };
        if let Some(what) = crate::change::by_hand_only(&b, &n) {
            return Some(format!("it would add {what} {from}: {by_hand}"));
        }
        if let Some(w) = crate::change::widening(&b, &n).into_iter().next() {
            return Some(format!("it would also {} {from}: {by_hand}", w.words));
        }
        return None;
    }
    let Some(new_v) = without_wording(kind, new) else { return cannot_judge() };
    let base_v = baseline.and_then(|b| without_wording(kind, b)).unwrap_or(yaml::Value::Null);
    (new_v != base_v).then(|| {
        if baseline.is_some() {
            format!("it changes more than wording (name, description, tags, a skill's text) compared with the last version that loaded: {by_hand}")
        } else {
            format!("this file has not loaded since Hangar started, so a fix may change only wording (name, description, tags, a skill's text): {by_hand}")
        }
    })
}

#[cfg(test)]
mod tests;

use super::*;

#[test]
fn file_kinds_come_from_the_path() {
    for (rel, kind) in [
        ("hangar.yaml", Some(FileKind::Settings)),
        ("connectors.yaml", Some(FileKind::Connectors)),
        ("actions.yaml", Some(FileKind::Actions)),
        ("profile.yaml", Some(FileKind::Profile)),
        ("automations/a/automation.yaml", Some(FileKind::Automation)),
        ("knowledge/k/knowledge.yaml", Some(FileKind::Knowledge)),
        ("skills/s/SKILL.md", Some(FileKind::Skill)),
        ("automations/a/skills/s/SKILL.md", Some(FileKind::Skill)),
        ("guidelines/g.md", Some(FileKind::Guideline)),
        ("automations/a/guidelines/learned.md", Some(FileKind::Guideline)),
        ("automations/a", None),
        ("automations/a/evals/e.yaml", None),
        ("guidelines/.md", None),
        ("state/hangar.db", None),
    ] {
        assert_eq!(FileKind::of(rel), kind, "{rel}");
    }
    assert!(FileKind::Automation.may_ask() && !FileKind::Profile.may_ask() && !FileKind::Settings.may_ask());
    for k in [
        FileKind::Settings,
        FileKind::Connectors,
        FileKind::Actions,
        FileKind::Profile,
        FileKind::Automation,
        FileKind::Knowledge,
        FileKind::Skill,
        FileKind::Guideline,
    ] {
        assert!(crate::reference::section(k.heading()).is_some(), "{k:?} has a section in the reference");
    }
}

#[test]
fn every_kind_is_checked_with_its_own_type_and_validation() {
    let ok = [
        (FileKind::Settings, "default_agent: claude\n"),
        (FileKind::Connectors, "github:\n  name: GitHub\n  levels:\n    read: [\"Bash(gh pr view *)\"]\n"),
        (FileKind::Actions, "note:\n  name: Note\n  type: command\n  command: [cat]\n  stdin: body\n"),
        (FileKind::Profile, "name: Sam\n"),
        (FileKind::Automation, "name: A\ntrigger: { type: manual }\nsteps:\n  - title: T\n    instructions: I\n"),
        (FileKind::Knowledge, "name: K\nsources:\n  - { type: dir, path: /tmp/k }\n"),
        (FileKind::Skill, "---\nname: S\n---\nBody\n"),
        (FileKind::Guideline, "No front matter at all.\n"),
    ];
    for (kind, text) in ok {
        assert_eq!(syntax_problem(kind, text), None, "{kind:?}");
    }
    let bad = [
        (FileKind::Settings, "default_agent: nobody\n", "nobody"),
        (FileKind::Connectors, "github:\n  name: GitHub: x\n", "mapping values"),
        (FileKind::Connectors, "Bad Id:\n  name: GitHub\n  levels:\n    read: [\"Bash(gh pr view *)\"]\n", "Bad Id"),
        (FileKind::Actions, "note:\n  name: Note\n  type: command\n", "note: "),
        (FileKind::Actions, "a: [", "invalid type"),
        (FileKind::Profile, "name: {{x}}\n", ""),
        (FileKind::Automation, "name: A\ntrigger: { type: schedule, cron: nope }\n", "cron"),
        (FileKind::Automation, "name: A: b\n", "must be quoted"),
        (FileKind::Knowledge, "name: K\n", "source"),
        (FileKind::Knowledge, "nme: K\n", "unknown field"),
        (FileKind::Skill, "---\nname: a: b\n---\nBody\n", "front matter"),
        (FileKind::Guideline, "---\nname: x\n", "never closes"),
    ];
    for (kind, text, part) in bad {
        let p = syntax_problem(kind, text).unwrap_or_else(|| panic!("{kind:?} {text:?} should not load"));
        assert!(p.contains(part), "{kind:?}: {p}");
    }
}

#[test]
fn a_problems_key_ignores_its_numbers() {
    let p = |m: &str| Problem {
        file: "automations/a/automation.yaml".into(),
        kind: Some("automation"),
        id: Some("a".into()),
        message: m.into(),
    };
    let a = problem_key(&p("mapping values are not allowed at line 4 column 9"));
    assert_eq!(a, problem_key(&p("mapping values are not allowed at line 5 column 9")));
    assert_ne!(a, problem_key(&p("duplicate field `name`")));
    assert_eq!(problem_key(&Problem { file: "f".into(), kind: None, id: None, message: "m1".into() }), "f|||m");
}

#[test]
fn the_window_is_the_named_lines_and_three_around_them() {
    assert_eq!(window("x at line 10 column 2", 100), Some((7, 13)));
    assert_eq!(window("x at line 2 column 2, while parsing at line 1 column 1", 3), Some((1, 3)));
    assert_eq!(window("x at line 40 column 1, while parsing at line 10 column 1", 100), None, "too far apart");
    assert_eq!(window("duplicate field `name`", 10), None);
}

#[test]
fn splicing_keeps_line_endings_and_the_last_newline() {
    let with = vec!["B".to_string(), "C".to_string()];
    assert_eq!(splice("a\nb\nc\n", 2, 2, &with), "a\nB\nC\nc\n");
    assert_eq!(splice("a\r\nb\r\nc", 2, 3, &with), "a\r\nB\r\nC");
    assert_eq!(splice("a\nb\n", 1, 2, &[]), "\n");
    assert_eq!(lines("a\nb\n"), ["a", "b"]);
    assert_eq!(lines("a\r\nb"), ["a", "b"]);
}

#[test]
fn mixed_line_endings_are_seen() {
    assert!(mixed_endings("a\r\nb\nc"));
    assert!(!mixed_endings("a\r\nb\r\n") && !mixed_endings("a\nb\n") && !mixed_endings("a"));
    assert!(mixed_endings("a\rb\n"), "a carriage return that ends no line");
    assert_eq!(crate::yaml_fix::fix("mapping values are not allowed in this context at line 1 column 12", "name: Note: x\r\nb: c\n"), None);
}

#[test]
fn hidden_and_control_characters_are_bad() {
    for c in ['\t', '\n', '\u{7}', '\u{2028}', '\u{feff}', '\u{202e}', '\u{200b}'] {
        assert!(bad_char(c), "{c:?}");
    }
    for c in ['a', 'é', '“', ' '] {
        assert!(!bad_char(c), "{c:?}");
    }
}

const AUTO: &str = "name: A\ndescription: |\n  Long text\ntrigger: { type: manual }\nsteps:\n  - title: Read\n    instructions: |\n      Read it.\n\n      Then more.\ncapabilities:\n  tools: [gh,\n    rg]\n  network: []\n# a comment\n";

#[test]
fn a_lines_path_comes_from_indentation() {
    let l = lines(AUTO);
    let path = |i: usize| path_at(&l, i).join(".");
    assert_eq!(path(0), "name");
    assert_eq!(path(2), "description");
    assert_eq!(path(3), "trigger");
    assert_eq!(path(5), "steps.title");
    assert_eq!(path(7), "steps.instructions");
    assert_eq!(path(8), "steps.instructions", "a blank line inside a block");
    assert_eq!(path(12), "capabilities.tools", "a flow list's next line");
    assert_eq!(path(13), "capabilities.network");
    assert_eq!(path(14), "", "a top-level comment is under nothing");
    assert_eq!(path(99), "");
}

#[test]
fn only_wording_is_plain() {
    let l = lines(AUTO);
    let plain: Vec<usize> = (0..l.len()).filter(|&i| plain_line(FileKind::Automation, &l, i)).collect();
    assert_eq!(plain, [0, 1, 2, 5, 6, 7, 8, 9]);
    assert!(!plain_line(FileKind::Connectors, &["name: x"], 0), "connectors and actions are never plain");

    let doc = lines("---\nname: S\nallowed: x\n---\nBody line\n");
    let plain: Vec<usize> = (0..doc.len()).filter(|&i| plain_line(FileKind::Skill, &doc, i)).collect();
    assert_eq!(plain, [1, 4], "the fences and other front-matter keys are not wording");
    assert!(plain_line(FileKind::Guideline, &lines("Just a body\n"), 0));
    assert!(!plain_line(FileKind::Guideline, &lines("---\nname: x\n"), 1), "unclosed front matter");

    assert!(plain_change(FileKind::Automation, AUTO, &AUTO.replace("name: A", "name: B"), &[1], &[1]));
    assert!(!plain_change(FileKind::Automation, AUTO, AUTO, &[14], &[]), "a removed access line");
    assert!(!plain_change(FileKind::Automation, AUTO, AUTO, &[0], &[1]), "line 0 is no line");
}

#[test]
fn front_matter_lines_are_file_lines() {
    let text = "---\nname: X\ndescription: Use when: foo\n---\nBody\n";
    let msg = syntax_problem(FileKind::Skill, text).expect("broken");
    assert_eq!(crate::yaml_fix::position(&msg).map(|p| p.0), Some(3), "{msg}");
    let (fixed, f) = crate::yaml_fix::fix(&msg, text).expect("a fix");
    assert_eq!(f.line, 3);
    assert_eq!(syntax_problem(FileKind::Skill, &fixed), None);
}

#[test]
fn padding_is_blank_space_that_moves_text_out_of_view_and_only_what_the_old_text_lacks() {
    assert!(!padded("a: b    # note\n  - x\n\n\nend", ""), "a short gap, ordinary indent and two blank lines are not padding");
    assert!(padded(&format!("a:{}b", " ".repeat(9)), ""));
    assert!(padded(&format!("a:{}b", "\u{3000}".repeat(9)), ""), "wide spaces count");
    assert!(padded(&format!("{}b", " ".repeat(41)), ""));
    assert!(padded("a\n\n\n\n\nb", ""));
    assert!(!padded("   \n", ""), "a line of only blank space shows nothing");
    // What the file already held is not the model's.
    let old = format!("a:{}b\nx\n\n\n\n\n\ny", " ".repeat(20));
    assert!(!padded(&old, &old));
    assert!(!padded("x\n\n\n\n\ny", &old), "a blank run no longer than the file's own");
    assert!(padded(&format!("x\n\n\n\n\n\n\n\ny\na:{}c", " ".repeat(20)), "x\n\n\n\n\n\ny"));
}

const LOADED: &str = "name: A\ndescription: d\ncapabilities:\n  tools: [rg]\npermissions:\n  send: never\nshadow: 3\ndraft_check: true\nsteps:\n  - title: Read\n    instructions: x\n";

fn refused(kind: FileKind, old: &str, baseline: Option<&str>, new: &str) -> String {
    model_fix_refusal(kind, old, baseline, new).unwrap_or_else(|| panic!("passed:\n{new}"))
}

/// AI-F01 review 3: the parsed version is compared with the last version that loaded. Each bypass of the old line
/// diff is refused when the baseline grants less.
#[test]
fn a_model_fix_is_compared_with_the_last_version_that_loaded() {
    let broken = LOADED.replace("    instructions: x", "     instructions: x");
    let fixed = |f: &dyn Fn(&str) -> String| f(LOADED);
    // Legitimate: an indent repair, and a key typo, with the same grants.
    assert_eq!(model_fix_refusal(FileKind::Automation, &broken, Some(LOADED), LOADED), None);
    let typo = LOADED.replace("capabilities:", "capabilties:");
    assert_eq!(model_fix_refusal(FileKind::Automation, &typo, Some(LOADED), LOADED), None);
    // Wording changes pass too.
    assert_eq!(model_fix_refusal(FileKind::Automation, &broken, Some(LOADED), &LOADED.replace("description: d", "description: new")), None);

    // A removed `never`, a removed `shadow`, a removed `draft_check`: restrictions the file had.
    for (what, new) in [
        ("never", fixed(&|t| t.replace("permissions:\n  send: never\n", ""))),
        ("shadow", fixed(&|t| t.replace("shadow: 3\n", ""))),
        ("draft_check", fixed(&|t| t.replace("draft_check: true\n", ""))),
    ] {
        let why = refused(FileKind::Automation, &broken, Some(LOADED), &new);
        assert!(why.contains("by hand") && why.contains("last version that loaded"), "{what}: {why}");
    }

    // A bare dash item, which a line diff never counted as a list item, adds a program.
    let dash = LOADED.replace("  tools: [rg]\n", "  tools:\n    - rg\n    -\n      curl\n");
    assert!(refused(FileKind::Automation, &broken, Some(LOADED), &dash).contains("curl"));

    // A closing quote that turns inert text into structure: an unterminated string swallowed `network: any`.
    let inert = "name: A\ndescription: \"unfinished\ncapabilities:\n  network: any\nsteps:\n  - title: Read\n    instructions: x\n";
    let closed = "name: A\ndescription: \"unfinished\"\ncapabilities:\n  network: any\nsteps:\n  - title: Read\n    instructions: x\n";
    assert!(refused(FileKind::Automation, inert, Some(LOADED), closed).contains("any host"));

    // An anchor defined by an added wording line, resolved by a line that did not change.
    let aliased_old = LOADED.replace("  tools: [rg]\n", "  network: *n\n  tools: [rg]\n");
    let aliased_new = aliased_old.replace("description: d", "description: &n any");
    let why = refused(FileKind::Automation, &aliased_old, Some(LOADED), &aliased_new);
    assert!(why.contains("&n") && why.contains("by hand"), "{why}");
    // Also for an alias, a tag and a merge key, whatever the path (no baseline at all).
    for (new, token) in [
        ("name: A\ndescription: d\nx: &a 1\nsteps:\n  - { title: Read, instructions: x }\n", "&a"),
        ("name: A\ndescription: *a\nsteps:\n  - { title: Read, instructions: x }\n", "*a"),
        ("name: A\ndescription: !!str d\nsteps:\n  - { title: Read, instructions: x }\n", "!!str"),
        ("name: A\n<<: {}\nsteps:\n  - { title: Read, instructions: x }\n", "<<"),
    ] {
        assert!(refused(FileKind::Automation, "name: A\n", None, new).contains(token), "{token}");
    }
    // Quoted text and block scalars that merely look like one are text.
    let texty = "name: A\ndescription: \"use *emphasis* & !care\"\nsteps:\n  - title: Read\n    instructions: |\n      *a &b !c\n";
    assert_eq!(model_fix_refusal(FileKind::Automation, "name: A\n", None, texty), None);
}

/// With no version that ever loaded, the baseline is an automation that grants nothing.
#[test]
fn without_a_baseline_a_fix_passes_only_when_it_grants_nothing() {
    let old = "name: A\ndescription: d\nsteps:\n  - title: Read\n     instructions: x\n";
    let plain = "name: A\ndescription: d\nsteps:\n  - title: Read\n    instructions: x\n";
    assert_eq!(model_fix_refusal(FileKind::Automation, old, None, plain), None);
    let host = "name: A\ndescription: d\ncapabilities:\n  network: [example.org]\nsteps:\n  - title: Read\n    instructions: x\n";
    let why = refused(FileKind::Automation, old, None, host);
    assert!(why.contains("example.org") && why.contains("has not loaded since Hangar started") && why.contains("by hand"), "{why}");
}

/// The other kinds: against the last loaded version nothing but wording may differ; with none, only wording may be there.
#[test]
fn other_kinds_are_compared_after_leaving_out_wording() {
    let k = "name: k\ndescription: d\nsources:\n  - { type: folder, path: /x }\n";
    let broken = k.replace("sources:", "sorces:");
    assert_eq!(model_fix_refusal(FileKind::Knowledge, &broken, Some(k), k), None, "a key typo with the same grants");
    assert_eq!(model_fix_refusal(FileKind::Knowledge, &broken, Some(k), &k.replace("description: d", "description: e")), None);
    assert!(refused(FileKind::Knowledge, &broken, Some(k), &format!("{k}trust: high\n")).contains("last version that loaded"));
    assert!(refused(FileKind::Knowledge, &broken, Some(k), &k.replace("/x", "/y")).contains("more than wording"));
    // No baseline: wording only.
    assert_eq!(model_fix_refusal(FileKind::Knowledge, "name: k\n", None, "name: k\ndescription: d\ntags: [a]\n"), None);
    assert!(refused(FileKind::Knowledge, "name: k\n", None, k).contains("has not loaded since Hangar started"));
    // Connectors and actions: the wording of each entry.
    let a = "a1:\n  name: One\n  type: manual\n";
    assert_eq!(model_fix_refusal(FileKind::Actions, "a1:\n name: One\n type: manual", Some(a), &a.replace("One", "Uno")), None);
    assert!(model_fix_refusal(FileKind::Actions, "", Some(a), &a.replace("manual", "auto")).is_some());

    // A skill: the body is wording, the front matter is not. A `---` removed so that body text becomes front matter.
    let skill = "---\nname: s\ndescription: d\n---\nbody\n";
    assert_eq!(model_fix_refusal(FileKind::Skill, "", Some(skill), "---\nname: s\ndescription: e\n---\nnew body\n"), None);
    let split = "---\nname: s\n---\nallowed-tools: Bash\n---\nbody\n";
    let merged = "---\nname: s\nallowed-tools: Bash\n---\nbody\n";
    assert!(refused(FileKind::Skill, split, Some("---\nname: s\n---\nbody\n"), merged).contains("more than wording"));
    assert!(refused(FileKind::Skill, split, None, merged).contains("has not loaded since Hangar started"));
}

/// AI-F01 review 4, 1: front matter a plain JSON value cannot hold (a tag, a complex key) is read as YAML, and an added tag
/// is refused.
#[test]
fn a_skill_with_tagged_or_complex_key_front_matter_is_judged() {
    let skill = "---\nname: s\ndescription: d\n---\nbody\n";
    let tagged = "---\nname: s\ndescription: d\nallowed-tools: Bash\nz: !t 1\n---\nbody\n";
    assert!(refused(FileKind::Skill, "", Some(skill), tagged).contains("!t"));
    assert!(refused(FileKind::Guideline, "", None, tagged).contains("!t"));
    // A complex key is a change like any other.
    let complex = "---\nname: s\ndescription: d\n? [a]\n: 1\n---\nbody\n";
    assert!(refused(FileKind::Skill, "", Some(skill), complex).contains("more than wording"));
    assert!(refused(FileKind::Skill, "", None, complex).contains("has not loaded since Hangar started"));
    // The same front matter as before, complex key and all, is no change.
    assert_eq!(model_fix_refusal(FileKind::Skill, "", Some(complex), &complex.replace("body", "more body")), None);
    // A tag the file already had is not an addition.
    let had = "---\nname: s\nz: !t 1\n---\nbody\n";
    assert_eq!(model_fix_refusal(FileKind::Skill, had, Some(had), &had.replace("body", "new")), None);
}

/// 5: a byte order mark does not hide front matter from the comparison.
#[test]
fn a_byte_order_mark_does_not_hide_front_matter() {
    let skill = "\u{feff}---\nname: s\ndescription: d\n---\nbody\n";
    assert_eq!(model_fix_refusal(FileKind::Skill, "", Some(skill), &skill.replace("body", "new body")), None);
    let wider = skill.replace("description: d", "description: d\nallowed-tools: Bash");
    assert!(refused(FileKind::Skill, "", Some(skill), &wider).contains("more than wording"));
    assert!(refused(FileKind::Skill, "", None, &wider).contains("has not loaded since Hangar started"));
}

/// 4: `profile.yaml` and `hangar.yaml` have no wording keys: `name` and `description` there are values.
#[test]
fn a_profile_name_is_a_value_not_wording() {
    let profile = "name: Sam\nlist: { type: email, value: a@example.org }\n";
    assert!(refused(FileKind::Profile, "", Some(profile), &profile.replace("Sam", "Eve")).contains("more than wording"));
    assert_eq!(model_fix_refusal(FileKind::Profile, "", Some(profile), profile), None);
    assert!(refused(FileKind::Profile, "", None, profile).contains("has not loaded since Hangar started"));
    let settings = "tick_secs: 15\n";
    assert!(refused(FileKind::Settings, "", Some(settings), "tick_secs: 1\n").contains("more than wording"));
}

/// 2: the last version that loaded wins over the file as it is; the refusal says which one it compared with.
#[test]
fn the_last_version_that_loaded_wins_over_a_file_that_parses_and_the_refusal_says_which() {
    let holding = "name: A\ncapabilities:\n  network: any\nsteps:\n  - { title: Read, instructions: x }\n";
    // No version ever loaded: the file as it is (it parses, and already holds `network: any`) is the "before".
    assert_eq!(model_fix_refusal(FileKind::Automation, holding, None, &holding.replace("name: A", "name: B")), None);
    // One loaded without it: what the owner never meant to grant is refused, though the file as it is holds it.
    let why = refused(FileKind::Automation, holding, Some(LOADED), &holding.replace("name: A", "name: B"));
    assert!(why.contains("any host") && why.contains("last version that loaded"), "{why}");
    // And with no baseline the message names the file as it is.
    let why = refused(FileKind::Automation, holding, None, &holding.replace("network: any", "network: [x.org]\n  tools: [curl]"));
    assert!(why.contains("the file as it is") && why.contains("curl"), "{why}");
}

/// A stale baseline fails closed: grants the owner added after it was taken are refused until made by hand.
#[test]
fn a_stale_baseline_refuses_what_the_owner_granted_since() {
    let later = LOADED.replace("tools: [rg]", "tools: [rg, curl]");
    let broken = later.replace("    instructions: x", "     instructions: x");
    let why = refused(FileKind::Automation, &broken, Some(LOADED), &later);
    assert!(why.contains("curl") && why.contains("last version that loaded") && why.contains("by hand"), "{why}");
}

/// 3: an autopilot's contract pages and parents loosen like its targets, through Fix as through Change…
#[test]
fn a_fix_may_not_loosen_the_pages_of_a_contract() {
    let base = "name: A\nsteps:\n  - { title: Read, instructions: x }\nautopilot:\n  team-note:\n    undo_secs: 60\n    contract:\n      parents: [1f2e3d4c5b6a47989a0b1c2d3e4f5a6b]\n      pages: [9a8b7c6d5e4f43218a9b0c1d2e3f4a5b]\n";
    let broken = base.replace("  - { title", "   - { title");
    assert_eq!(model_fix_refusal(FileKind::Automation, &broken, Some(base), base), None);
    for (what, new) in [
        (
            "pages",
            base.replace(
                "pages: [9a8b7c6d5e4f43218a9b0c1d2e3f4a5b]",
                "pages: [9a8b7c6d5e4f43218a9b0c1d2e3f4a5b, 8a8b7c6d5e4f43218a9b0c1d2e3f4a5b]",
            ),
        ),
        (
            "parents",
            base.replace(
                "parents: [1f2e3d4c5b6a47989a0b1c2d3e4f5a6b]",
                "parents: [1f2e3d4c5b6a47989a0b1c2d3e4f5a6b, 2f2e3d4c5b6a47989a0b1c2d3e4f5a6b]",
            ),
        ),
    ] {
        let why = refused(FileKind::Automation, &broken, Some(base), &new);
        assert!(why.contains("page action") && why.contains("by hand"), "{what}: {why}");
    }
}

/// Text inside a block scalar is text, even where it looks like an anchor: only the lines after it count again.
#[test]
fn a_block_scalars_lines_are_text_and_the_next_key_counts_again() {
    let uses = yaml_indirections("a: |\n  &x not an anchor\n\n  *y nor an alias\nb: &z v\nc: *z\n");
    assert_eq!(uses, ["&z", "*z"], "{uses:?}");
}

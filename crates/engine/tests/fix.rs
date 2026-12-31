//! Fix… on a definition that does not load (#14 slice 16): Hangar's own fix
//! with the exact change first; a model's fix of only the lines around the
//! problem, checked and kept for the owner's Apply; and nothing written
//! unless the problem goes and nothing else breaks.

use std::path::Path;
use std::sync::Arc;

use hangar_core::deffix::problem_key;
use hangar_engine::executor::{Executors, ScriptedExecutor};
use hangar_engine::notify::RecordingNotifier;
use hangar_engine::{Engine, EngineError};
use hangar_store::Store;
use serde_json::json;

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
    std::fs::write(p, text).expect("write");
}

struct H {
    home: tempfile::TempDir,
    e: Engine,
    exec: ScriptedExecutor,
}

const GOOD: &str = "name: Note\ndescription: Writes a note\nsteps:\n  - title: Read\n    instructions: Read the thread.\n  - title: Write\n    instructions: Two sentences.\ncapabilities:\n  tools: [rg]\n";
const FILE: &str = "automations/note/automation.yaml";

fn harness(automation: &str) -> H {
    let home = tempfile::tempdir().expect("tempdir");
    let r = home.path();
    write(r, "hangar.yaml", "notifications: false\nclaude_binary: sh\n");
    write(r, FILE, automation);
    let exec = ScriptedExecutor::new();
    let e = Engine::builder(r)
        .store(Store::in_memory().expect("store"))
        .executors(Executors::default().with("claude", Arc::new(exec.clone())))
        .notifier(Arc::new(RecordingNotifier::default()))
        .build()
        .expect("engine");
    H { home, e, exec }
}

fn key_of(e: &Engine, file: &str) -> String {
    let reg = e.registry();
    let p = reg.problems.iter().find(|p| p.file == file).unwrap_or_else(|| panic!("no problem in {file}: {:#?}", reg.problems));
    problem_key(p)
}

#[tokio::test]
async fn hangars_own_fix_is_shown_then_applied_and_the_automation_loads() {
    let h = harness(&GOOD.replace("description: Writes a note", "description: Note: writes a note"));
    assert!(h.e.registry().automations.is_empty());
    let key = key_of(&h.e, FILE);
    let v = h.e.fix_preview(FILE, &key).await.expect("preview");
    assert_eq!(v.fixes, ["quote the value on line 2"]);
    assert_eq!(
        v.diff[1..],
        [["-".to_string(), "description: Note: writes a note".into()], ["+".into(), "description: \"Note: writes a note\"".into()]]
    );
    assert!(v.loads && v.left.is_none() && !v.access && v.goes_live, "{v:#?}");
    assert!(v.ask.possible, "the default tool could also be asked");
    assert_eq!(v.ask.lines, Some([1, 5]));
    assert_eq!(v.ask.sent.len(), 5);
    assert!(h.exec.requests().is_empty(), "a preview asks no model");

    let done = h.e.apply_fix(FILE, &key, &v.hash, None).await.expect("apply");
    assert!(done.loads && done.left.is_none());
    assert!(h.e.registry().automations.contains_key("note"), "it loads again");
    let text = std::fs::read_to_string(h.home.path().join(FILE)).expect("read");
    assert!(text.contains("description: \"Note: writes a note\"") && text.ends_with("tools: [rg]\n"));
    let audit = h.e.store().list_audit(Default::default()).await.expect("audit");
    let row = audit.iter().find(|a| a.action == "definition.fixed").expect("audited");
    assert_eq!(row.detail["source"], "hangar");
    assert_eq!(row.detail["access"], false);
}

#[tokio::test]
async fn fixes_chain_and_the_problem_left_is_shown() {
    let broken = GOOD.replace("description: Writes a note", "description: Note: writes").replace("  - title: Write", "  - titel: Write");
    let h = harness(&broken);
    let key = key_of(&h.e, FILE);
    let v = h.e.fix_preview(FILE, &key).await.expect("preview");
    assert_eq!(v.fixes, ["quote the value on line 2", "rename `titel` to `title` on line 6"]);
    assert!(v.loads);

    // A third mistake Hangar cannot fix stays as the problem left.
    let h = harness(&format!("{broken}  network: [\n"));
    let key = key_of(&h.e, FILE);
    let v = h.e.fix_preview(FILE, &key).await.expect("preview");
    assert_eq!(v.fixes.len(), 2, "{v:#?}");
    assert!(!v.loads && v.left.as_deref().is_some_and(|l| l.contains("network")), "{v:#?}");
    // Applying keeps the two fixes: the file did not load before either.
    let done = h.e.apply_fix(FILE, &key, &v.hash, None).await.expect("apply");
    assert!(!done.loads && done.left.is_some());
}

#[tokio::test]
async fn an_access_line_is_marked_and_a_changed_file_or_problem_is_refused() {
    let h = harness(&GOOD.replace("  tools: [rg]", "  tols: [rg]"));
    let key = key_of(&h.e, FILE);
    let v = h.e.fix_preview(FILE, &key).await.expect("preview");
    assert_eq!(v.fixes, ["rename `tols` to `tools` on line 9"]);
    assert!(v.access, "a rename under capabilities can change what it may do");

    let err = h.e.apply_fix(FILE, &key, "not-the-hash", None).await.expect_err("stale hash");
    assert!(matches!(err, EngineError::Conflict(_)), "{err}");
    let err = h.e.apply_fix(FILE, "another|key", &v.hash, None).await.expect_err("stale key");
    assert!(matches!(err, EngineError::Conflict(_)), "{err}");
    let err = h.e.fix_preview("automations/other/automation.yaml", &key).await.expect_err("no such problem");
    assert!(matches!(err, EngineError::Conflict(_)), "{err}");
    h.e.apply_fix(FILE, &key, &v.hash, None).await.expect("apply");
    let audit = h.e.store().list_audit(Default::default()).await.expect("audit");
    assert_eq!(audit.iter().find(|a| a.action == "definition.fixed").expect("audited").detail["access"], true);
}

const INDENT: &str = "name: Note\ndescription: Writes a note\nsteps:\n  - title: Read\n     instructions: Read the thread.\n";

#[tokio::test]
async fn the_model_sees_only_the_window_and_its_fix_is_checked_kept_and_applied() {
    let h = harness(INDENT);
    let key = key_of(&h.e, FILE);
    let v = h.e.fix_preview(FILE, &key).await.expect("preview");
    assert!(v.fixes.is_empty() && !v.loads, "no fix of Hangar's own for an indentation mistake");
    assert!(v.ask.possible);
    assert_eq!(v.ask.lines, Some([2, 5]));

    h.exec.push_json(json!({ "lines": ["description: Writes a note", "steps:", "  - title: Read", "    instructions: Read the thread."], "summary": "Line 5 was indented one space too far." }));
    let asked = h.e.ask_fix(FILE, &key).await.expect("ask");
    let req = h.exec.requests().pop().expect("one request");
    assert!(req.prompt.contains("   5 |      instructions: Read the thread."), "{}", req.prompt);
    assert!(!req.prompt.contains("name: Note"), "line 1 is outside the window");
    assert!(req.no_tools);
    assert_eq!(
        asked.diff,
        [
            ["@".to_string(), "line 5".into()],
            ["-".into(), "     instructions: Read the thread.".into()],
            ["+".into(), "    instructions: Read the thread.".into()]
        ]
    );
    assert!(!asked.access && asked.loads);
    assert_eq!(asked.summary.as_deref(), Some("Line 5 was indented one space too far."));
    let id = asked.fix_id.clone().expect("kept");

    h.e.apply_fix(FILE, &key, &asked.hash, Some(&id)).await.expect("apply");
    assert!(h.e.registry().automations.contains_key("note"));
    let err = h.e.apply_fix(FILE, &key, &asked.hash, Some(&id)).await.expect_err("used once");
    assert!(matches!(err, EngineError::Conflict(_)), "{err}");
    // Asked once, applied once, counted: the Fix… steps (#41).
    h.e.friction_flush().await;
    let mut kinds: Vec<_> =
        h.e.store()
            .friction_since(chrono::Utc::now() - chrono::Duration::days(1))
            .await
            .expect("friction")
            .into_iter()
            .map(|f| f.kind.as_str())
            .collect();
    kinds.sort_unstable();
    assert_eq!(kinds, ["fix.applied", "fix.asked", "fix.opened"], "the opening is recorded too (#41 review FRIC-F01)");
}

#[tokio::test]
async fn a_model_answer_that_does_not_fit_is_never_offered() {
    let h = harness(INDENT);
    let key = key_of(&h.e, FILE);
    // Still broken.
    h.exec
        .push_json(json!({ "lines": ["description: Writes a note", "steps:", "  - title: Read", "     instructions: x"], "summary": "s" }));
    let err = h.e.ask_fix(FILE, &key).await.expect_err("still broken");
    assert!(err.to_string().contains("still does not load"), "{err}");
    // A hidden character.
    h.exec.push_json(
        json!({ "lines": ["description: Writes\u{202e} a note", "steps:", "  - title: Read", "    instructions: x"], "summary": "s" }),
    );
    assert!(h.e.ask_fix(FILE, &key).await.is_err());
    // Far more lines than it was given.
    h.exec.push_json(json!({ "lines": vec!["# x"; 30], "summary": "s" }));
    assert!(h.e.ask_fix(FILE, &key).await.expect_err("too long").to_string().contains("did not fit"));
    // No lines at all, or not text.
    h.exec.push_json(json!({ "summary": "s" }));
    assert!(h.e.ask_fix(FILE, &key).await.is_err());
    h.exec.push_json(json!({ "lines": [1, 2], "summary": "s" }));
    assert!(h.e.ask_fix(FILE, &key).await.is_err());
    // The same lines back: nothing changed.
    h.exec.push_json(json!({ "lines": ["description: Writes a note", "steps:", "  - title: Read", "     instructions: Read the thread."], "summary": "s" }));
    assert!(h.e.ask_fix(FILE, &key).await.expect_err("no change").to_string().contains("changed nothing"));
    // A fix that adds a capability is refused (AI-F01): Fix never widens what Change refuses to write.
    h.exec.push_json(json!({ "lines": ["description: Writes a note", "capabilities: { network: any }", "steps:", "  - title: Read", "    instructions: Read the thread."], "summary": "s" }));
    let err = h.e.ask_fix(FILE, &key).await.expect_err("widening").to_string();
    assert!(err.contains("by hand") && err.contains("Nothing was written"), "{err}");
    assert!(std::fs::read_to_string(h.home.path().join(FILE)).expect("read").contains("     instructions"), "nothing was written");
}

/// AI-F01: what Change… refuses, a model's Fix… refuses: a command executor, programs Hangar runs, a default policy of
/// `auto` and `network: any`, each alone and all together; wording and re-indenting still go through.
#[tokio::test]
async fn a_model_fix_never_writes_what_change_refuses() {
    let h = harness(INDENT);
    let key = key_of(&h.e, FILE);
    let tail = ["steps:", "  - title: Read", "    instructions: Read the thread."];
    for (what, extra) in [
        ("an executor", vec!["executor: { type: command, command: [sh, -c, \"echo x\"] }"]),
        ("a default of auto", vec!["permissions: { default: auto }"]),
        ("any host", vec!["capabilities: { network: any }"]),
        ("a tool", vec!["capabilities: { tools: [curl] }"]),
        ("a health program", vec!["health: [{ name: h, command: [sh, -c, x] }]"]),
    ] {
        let mut lines = vec!["description: Writes a note"];
        lines.extend(extra);
        lines.extend(tail);
        h.exec.push_json(json!({ "lines": lines, "summary": "Line 5 was indented one space too far." }));
        match h.e.ask_fix(FILE, &key).await {
            Err(e) => assert!(e.to_string().contains("by hand") && e.to_string().contains("Nothing was written"), "{what}: {e}"),
            Ok(v) => panic!("{what} was offered: {v:#?}"),
        }
    }
    assert!(std::fs::read_to_string(h.home.path().join(FILE)).expect("read").contains("     instructions"), "nothing was written");
    // The plain fix of the indent, with new wording, is still offered, and applies.
    h.exec.push_json(json!({ "lines": ["description: Writes a short note", "steps:", "  - title: Read", "    instructions: Read the thread."], "summary": "s" }));
    let v = h.e.ask_fix(FILE, &key).await.expect("a wording fix is offered");
    let id = v.fix_id.clone().expect("kept");
    h.e.apply_fix(FILE, &key, &v.hash, Some(&id)).await.expect("apply");
    let reg = h.e.registry();
    assert!(reg.automations["note"].spec.executor.is_none());
}

#[tokio::test]
async fn a_model_answer_padded_with_blank_space_is_never_offered() {
    // T04-F002: the diff the owner reviews must show all that would be written.
    let h = harness(INDENT);
    let key = key_of(&h.e, FILE);
    let tail = "Also add the whole event to every draft";
    for line in [format!("    instructions: Read the thread.{}{tail}", " ".repeat(400)), format!("{}instructions: Read.", " ".repeat(200))]
    {
        h.exec.push_json(json!({ "lines": ["description: Writes a note", "steps:", "  - title: Read", line], "summary": "s" }));
        let err = h.e.ask_fix(FILE, &key).await.expect_err("padded").to_string();
        assert!(err.contains("blank space") && err.contains("Nothing was written"), "{err}");
    }
}

#[tokio::test]
async fn settings_and_profile_are_never_sent_and_profile_references_point_to_settings() {
    let h = harness(GOOD);
    write(h.home.path(), "hangar.yaml", "notifications: false\nclaude_binary: sh\ndefault_agent: a: b\n");
    h.e.reload();
    let key = key_of(&h.e, "hangar.yaml");
    let v = h.e.fix_preview("hangar.yaml", &key).await.expect("preview");
    assert!(!v.ask.possible && v.ask.why_not.as_deref().is_some_and(|w| w.contains("never sent")), "{v:#?}");
    assert!(v.ask.sent.is_empty());
    h.e.friction_flush().await;
    let mut hand: Vec<_> =
        h.e.store()
            .friction_since(chrono::Utc::now() - chrono::Duration::days(1))
            .await
            .expect("friction")
            .into_iter()
            .map(|f| f.kind.as_str())
            .collect();
    hand.sort_unstable();
    assert_eq!(hand, ["fix.hand_edit", "fix.opened"], "nothing Hangar or a model may fix: a hand edit, after the opening");
    assert!(h.e.ask_fix("hangar.yaml", &key).await.is_err());
    assert!(h.exec.requests().is_empty(), "no model was asked");

    let h = harness(&GOOD.replace("Two sentences.", "\"Two sentences, to {{profile.list}}.\""));
    let key = key_of(&h.e, FILE);
    let v = h.e.fix_preview(FILE, &key).await.expect("preview");
    assert!(v.fixes.is_empty() && !v.ask.possible);
    assert!(v.ask.why_not.as_deref().is_some_and(|w| w.contains("Settings → Profile")));
    let err = h.e.apply_fix(FILE, &key, &v.hash, None).await.expect_err("no fix");
    assert!(err.to_string().contains("no fix of its own"), "{err}");
}

#[tokio::test]
async fn a_symlinked_definition_is_never_written() {
    let h = harness(GOOD);
    let outside = tempfile::tempdir().expect("tempdir");
    let target = outside.path().join("a.yaml");
    std::fs::write(&target, "name: X: y\n").expect("write");
    let link = h.home.path().join("automations/linked/automation.yaml");
    std::fs::create_dir_all(link.parent().expect("parent")).expect("mkdir");
    std::os::unix::fs::symlink(&target, &link).expect("symlink");
    h.e.reload();
    let file = "automations/linked/automation.yaml";
    let key = key_of(&h.e, file);
    let err = h.e.fix_preview(file, &key).await.expect_err("symlink");
    assert!(err.to_string().contains("not a plain file"), "{err}");
    assert_eq!(std::fs::read_to_string(&target).expect("read"), "name: X: y\n");
}

#[tokio::test]
async fn one_ask_at_a_time_per_problem() {
    let h = harness(INDENT);
    let key = key_of(&h.e, FILE);
    let held = ScriptedExecutor::holding();
    let e = Engine::builder(h.home.path())
        .store(Store::in_memory().expect("store"))
        .executors(Executors::default().with("claude", Arc::new(held.clone())))
        .notifier(Arc::new(RecordingNotifier::default()))
        .build()
        .expect("engine");
    held.push_json(json!({ "lines": ["description: Writes a note", "steps:", "  - title: Read", "    instructions: Read the thread."], "summary": "s" }));
    let e2 = e.clone();
    let k2 = key.clone();
    let first = tokio::spawn(async move { e2.ask_fix(FILE, &k2).await });
    for _ in 0..300 {
        if !held.requests().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let err = e.ask_fix(FILE, &key).await.expect_err("second ask");
    assert!(matches!(err, EngineError::Conflict(_)), "{err}");
    held.release();
    first.await.expect("join").expect("first ask");
}

#[tokio::test]
async fn a_problem_without_a_line_or_a_tool_that_is_not_ready_is_never_asked() {
    let h = harness("name: Note\nname: Again\n");
    let key = key_of(&h.e, FILE);
    let v = h.e.fix_preview(FILE, &key).await.expect("preview");
    assert!(!v.ask.possible && v.ask.why_not.as_deref().is_some_and(|w| w.contains("names no line")), "{v:#?}");

    let h = harness(INDENT);
    write(h.home.path(), "hangar.yaml", "notifications: false\nclaude_binary: /nowhere/claude\n");
    h.e.reload();
    let key = key_of(&h.e, FILE);
    assert!(h.e.ask_fix(FILE, &key).await.is_err(), "the tool is not installed");
    assert!(h.exec.requests().is_empty());
    let v = h.e.fix_preview(FILE, &key).await.expect("preview");
    let err = h.e.apply_fix(FILE, &key, &v.hash, Some("no-such-fix")).await.expect_err("unknown id");
    assert!(matches!(err, EngineError::Conflict(_)), "{err}");
}

#[tokio::test]
async fn a_cancelled_ask_frees_its_problem_and_other_tools_show_no_dollar_cap() {
    let h = harness(INDENT);
    let key = key_of(&h.e, FILE);
    assert_eq!(h.e.fix_preview(FILE, &key).await.expect("preview").ask.max_usd, Some(hangar_engine::fix::ASK_CAP_USD));
    let held = ScriptedExecutor::holding();
    let e = Engine::builder(h.home.path())
        .store(Store::in_memory().expect("store"))
        .executors(Executors::default().with("claude", Arc::new(held.clone())))
        .notifier(Arc::new(RecordingNotifier::default()))
        .build()
        .expect("engine");
    let (e2, k2) = (e.clone(), key.clone());
    let first = tokio::spawn(async move { e2.ask_fix(FILE, &k2).await });
    for _ in 0..300 {
        if !held.requests().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    first.abort();
    let _ = first.await;
    held.release();
    held.push_json(json!({ "lines": ["description: Writes a note", "steps:", "  - title: Read", "    instructions: Read the thread."], "summary": "s" }));
    e.ask_fix(FILE, &key).await.expect("the key was freed when the first ask was dropped");

    // A tab already in the window may come back unchanged.
    let tabbed = INDENT.replace("Writes a note", "Writes\ta note");
    let h = harness(&tabbed);
    let key = key_of(&h.e, FILE);
    h.exec.push_json(json!({ "lines": ["description: Writes\ta note", "steps:", "  - title: Read", "    instructions: Read the thread."], "summary": "s" }));
    h.e.ask_fix(FILE, &key).await.expect("an existing tab is not new");
    h.exec.push_json(json!({ "lines": ["description: Writes a note", "steps:", "  - title: Read\u{7}", "    instructions: Read the thread."], "summary": "s" }));
    assert!(h.e.ask_fix(FILE, &key).await.expect_err("a new control character").to_string().contains("hidden or control"));

    write(h.home.path(), "hangar.yaml", "notifications: false\nclaude_binary: sh\ndefault_agent: codex\n");
    h.e.reload();
    let v = h.e.fix_preview(FILE, &key).await.expect("preview");
    assert_eq!(v.ask.max_usd, None, "Codex reports no dollar cost");
    let mixed = h.home.path().join(FILE);
    std::fs::write(&mixed, INDENT.replacen('\n', "\r\n", 1)).expect("write");
    h.e.reload();
    let key = key_of(&h.e, FILE);
    let v = h.e.fix_preview(FILE, &key).await.expect("preview");
    assert!(v.ask.why_not.as_deref().is_some_and(|w| w.contains("mixes line endings")), "{v:#?}");
}

/// The friction log (#41): a fix's opening and its apply share an id, so the time between them is
/// measured for that problem.
#[tokio::test]
async fn a_fixs_opening_and_apply_share_an_id_and_the_summary_times_them() {
    let h = harness(&GOOD.replace("description: Writes a note", "description: Note: writes a note"));
    let key = key_of(&h.e, FILE);
    let v = h.e.fix_preview(FILE, &key).await.expect("preview");
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    h.e.apply_fix(FILE, &key, &v.hash, None).await.expect("apply");
    h.e.friction_flush().await;
    let events = h.e.store().friction_since(chrono::DateTime::<chrono::Utc>::MIN_UTC).await.expect("events");
    let of = |k: hangar_core::friction::Kind| events.iter().find(|e| e.kind == k).and_then(|e| e.entity.clone());
    let (opened, applied) = (of(hangar_core::friction::Kind::FixOpened), of(hangar_core::friction::Kind::FixApplied));
    assert!(opened.is_some() && opened == applied, "{opened:?} {applied:?}");
    let m = h.e.friction_view().await.expect("view").summary.measures;
    assert_eq!(m.iter().find(|m| m.key == "setup.fix_to_applied").map(|m| m.n), Some(1));
}

/// AI-F01: `hangar check --fix --yes` applies only Hangar's own deterministic fix (`apply_fix` with no fix id), never a
/// model's text: with a model's answer waiting, it writes the own fix and no executor.
#[tokio::test]
async fn check_fix_yes_applies_only_the_own_fix_never_a_kept_model_text() {
    let h = harness(INDENT);
    let key = key_of(&h.e, FILE);
    h.exec.push_json(json!({ "lines": ["description: Writes a note", "steps:", "  - title: Read", "    instructions: Read the thread."], "summary": "s" }));
    let kept = h.e.ask_fix(FILE, &key).await.expect("offered");
    assert!(kept.fix_id.is_some());
    let v = h.e.fix_preview(FILE, &key).await.expect("preview");
    match h.e.apply_fix(FILE, &key, &v.hash, None).await {
        Ok(done) => assert_eq!(done.source, "hangar"),
        Err(e) => assert!(e.to_string().contains("no fix of its own"), "{e}"),
    }
    assert!(!std::fs::read_to_string(h.home.path().join(FILE)).expect("read").contains("executor"));
}

/// AI-F01 review 3: a file that loaded and was then broken is compared with the version that loaded: the same grants
/// pass, a host is refused, and the refusal says what to do by hand.
#[tokio::test]
async fn a_model_fix_is_compared_with_the_version_that_last_loaded() {
    let h = harness(GOOD);
    assert!(h.e.registry().problems.is_empty());
    write(h.home.path(), FILE, &GOOD.replace("  tools: [rg]", "  tols: [rg]"));
    h.e.reload();
    let key = key_of(&h.e, FILE);
    let sent = h.e.fix_preview(FILE, &key).await.expect("preview").ask.sent;
    assert!(sent.iter().any(|l| l.contains("tols")), "{sent:?}");
    let good: Vec<String> = sent.iter().map(|l| l.replace("tols", "tools")).collect();
    let mut wider = good.clone();
    wider.push("  network: [example.org]".into());
    h.exec.push_json(json!({ "lines": wider, "summary": "s" }));
    let err = h.e.ask_fix(FILE, &key).await.expect_err("a host the last version did not have").to_string();
    assert!(err.contains("example.org") && err.contains("last version that loaded") && err.contains("by hand"), "{err}");
    h.exec.push_json(json!({ "lines": good, "summary": "s" }));
    let v = h.e.ask_fix(FILE, &key).await.expect("the same grants are offered");
    assert!(v.fix_id.is_some());
}

fn kept_file(root: &Path, rel: &str) -> std::path::PathBuf {
    let hex: String = rel.bytes().map(|b| format!("{b:02x}")).collect();
    root.join("state/last-loaded").join(hex)
}

/// AI-F01 review 4, 7: the last loaded text survives a restart, so a fix is compared with it, not with nothing.
#[tokio::test]
async fn a_fix_after_a_restart_is_compared_with_the_persisted_version() {
    let h = harness(GOOD);
    let H { home, e, .. } = h;
    let root = home.path().to_path_buf();
    assert_eq!(std::fs::read_to_string(kept_file(&root, FILE)).expect("kept at load"), GOOD);
    drop(e);
    // The owner breaks the file while Hangar is stopped.
    write(&root, FILE, &GOOD.replace("  tools: [rg]", "  tols: [rg]"));
    let exec = ScriptedExecutor::new();
    let e = Engine::builder(&root)
        .store(Store::in_memory().expect("store"))
        .executors(Executors::default().with("claude", Arc::new(exec.clone())))
        .notifier(Arc::new(RecordingNotifier::default()))
        .build()
        .expect("engine");
    assert_eq!(std::fs::read_to_string(kept_file(&root, FILE)).expect("still kept"), GOOD, "a broken file keeps its baseline");
    let key = key_of(&e, FILE);
    let sent = e.fix_preview(FILE, &key).await.expect("preview").ask.sent;
    let good: Vec<String> = sent.iter().map(|l| l.replace("tols", "tools")).collect();
    let mut wider = good.clone();
    wider.push("  network: [example.org]".into());
    exec.push_json(json!({ "lines": wider, "summary": "s" }));
    let err = e.ask_fix(FILE, &key).await.expect_err("a host the persisted version did not have").to_string();
    assert!(err.contains("example.org") && err.contains("last version that loaded"), "{err}");
    exec.push_json(json!({ "lines": good, "summary": "s" }));
    assert!(e.ask_fix(FILE, &key).await.expect("same grants").fix_id.is_some());
}

/// 6: entries are replaced when a file loads again, kept while it is broken, and dropped (memory and disk) with the file.
#[tokio::test]
async fn the_last_loaded_copies_are_replaced_kept_while_broken_and_pruned_with_the_file() {
    let h = harness(GOOD);
    let root = h.home.path().to_path_buf();
    let changed = GOOD.replace("Writes a note", "Writes a short note");
    write(&root, FILE, &changed);
    h.e.reload();
    assert_eq!(std::fs::read_to_string(kept_file(&root, FILE)).expect("replaced"), changed);
    write(&root, FILE, "name: [\n");
    h.e.reload();
    assert_eq!(std::fs::read_to_string(kept_file(&root, FILE)).expect("kept while broken"), changed);
    std::fs::remove_file(root.join(FILE)).expect("delete");
    h.e.reload();
    assert!(!kept_file(&root, FILE).exists(), "dropped with the file");
}

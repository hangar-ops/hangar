//! The decision table: the owner's own rules for cases like these. A row whose words are all in a run's case is told
//! to the run and recorded on it; `hold` keeps a draft that could go on its own waiting for the owner, `never` keeps a
//! draft from being proposed, `tell` is a rule the run is given. Rows only ever restrict, a row added while a run
//! goes on holds its drafts too, and the owner's edits are previewed, written with the file's hash, and audited.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use hangar_core::decision_table::{Outcome, Row};
use hangar_core::enums::{DraftStatus, Policy};
use hangar_core::model::Run;
use hangar_engine::Engine;
use hangar_engine::decision_table::TableChange;
use hangar_engine::executor::{Executors, ScriptedExecutor};
use hangar_engine::notify::RecordingNotifier;
use hangar_engine::runner::StartRun;
use hangar_store::{DraftFilter, Store};
use serde_json::{Map, Value, json};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
    std::fs::write(p, text).expect("write");
}

const LOG: &str = "log:\n  name: Log\n  type: command\n  command: [sh, -c, 'cat >> \"$0\"; echo logged', '{target}']\n  stdin: body\nreply:\n  name: Reply\n  type: manual\n";
const VOTE: &str = "name: Vote\ninputs: [{ name: rc }]\npermissions: { default: approve, log: auto }\n";

struct H {
    home: tempfile::TempDir,
    e: Engine,
    exec: ScriptedExecutor,
}

fn harness(automation: &str) -> H {
    let home = tempfile::tempdir().expect("tempdir");
    let r = home.path();
    write(r, "hangar.yaml", "notifications: false\nclaude_binary: sh\nmax_concurrent_runs: 1\n");
    write(r, "actions.yaml", LOG);
    write(r, "automations/vote/automation.yaml", automation);
    let exec = ScriptedExecutor::holding();
    let e = Engine::builder(r)
        .store(Store::in_memory().expect("store"))
        .executors(Executors::default().with("claude", Arc::new(exec.clone())))
        .notifier(Arc::new(RecordingNotifier::default()))
        .build()
        .expect("engine");
    assert!(e.registry().problems.is_empty(), "{:#?}", e.registry().problems);
    H { home, e, exec }
}

async fn until(what: &str, mut ok: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
}

async fn settle(e: &Engine, id: &str) -> Run {
    for _ in 0..1000 {
        let r = e.store().get_run(id).await.expect("run");
        if r.status.is_terminal() && !e.is_active(id) {
            return r;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("run {id} did not finish");
}

/// Start a vote on `title`, held at the tool until `release`; its tool answers `result`.
async fn start(h: &H, title: &str, result: Value) -> String {
    h.exec.push_json(result);
    let before = h.exec.requests().len();
    let mut inputs = Map::new();
    inputs.insert("rc".into(), Value::String(title.into()));
    let run = h.e.start_run("vote", StartRun { title: Some(title.into()), ..StartRun::manual(inputs) }).await.expect("starts");
    until("the run to reach the tool", || h.exec.requests().len() > before).await;
    run.id
}

async fn finish(h: &H, id: &str) -> Run {
    h.exec.release();
    settle(&h.e, id).await
}

fn logged(h: &H) -> Value {
    json!({ "summary": "Done.", "outcome": "ok",
        "drafts": [{ "action": "log", "target": h.home.path().join("sent.log").display().to_string(), "body": "+1" }] })
}

fn row(outcome: Outcome, about: &[&str], action: Option<&str>, words: &str) -> Row {
    Row {
        about: about.iter().map(|w| (*w).to_string()).collect(),
        action: action.map(String::from),
        outcome,
        words: words.into(),
        from: None,
    }
}

async fn add(h: &H, r: Row) {
    let preview = h.e.edit_decision_table("vote", TableChange::Add(r.clone()), None, true).await.expect("previewed");
    h.e.edit_decision_table("vote", TableChange::Add(r), Some(&preview.hash), false).await.expect("added");
}

const SECTION: &str = "## Your owner's decision table";

#[tokio::test]
async fn a_row_whose_words_are_in_the_case_is_told_recorded_and_holds_an_auto_draft() {
    let h = harness(VOTE);
    add(&h, row(Outcome::Hold, &["vote", "lumen"], Some("log"), "Never vote +1 before the checksums are verified.")).await;
    add(&h, row(Outcome::Tell, &["tarball"], None, "Count the files in the source tarball.")).await;
    add(&h, row(Outcome::Tell, &["atlas"], None, "Not this one.")).await;

    let id = start(&h, "[VOTE] Release Lumen 3.2.0rc1", logged(&h)).await;
    let prompt = h.exec.requests().last().expect("asked").prompt.clone();
    let section = prompt.split(SECTION).nth(1).expect("told");
    assert!(section.contains("A `log` draft for this case waits for your owner, whatever its policy: Never vote +1"), "{section}");
    assert!(!section.contains("tarball") && !section.contains("Not this one"), "rows whose words are not all in it are not told");
    assert!(prompt.find(SECTION) < prompt.find("## Steps").or(Some(usize::MAX)), "rules come before the steps");
    let run = finish(&h, &id).await;
    assert_eq!(run.context.table.as_ref().map(Vec::len), Some(1), "{:?}", run.context.table);

    let d = &h.e.store().list_drafts(DraftFilter::default()).await.expect("drafts")[0];
    assert_eq!((d.status, d.policy), (DraftStatus::Pending, Policy::Approve), "held for the owner");
    assert!(d.outcome.as_deref().is_some_and(|o| o.starts_with("Held by your decision table")), "{:?}", d.outcome);
    assert!(!h.home.path().join("sent.log").exists(), "nothing went on its own");

    // Another case: told nothing, and its auto draft goes as before.
    let id = start(&h, "[VOTE] Release Atlas 2.0.0", logged(&h)).await;
    let prompt = h.exec.requests().last().expect("asked").prompt.clone();
    assert!(prompt.contains("Not this one") && !prompt.contains("Never vote"), "{prompt}");
    finish(&h, &id).await;
    assert!(h.home.path().join("sent.log").exists(), "an auto draft no row speaks for goes on its own");
}

/// DM-F02: a draft a row holds is decided where the rule is shown: no batch, no chat button, no notification button.
#[tokio::test]
async fn a_draft_a_row_holds_is_never_offered_with_buttons_or_batched() {
    let h = harness(VOTE);
    add(&h, row(Outcome::Hold, &["vote", "lumen"], Some("log"), "Never vote +1 before the checksums are verified.")).await;
    let id = start(&h, "[VOTE] Release Lumen 3.2.0rc1", logged(&h)).await;
    finish(&h, &id).await;
    let d = h.e.store().list_drafts(DraftFilter::default()).await.expect("drafts").remove(0);
    let cache = hangar_engine::decision_table::TableCache::default();
    assert_eq!(h.e.table_hold(&d, &cache).await, Some(hangar_engine::decision_table::TableHold::Held));
    assert_eq!(h.e.table_hold(&d, &cache).await, Some(hangar_engine::decision_table::TableHold::Held), "read once per run");
    // The row, read now, keeps it out of a chat, with or without the note Hangar wrote on it.
    assert_eq!(h.e.remote_refusal(&d).await, Some(hangar_core::remote::Refusal::TableHeld));
    let unnoted = hangar_core::model::Draft { outcome: None, ..d.clone() };
    assert_eq!(h.e.remote_refusal(&unnoted).await, Some(hangar_core::remote::Refusal::TableHeld));
    // A draft no row speaks for is not held.
    let other = start(&h, "[VOTE] Release Atlas 2.0.0", logged(&h)).await;
    finish(&h, &other).await;
    let sent = h.e.store().list_drafts(DraftFilter::default()).await.expect("drafts");
    let free = sent.iter().find(|x| x.run_id == other).expect("the other run's draft");
    assert_eq!(h.e.table_hold(free, &cache).await, None);
    // A draft whose run cannot be read is "could not check", not "held by your rule", and is kept out the same.
    let orphan = hangar_core::model::Draft { id: "ghost".into(), run_id: "no-such-run".into(), ..d.clone() };
    assert_eq!(h.e.table_hold(&orphan, &cache).await, Some(hangar_engine::decision_table::TableHold::Unread));
    assert!(h.e.remote_refusal(&orphan).await.is_some(), "a run that cannot be read fails closed for chats too");
    // A stale note is display only: with its cause gone (no autopilot, a reply that names its message) it holds nothing.
    let noted = hangar_core::model::Draft { outcome: Some("Waiting for you: autopilot is stopped (x).".into()), ..free.clone() };
    assert_eq!(h.e.remote_refusal(&noted).await, None, "no live cause: the note keeps nothing out");
    let approve = hangar_core::model::Draft { policy: Policy::Approve, ..noted.clone() };
    assert_eq!(h.e.remote_refusal(&approve).await, None);
    // An action set to never since is offered nowhere, as a batch would not take it either.
    let file = h.home.path().join("automations/vote/automation.yaml");
    let text = std::fs::read_to_string(&file).expect("read").replace("log: auto", "log: never");
    std::fs::write(&file, text).expect("write");
    h.e.reload();
    assert_eq!(h.e.remote_refusal(&approve).await, Some(hangar_core::remote::Refusal::Policy));
}

#[tokio::test]
async fn never_beats_hold_and_a_row_added_while_the_run_goes_on_holds_it_too() {
    let h = harness(VOTE);
    add(&h, row(Outcome::Hold, &["lumen"], None, "Hold anything about Lumen.")).await;
    let id = start(&h, "[VOTE] Release Lumen 3.2.0rc1", logged(&h)).await;
    // Added after the run started: it was not told, but its draft is held to it.
    add(&h, row(Outcome::Never, &["vote", "lumen"], Some("log"), "No votes from here.")).await;
    let run = finish(&h, &id).await;
    assert_eq!(run.context.table.as_ref().map(|t| t[0].words.clone()), Some("Hold anything about Lumen.".into()), "what it was told");
    let d = &h.e.store().list_drafts(DraftFilter::default()).await.expect("drafts")[0];
    assert_eq!(d.status, DraftStatus::Rejected);
    assert_eq!(d.outcome.as_deref(), Some("Never proposed: your decision table says “No votes from here.”"));
    assert!(!h.home.path().join("sent.log").exists());
}

#[tokio::test]
async fn a_row_never_loosens_a_draft_the_owner_approves() {
    let h = harness("name: Vote\ninputs: [{ name: rc }]\npermissions: { default: approve }\n");
    add(&h, row(Outcome::Hold, &["lumen"], Some("log"), "Wait for me.")).await;
    let id = start(&h, "[VOTE] Release Lumen 3.2.0rc1", logged(&h)).await;
    finish(&h, &id).await;
    let d = &h.e.store().list_drafts(DraftFilter::default()).await.expect("drafts")[0];
    assert_eq!((d.status, d.policy), (DraftStatus::Pending, Policy::Approve));
    assert_eq!(d.outcome, None, "already waiting for the owner: nothing to say");
}

#[tokio::test]
async fn edits_are_previewed_written_with_the_hash_audited_and_checked() {
    let h = harness(VOTE);
    let r = row(Outcome::Tell, &["tarball"], None, "Count the files.");
    let preview = h.e.edit_decision_table("vote", TableChange::Add(r.clone()), None, true).await.expect("previewed");
    assert!(preview.diff.contains("+ decision_table:") && preview.diff.contains("words: \"Count the files.\""), "{}", preview.diff);
    assert!(preview.audit.is_none());
    let file = h.home.path().join("automations/vote/automation.yaml");
    assert_eq!(std::fs::read_to_string(&file).expect("read"), VOTE, "a preview writes nothing");
    // A file changed since it was shown is refused.
    write(h.home.path(), "automations/vote/automation.yaml", &format!("{VOTE}# by hand\n"));
    let stale = h.e.edit_decision_table("vote", TableChange::Add(r.clone()), Some(&preview.hash), false).await;
    assert!(stale.is_err_and(|e| e.to_string().contains("changed since")));
    let preview = h.e.edit_decision_table("vote", TableChange::Add(r.clone()), None, true).await.expect("previewed");
    let done = h.e.edit_decision_table("vote", TableChange::Add(r.clone()), Some(&preview.hash), false).await.expect("added");
    assert!(done.audit.is_some());
    assert_eq!(h.e.registry().automations["vote"].spec.decision_table, std::slice::from_ref(&r), "reloaded");
    // Not a row Hangar can match, or an action that does not exist: refused before anything is written.
    let bad = h.e.edit_decision_table("vote", TableChange::Add(row(Outcome::Hold, &["The"], None, "x")), None, true).await;
    assert!(bad.is_err_and(|e| e.to_string().contains("not a word Hangar matches")));
    let unknown = h.e.edit_decision_table("vote", TableChange::Add(row(Outcome::Hold, &["vote"], Some("post"), "x")), None, true).await;
    assert!(unknown.is_err_and(|e| e.to_string().contains("not an action")));
    // Removed only as it was shown.
    let other = row(Outcome::Tell, &["other"], None, "Something else.");
    assert!(h.e.edit_decision_table("vote", TableChange::Remove(0, other), None, true).await.is_err());
    let preview = h.e.edit_decision_table("vote", TableChange::Remove(0, r.clone()), None, true).await.expect("previewed");
    h.e.edit_decision_table("vote", TableChange::Remove(0, r), Some(&preview.hash), false).await.expect("removed");
    assert_eq!(std::fs::read_to_string(&file).expect("read"), format!("{VOTE}# by hand\n"), "the file as the owner left it");
    let audit = h.e.store().list_audit(Default::default()).await.expect("audit");
    assert!(audit.iter().any(|a| a.action == "decision_table.added") && audit.iter().any(|a| a.action == "decision_table.removed"));
}

#[tokio::test]
async fn a_rejected_draft_a_run_was_given_becomes_a_hold_row_with_the_words_that_made_it_alike() {
    let h = harness("name: Vote\ninputs: [{ name: rc }]\npermissions: { default: approve }\n");
    let id = start(&h, "[VOTE] Release Lumen 3.1.4rc2", logged(&h)).await;
    finish(&h, &id).await;
    let d = h.e.store().list_drafts(DraftFilter::default()).await.expect("drafts").remove(0);
    h.e.reject_draft(&d.id, Some("Never vote +1 before the\nchecksums are verified".into())).await.expect("rejected");
    let id = start(&h, "[VOTE] Release Lumen 3.2.0rc1", json!({ "summary": "ok", "outcome": "ok" })).await;
    let run = finish(&h, &id).await;
    let source = run.context.precedents.clone().expect("looked").remove(0);
    let rule = h.e.rule_from_precedent(&run.id, &source).await.expect("a rule");
    assert_eq!(rule.row.outcome, Outcome::Hold);
    assert_eq!(rule.row.action.as_deref(), Some("log"));
    assert_eq!(rule.row.from.as_deref(), Some(source.as_str()));
    assert_eq!(rule.row.words, "Never vote +1 before the checksums are verified", "one line");
    assert!(rule.row.about.contains(&"lumen".to_string()) && rule.row.about.contains(&"release".to_string()), "{:?}", rule.row.about);
    assert!(!rule.row.about.contains(&"vote".to_string()), "the automation's own name is in every title: {:?}", rule.row.about);
    assert!(rule.words.starts_with(&rule.row.about), "the words it names come first: {:?}", rule.words);
    assert!(rule.actions.contains(&"log".to_string()));
    assert!(rule.row.validate().is_empty(), "{:?}", rule.row.validate());
    // Only a decision the run was given.
    assert!(h.e.rule_from_precedent(&run.id, "signal:nothing").await.is_err());
}

#[tokio::test]
async fn a_long_reason_makes_a_row_within_the_limit() {
    let h = harness("name: Vote\ninputs: [{ name: rc }]\npermissions: { default: approve }\n");
    let id = start(&h, "[VOTE] Release Lumen 3.1.4rc2", logged(&h)).await;
    finish(&h, &id).await;
    let d = h.e.store().list_drafts(DraftFilter::default()).await.expect("drafts").remove(0);
    h.e.reject_draft(&d.id, Some(format!("Not yet: {}", "verify the checksums ".repeat(30)))).await.expect("rejected");
    let id = start(&h, "[VOTE] Release Lumen 3.2.0rc1", json!({ "summary": "ok", "outcome": "ok" })).await;
    let run = finish(&h, &id).await;
    let source = run.context.precedents.clone().expect("looked").remove(0);
    let rule = h.e.rule_from_precedent(&run.id, &source).await.expect("a rule");
    assert!(rule.row.words.chars().count() <= hangar_core::decision_table::MAX_WORDS);
    assert!(rule.row.validate().is_empty(), "{:?}", rule.row.validate());
}

#[tokio::test]
async fn a_write_needs_the_hash_shown_and_a_decision_is_made_a_rule_once() {
    let h = harness(VOTE);
    let r = Row { from: Some("run:01abc".into()), ..row(Outcome::Tell, &["tarball"], None, "Count the files.") };
    let no_hash = h.e.edit_decision_table("vote", TableChange::Add(r.clone()), None, false).await;
    assert!(no_hash.is_err_and(|e| e.to_string().contains("send the hash")));
    add(&h, r.clone()).await;
    let preview = h.e.edit_decision_table("vote", TableChange::Add(r.clone()), None, true).await;
    assert!(preview.is_err_and(|e| matches!(e, hangar_engine::EngineError::Conflict(m) if m.contains("a rule already"))));
    // A row naming an action that is not defined is a problem of the automation, said plainly.
    write(
        h.home.path(),
        "automations/vote/automation.yaml",
        &format!("{VOTE}decision_table:\n  - about: [vote]\n    action: post\n    outcome: hold\n    words: x\n"),
    );
    h.e.reload();
    assert!(
        h.e.registry().problems.iter().any(|p| p.message.contains("decision_table row 1 names action `post`")),
        "{:?}",
        h.e.registry().problems
    );
}

#[tokio::test]
async fn a_dropped_item_makes_a_tell_row_and_a_decision_gone_since_makes_none() {
    let h = harness("name: Vote\ninputs: [{ name: rc }]\npermissions: { default: approve }\n");
    let id = start(&h, "[VOTE] Release Lumen 3.1.4rc2", json!({ "summary": "ok", "outcome": "ok" })).await;
    let first = finish(&h, &id).await;
    let item =
        h.e.create_item(hangar_engine::items::NewItem {
            title: "Check the Lumen release KEYS".into(),
            run_id: Some(first.id.clone()),
            ..Default::default()
        })
        .await
        .expect("item");
    let drop: hangar_core::model::ItemPatch =
        serde_json::from_value(json!({ "status": "dropped", "drop_reason": "CI checks the KEYS already" })).expect("patch");
    h.e.patch_item(&item.id, drop).await.expect("dropped");
    let id = start(&h, "[VOTE] Release Lumen 3.2.0rc1", json!({ "summary": "ok", "outcome": "ok" })).await;
    let run = finish(&h, &id).await;
    let source = run.context.precedents.clone().expect("looked").remove(0);
    let rule = h.e.rule_from_precedent(&run.id, &source).await.expect("a rule");
    assert_eq!((rule.row.outcome, rule.row.action.as_deref()), (Outcome::Tell, None), "no draft to hold: the run is told");
    h.e.delete_item(&item.id).await.expect("deleted");
    let gone = h.e.rule_from_precedent(&run.id, &source).await;
    assert!(gone.is_err_and(|e| e.to_string().contains("no longer kept")));
}

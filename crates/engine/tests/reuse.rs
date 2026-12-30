//! Answer reuse (`reuse_answers`): a manual run asked exactly what an earlier one was, while nothing that
//! run could read has changed, gets its answer at once; anything it could read changing, another question,
//! Run fresh, an earlier run that left more than an answer, or an automation that can do more than answer
//! means a new run.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use hangar_core::enums::RunStatus;
use hangar_core::model::Run;
use hangar_engine::executor::{Executors, ScriptedExecutor};
use hangar_engine::notify::RecordingNotifier;
use hangar_engine::runner::StartRun;
use hangar_engine::{Clock, Engine};
use hangar_store::Store;
use serde_json::{Map, Value, json};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
    std::fs::write(p, text).expect("write");
}

const ASK: &str = "name: Ask\ninputs: [{ name: question, required: true }]\nknowledge: [notes]\n";

struct H {
    home: tempfile::TempDir,
    notes: tempfile::TempDir,
    e: Engine,
    exec: ScriptedExecutor,
    /// The engine's clock, moved only by the test.
    clock: Clock,
}

/// A home whose automation `ask` answers questions from the lookup pack `notes`, defined by `file`.
fn harness(file: &str) -> H {
    let home = tempfile::tempdir().expect("tempdir");
    let notes = tempfile::tempdir().expect("notes");
    let (r, n) = (home.path(), notes.path());
    // Only a home whose runs read nothing beyond what the print covers reuses an answer.
    write(r, "hangar.yaml", "notifications: false\nclaude_binary: sh\nreads: granted\n");
    write(n, "guide.md", "# Signing in\nThe sign-in code is valid for 30 seconds.\n");
    write(
        r,
        "knowledge/notes/knowledge.yaml",
        &format!("name: Notes\nsources: [{{ type: dir, path: {} }}]\naccess: lookup\n", n.display()),
    );
    write(r, "connectors.yaml", "ops:\n  name: Ops\n  levels:\n    read: [mcp__ops__list]\n");
    write(r, "automations/ask/automation.yaml", file);
    // Each call waits for a release, given only once the test knows a tool runs: an answer queued for a run that
    // reused one would be taken by the next.
    let exec = ScriptedExecutor::holding();
    let clock = Clock::manual();
    let e = Engine::builder(r)
        .store(Store::in_memory().expect("store"))
        .executors(Executors::default().with("claude", Arc::new(exec.clone())))
        .notifier(Arc::new(RecordingNotifier::default()))
        .clock(clock.clone())
        .build()
        .expect("engine");
    assert!(e.registry().problems.is_empty(), "{:#?}", e.registry().problems);
    H { home, notes, e, exec, clock }
}

async fn settle(e: &Engine, id: &str) -> Run {
    for _ in 0..3000 {
        let r = e.store().get_run(id).await.expect("run");
        if r.status.is_terminal() && !e.is_active(id) {
            return r;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("run {id} did not finish");
}

fn asking(q: &str) -> StartRun {
    let mut inputs = Map::new();
    inputs.insert("question".into(), Value::String(q.into()));
    StartRun { via: Some("ui"), ..StartRun::manual(inputs) }
}

/// Ask `q`: the run as it ended, and whether an AI tool ran for it. When one runs, it answers `answer`.
async fn ask(h: &H, req: StartRun, answer: Value) -> (Run, bool) {
    let before = h.exec.requests().len();
    let started = h.e.start_run("ask", req).await.expect("starts");
    let ran = !started.status.is_terminal();
    if ran {
        h.exec.push_json(answer);
        h.exec.release();
    }
    let run = settle(&h.e, &started.id).await;
    assert_eq!(h.exec.requests().len() > before, ran, "a tool ran exactly when the run did not end as it started");
    (run, ran)
}

fn says(text: &str) -> Value {
    json!({ "summary": text, "outcome": "ok" })
}

#[tokio::test]
async fn the_same_question_while_nothing_changed_gets_the_earlier_answer_at_no_cost() {
    let h = harness(ASK);
    let (first, ran) = ask(&h, asking("How long is the sign-in code valid?"), says("30 seconds.")).await;
    assert!(ran);
    assert_eq!(first.status, RunStatus::Succeeded, "{:?}", first.error);
    assert!(first.context.answer_key.is_some(), "a run that only answers can give its answer later");

    let started = h.e.start_run("ask", asking("How long is the sign-in code valid?")).await.expect("starts");
    // Answered as it starts: the app and the CLI show it at once.
    assert_eq!(started.status, RunStatus::Succeeded);
    let from = started.context.reused_from.clone().expect("reused");
    assert_eq!(from.run, first.id);
    assert_eq!(from.cost_usd, first.cost_usd);
    assert!(started.summary.is_some() && started.summary == first.summary);
    assert_eq!(started.cost_usd, Some(0.0));
    assert!(started.context.answer_key.is_none(), "a reused answer is never a source itself");
    assert_eq!(h.exec.requests().len(), 1, "no AI tool ran for it");
    let stored = h.e.store().get_run(&started.id).await.expect("saved");
    assert_eq!(stored.context.reused_from.map(|f| f.run), Some(first.id.clone()));
    let audit = h.e.store().list_audit(Default::default()).await.expect("audit");
    assert!(
        audit.iter().any(|a| a.action == "run.finished"
            && a.subject == format!("run:{}", started.id)
            && a.detail["reused_from"] == first.id.as_str())
    );

    // Another question is asked anew.
    let (other, ran) = ask(&h, asking("Where is it written?"), says("state/auth-code")).await;
    assert!(ran && other.context.reused_from.is_none());
}

#[tokio::test]
async fn a_change_to_what_it_could_read_or_to_its_definition_asks_again() {
    let h = harness(ASK);
    let q = "How long is the sign-in code valid?";
    let (first, _) = ask(&h, asking(q), says("30 seconds.")).await;

    // The pack's text changed: asked again, and that run's answer is the one reused next.
    write(h.notes.path(), "guide.md", "# Signing in\nThe sign-in code is valid for 60 seconds.\n");
    h.e.reindex_pack("notes").await.expect("reindexed");
    let (second, ran) = ask(&h, asking(q), says("60 seconds.")).await;
    assert!(ran && second.context.reused_from.is_none(), "the knowledge changed");
    let (third, ran) = ask(&h, asking(q), says("unused")).await;
    assert!(!ran);
    assert_eq!(third.context.reused_from.map(|f| f.run), Some(second.id.clone()));
    assert_ne!(first.context.answer_key, second.context.answer_key);

    // Another file of the pack changed: a run could have found it, so it is asked again.
    write(h.notes.path(), "other.md", "# Elsewhere\nUnrelated.\n");
    h.e.reindex_pack("notes").await.expect("reindexed");
    let (again, ran) = ask(&h, asking(q), says("60 seconds.")).await;
    assert!(ran && again.context.reused_from.is_none(), "anything in the pack may be searched");
    // The section changed and changed back: a run is shown when it changed, so it is asked again.
    write(h.notes.path(), "guide.md", "# Signing in\nThe sign-in code is valid for 90 seconds.\n");
    h.e.reindex_pack("notes").await.expect("reindexed");
    write(h.notes.path(), "guide.md", "# Signing in\nThe sign-in code is valid for 60 seconds.\n");
    h.e.reindex_pack("notes").await.expect("reindexed");
    let (back, ran) = ask(&h, asking(q), says("60 seconds.")).await;
    assert!(ran && back.context.reused_from.is_none(), "the same text, changed at another generation");

    // The definition changed (a step): asked again.
    write(h.home.path(), "automations/ask/automation.yaml", &format!("{ASK}steps: [{{ title: Cite the section }}]\n"));
    h.e.reload();
    let (fourth, ran) = ask(&h, asking(q), says("60 seconds, see Signing in.")).await;
    assert!(ran && fourth.context.reused_from.is_none(), "its definition changed");
}

#[tokio::test]
async fn run_fresh_asks_again_and_its_answer_is_the_one_given_next() {
    let h = harness(ASK);
    let q = "How long is the sign-in code valid?";
    ask(&h, asking(q), says("30 seconds.")).await;
    let mut fresh = asking(q);
    fresh.context.fresh = true;
    let (second, ran) = ask(&h, fresh, says("Thirty seconds, then a new code is needed.")).await;
    assert!(ran && second.context.reused_from.is_none() && second.context.fresh);
    let (third, ran) = ask(&h, asking(q), says("unused")).await;
    assert!(!ran);
    assert_eq!(third.context.reused_from.map(|f| f.run), Some(second.id), "the newest answer");
}

#[tokio::test]
async fn a_run_that_left_more_than_an_answer_never_gives_it_again() {
    let h = harness(ASK);
    let q = "How long is the sign-in code valid?";
    let with_item = json!({ "summary": "30 seconds.", "outcome": "ok",
        "action_items": [{ "title": "Check the code length", "priority": "optional", "owner": "me" }] });
    let (first, _) = ask(&h, asking(q), with_item).await;
    assert_eq!(first.status, RunStatus::Succeeded, "{:?}", first.error);
    let (second, ran) = ask(&h, asking(q), says("30 seconds.")).await;
    assert!(ran && second.context.reused_from.is_none(), "the earlier run left an action item");
    let findings = json!({ "summary": "30 seconds.", "outcome": "findings",
        "findings": [{ "severity": "issue", "title": "The code is short-lived" }] });
    let (third, ran) = ask(
        &h,
        {
            let mut r = asking(q);
            r.context.fresh = true;
            r
        },
        findings,
    )
    .await;
    assert!(ran && !third.findings.is_empty(), "{:?} {:?}", third.status, third.error);
    let (fourth, ran) = ask(&h, asking(q), says("unused")).await;
    assert!(!ran, "an earlier run that only answered is still found");
    assert_eq!(fourth.context.reused_from.map(|f| f.run), Some(second.id), "past the one with a finding");
}

#[tokio::test]
async fn an_automation_that_opts_out_or_can_do_more_than_answer_always_runs() {
    for (file, why) in [
        (format!("{ASK}reuse_answers: false\n"), "reuse_answers: false"),
        (format!("{ASK}capabilities: {{ connectors: {{ ops: read }} }}\n"), "a connector's data can change"),
        (format!("{ASK}capabilities: {{ network: [example.org] }}\n"), "it can reach a host"),
    ] {
        let h = harness(&file);
        let q = "How long is the sign-in code valid?";
        let (first, _) = ask(&h, asking(q), says("30 seconds.")).await;
        assert!(first.context.answer_key.is_none(), "{why}");
        let (second, ran) = ask(&h, asking(q), says("30 seconds.")).await;
        assert!(ran && second.context.reused_from.is_none(), "{why}");
    }
}

#[tokio::test]
async fn only_a_manual_run_reuses_and_a_retry_or_run_with_never_does() {
    let h = harness(ASK);
    let q = "How long is the sign-in code valid?";
    let (first, _) = ask(&h, asking(q), says("30 seconds.")).await;
    // A note for this run only: asked anew.
    let mut noted = asking(q);
    noted.context.note = Some("Cite the file".into());
    let (second, ran) = ask(&h, noted, says("30 seconds (guide.md).")).await;
    assert!(ran && second.context.reused_from.is_none() && second.context.answer_key.is_none());
    // Run with another model.
    let mut other = asking(q);
    other.model = Some("haiku".into());
    let (third, ran) = ask(&h, other, says("30 seconds.")).await;
    assert!(ran && third.context.reused_from.is_none());
    // A Retry of the first.
    let retried = h.e.retry_run(&first.id).await.expect("retried");
    assert!(!retried.status.is_terminal(), "a retry runs");
    h.exec.push_json(says("30 seconds."));
    h.exec.release();
    let retried = settle(&h.e, &retried.id).await;
    assert!(retried.context.reused_from.is_none() && retried.context.answer_key.is_none());
    // The owner wanted another answer: the first is never given again.
    let (after, ran) = ask(&h, asking(q), says("30 seconds.")).await;
    assert!(ran && after.context.reused_from.is_none(), "the retried run is not given again");
    // A run that tripped is never given again either, however its hold was recorded.
    h.e.store()
        .audit(hangar_core::model::AuditEntry::new("hangar", "run.tripped", format!("run:{}", after.id), json!({})))
        .await
        .expect("audit");
    let (later, ran) = ask(&h, asking(q), says("30 seconds.")).await;
    assert!(ran && later.context.reused_from.is_none(), "a tripped run's answer is not given again");
}

#[tokio::test]
async fn a_home_on_open_reads_never_reuses_an_answer() {
    let h = harness(ASK);
    write(h.home.path(), "hangar.yaml", "notifications: false\nclaude_binary: sh\n");
    h.e.reload();
    let q = "How long is the sign-in code valid?";
    let (first, _) = ask(&h, asking(q), says("30 seconds.")).await;
    assert!(first.context.answer_key.is_none(), "a run may read files no print covers");
    let (second, ran) = ask(&h, asking(q), says("30 seconds.")).await;
    assert!(ran && second.context.reused_from.is_none() && second.context.answer_key.is_none());
}

#[tokio::test]
async fn an_answer_from_another_day_is_never_given_again() {
    let h = harness(ASK);
    let q = "How long is the sign-in code valid?";
    let (first, _) = ask(&h, asking(q), says("30 seconds.")).await;
    let (same_day, ran) = ask(&h, asking(q), says("unused")).await;
    assert!(!ran && same_day.context.reused_from.map(|f| f.run) == Some(first.id.clone()));
    // Two days on, whatever the clocks do around midnight: the answer may depend on today's date.
    h.clock.advance(Duration::from_secs(2 * 24 * 60 * 60));
    let (later, ran) = ask(&h, asking(q), says("30 seconds.")).await;
    assert!(ran && later.context.reused_from.is_none(), "another day");
    assert_ne!(later.context.answer_key, first.context.answer_key);
}

#[tokio::test]
async fn a_rerun_or_a_draft_keeps_an_answer_from_being_given_again() {
    let h = harness(ASK);
    let q = "How long is the sign-in code valid?";
    let (first, _) = ask(&h, asking(q), says("30 seconds.")).await;
    // Re-run… with a note: the owner wanted more than that answer.
    let rerun = h.e.rerun(&first.id, vec![], Some("Name the file".into()), None).await.expect("re-run");
    h.exec.push_json(says("30 seconds (guide.md)."));
    h.exec.release();
    settle(&h.e, &rerun.id).await;
    let (after, ran) = ask(&h, asking(q), says("30 seconds.")).await;
    assert!(ran && after.context.reused_from.is_none(), "a re-run source is not given again");
    // A run that proposed a draft (refused here: no such action) left more than an answer.
    let drafted = json!({ "summary": "30 seconds.", "outcome": "ok", "drafts": [{ "action": "reply", "body": "It is 30 seconds." }] });
    let (with_draft, ran) = ask(
        &h,
        {
            let mut r = asking("Is it 30 seconds?");
            r.context.fresh = true;
            r
        },
        drafted,
    )
    .await;
    assert!(ran && with_draft.context.answer_key.is_some());
    let (next, ran) = ask(&h, asking("Is it 30 seconds?"), says("Yes.")).await;
    assert!(ran && next.context.reused_from.is_none(), "an earlier run with a draft is not given again");
}

#[tokio::test]
async fn a_changed_file_in_a_folder_it_reads_directly_asks_again() {
    let h = harness(ASK);
    write(
        h.home.path(),
        "knowledge/notes/knowledge.yaml",
        &format!("name: Notes\nsources: [{{ type: dir, path: {} }}]\naccess: paths\n", h.notes.path().display()),
    );
    h.e.reload();
    assert!(h.e.registry().problems.is_empty(), "{:#?}", h.e.registry().problems);
    let q = "How long is the sign-in code valid?";
    let (first, ran) = ask(&h, asking(q), says("30 seconds.")).await;
    assert!(ran && first.context.answer_key.is_some(), "{:?}", first.context.print_note);
    let (second, ran) = ask(&h, asking(q), says("unused")).await;
    assert!(!ran && second.context.reused_from.is_some(), "nothing in the folder changed");
    write(h.notes.path(), "guide.md", "# Signing in\nThe sign-in code is valid for 60 seconds.\n");
    let (third, ran) = ask(&h, asking(q), says("60 seconds.")).await;
    assert!(ran && third.context.reused_from.is_none(), "a file it may read changed");
}

#[tokio::test]
async fn a_new_decision_of_the_owners_on_a_similar_case_asks_again() {
    let h = harness(ASK);
    let q = "How long is the sign-in code valid?";
    let (first, _) = ask(&h, asking(q), says("30 seconds.")).await;
    assert_eq!(first.context.precedents, Some(vec![]));
    // The owner drops an item of another run, saying why, on something like this question.
    let (other, _) = ask(&h, asking("Is the sign-in code valid offline?"), says("No.")).await;
    let item =
        h.e.create_item(hangar_engine::items::NewItem {
            title: "Check the sign-in code valid window".into(),
            run_id: Some(other.id.clone()),
            ..Default::default()
        })
        .await
        .expect("item");
    let drop: hangar_core::model::ItemPatch =
        serde_json::from_value(json!({ "status": "dropped", "drop_reason": "The window is in the security guide, not the notes" }))
            .expect("patch");
    h.e.patch_item(&item.id, drop).await.expect("dropped");
    // The same question now comes with that decision: a new prompt, so asked again.
    let (again, ran) = ask(&h, asking(q), says("30 seconds, per the security guide.")).await;
    assert!(ran && again.context.reused_from.is_none(), "it is given a decision the earlier answer never saw");
    assert_eq!(again.context.precedents.as_ref().map(Vec::len), Some(1));
    assert_ne!(first.context.answer_key, again.context.answer_key);
    let (third, ran) = ask(&h, asking(q), says("unused")).await;
    assert!(!ran);
    assert_eq!(third.context.reused_from.map(|f| f.run), Some(again.id));
}

#[tokio::test]
async fn a_new_row_of_the_decision_table_for_the_question_asks_again() {
    let h = harness(ASK);
    let q = "How long is the sign-in code valid?";
    let (first, _) = ask(&h, asking(q), says("30 seconds.")).await;
    let row = hangar_core::decision_table::Row {
        about: vec!["sign".into(), "code".into()],
        action: None,
        outcome: hangar_core::decision_table::Outcome::Tell,
        words: "Quote the file and line the answer comes from.".into(),
        from: None,
    };
    let change = hangar_engine::decision_table::TableChange::Add(row);
    let preview = h.e.edit_decision_table("ask", change.clone(), None, true).await.expect("previewed");
    h.e.edit_decision_table("ask", change, Some(&preview.hash), false).await.expect("added");
    let (again, ran) = ask(&h, asking(q), says("30 seconds (guide.md, line 2).")).await;
    assert!(ran && again.context.reused_from.is_none(), "a rule the earlier answer was never told");
    assert_ne!(first.context.answer_key, again.context.answer_key);
    assert_eq!(again.context.table.as_ref().map(Vec::len), Some(1));
    let (third, ran) = ask(&h, asking(q), says("unused")).await;
    assert!(!ran);
    assert_eq!(third.context.reused_from.map(|f| f.run), Some(again.id));
}

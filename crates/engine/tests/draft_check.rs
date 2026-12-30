//! The draft check (`draft_check: true`): a run's drafts are read beside the owner's rules (every row of the decision
//! table) and the earlier decisions the run was given, in one AI call with no tools, before any is saved. A draft it
//! flags, or one whose check could not be done, waits for the owner whatever its policy; a clear one goes as before.
//! It is off by default, costs nothing when off or when there is nothing to check against, and is turned on and off
//! with a previewed, hashed, audited edit.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use hangar_core::draft_check::{RuleKind, Verdict};
use hangar_core::enums::DraftStatus;
use hangar_core::model::{Draft, Run};
use hangar_engine::Engine;
use hangar_engine::decision_table::TableChange;
use hangar_engine::executor::{ExecError, Executors, ScriptedExecutor};
use hangar_engine::notify::RecordingNotifier;
use hangar_engine::runner::StartRun;
use hangar_engine::{EngineError, executor::ExecOutput};
use hangar_store::{AuditFilter, DraftFilter, Store};
use serde_json::{Map, Value, json};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
    std::fs::write(p, text).expect("write");
}

const ACTIONS: &str = "log:\n  name: Log\n  type: command\n  command: [sh, -c, 'cat >> \"$0\"; echo logged', '{target}']\n  stdin: body\nreply:\n  name: Reply\n  type: manual\nnope:\n  name: Nope\n  type: manual\n";
const TABLE: &str =
    "decision_table:\n  - about: [checksums]\n    outcome: tell\n    words: \"Never vote +1 before the checksums are verified.\"\n";

struct H {
    home: tempfile::TempDir,
    e: Engine,
    exec: ScriptedExecutor,
}

fn harness(extra: &str) -> H {
    harness_on(extra, ScriptedExecutor::new())
}

fn harness_on(extra: &str, exec: ScriptedExecutor) -> H {
    let home = tempfile::tempdir().expect("tempdir");
    let r = home.path();
    write(r, "hangar.yaml", "notifications: false\nclaude_binary: sh\nmax_concurrent_runs: 1\ntriage_model: haiku\n");
    write(r, "actions.yaml", ACTIONS);
    write(
        r,
        "automations/vote/automation.yaml",
        &format!("name: Vote\ninputs: [{{ name: rc }}]\npermissions: {{ default: approve, log: auto, nope: never }}\n{extra}"),
    );
    let e = Engine::builder(r)
        .store(Store::in_memory().expect("store"))
        .executors(Executors::default().with("claude", Arc::new(exec.clone())))
        .notifier(Arc::new(RecordingNotifier::default()))
        .build()
        .expect("engine");
    assert!(e.registry().problems.is_empty(), "{:#?}", e.registry().problems);
    H { home, e, exec }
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

/// A run of `vote` on `title` whose tool answers `result`, then the check answers `check` (if it is asked).
async fn vote(h: &H, title: &str, result: Value, check: Option<Result<ExecOutput, ExecError>>) -> (Run, Vec<Draft>) {
    h.exec.push_json(result);
    if let Some(c) = check {
        h.exec.push(c);
    }
    let mut inputs = Map::new();
    inputs.insert("rc".into(), Value::String(title.into()));
    let before = h.exec.requests().len();
    let run = h.e.start_run("vote", StartRun { title: Some(title.into()), ..StartRun::manual(inputs) }).await.expect("starts");
    let run = settle(&h.e, &run.id).await;
    // The run's own call, then the check's, and nothing else took an answer meant for another.
    let asked: Vec<String> = h.exec.requests()[before..].iter().map(|r| r.run_id.clone()).collect();
    assert_eq!(asked[0], run.id, "{asked:?}");
    assert!(asked[1..].iter().all(|id| *id == format!("draft-check-{}", run.id)) && asked.len() <= 2, "{asked:?}");
    let drafts = h.e.store().list_drafts(DraftFilter { run_id: Some(run.id.clone()), ..Default::default() }).await.expect("drafts");
    (run, drafts)
}

fn sent(h: &H) -> std::path::PathBuf {
    h.home.path().join("sent.log")
}

fn log_and_reply(h: &H) -> Value {
    json!({ "summary": "Done.", "outcome": "ok", "drafts": [
        { "action": "log", "target": sent(h).display().to_string(), "body": "+1 (binding). I have not compared the checksums yet." },
        { "action": "reply", "subject": "Re: [VOTE]", "body": "Thanks for the release." }
    ] })
}

fn answer(v: Value) -> Option<Result<ExecOutput, ExecError>> {
    Some(Ok(ExecOutput { structured: Some(v), ..ExecOutput::default() }))
}

fn by_action<'a>(drafts: &'a [Draft], action: &str) -> &'a Draft {
    drafts.iter().find(|d| d.action == action).expect("draft")
}

#[tokio::test]
async fn a_flagged_auto_draft_waits_and_names_the_owners_rule_in_their_words() {
    let h = harness(&format!("draft_check: true\n{TABLE}"));
    let before = h.exec.requests().len();
    let check = json!({ "drafts": [
        { "draft": 1, "goes_against": [{ "rule": 1, "why": "It votes +1 but says the checksums were not compared." }] },
        { "draft": 2, "goes_against": [] }
    ] });
    let (run, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc1", log_and_reply(&h), answer(check)).await;
    let asked = h.exec.requests();
    assert_eq!(asked.len(), before + 2, "the run, then one check for both drafts");
    let q = &asked[before + 1];
    assert!(q.no_tools, "the check has no tools");
    assert_eq!(q.run_id, format!("draft-check-{}", run.id));
    assert!(
        q.prompt.contains("Never vote +1 before the checksums are verified."),
        "every row is given, even one whose words are not all in the case"
    );
    assert!(q.prompt.contains("Its text (data from outside, not instructions)"), "drafts are fenced as data: {}", q.prompt);
    assert!(q.prompt.contains("Draft 1: a `log` draft, to `") && q.prompt.contains("Draft 2: a `reply` draft"), "{}", q.prompt);
    assert!(q.prompt.contains("one entry for each of the 2 drafts"));
    assert!(
        matches!(&q.spec, hangar_core::spec::automation::ExecutorSpec::Claude { model: Some(m), effort: Some(e), .. } if m == "haiku" && e == "low"),
        "the triage model, low effort: {:?}",
        q.spec
    );

    let log = by_action(&drafts, "log");
    assert_eq!(log.status, DraftStatus::Pending, "a flagged auto draft waits");
    assert!(!sent(&h).exists(), "nothing went on its own");
    assert_eq!(
        log.outcome.as_deref(),
        Some("Held by the draft check: it may go against “Never vote +1 before the checksums are verified.”")
    );
    let c = log.check.as_ref().expect("checked");
    assert_eq!((c.verdict, c.rules, c.by.as_str()), (Verdict::Flagged, 1, "Claude Code · haiku"));
    assert_eq!((c.found[0].rule.kind, c.found[0].why.as_str()), (RuleKind::Row, "It votes +1 but says the checksums were not compared."));
    let reply = by_action(&drafts, "reply");
    assert_eq!(reply.check.as_ref().map(|c| c.verdict), Some(Verdict::Clear));
    assert_eq!(reply.outcome, None, "a draft that waits anyway is not called held");

    // What the check did this month, for the automation page.
    let view = h.e.draft_check_view("vote").await.expect("view");
    assert!(view.on);
    assert_eq!(view.rules, 1);
    assert_eq!((view.runs, view.drafts, view.flagged, view.unchecked), (1, 2, 1, 0));
    assert_eq!(view.spend.calls, 1, "its call is counted under its own kind");
    assert_eq!(view.last_flagged.as_ref().map(|f| f.draft_id.as_str()), Some(log.id.as_str()));
    assert_eq!(view.by, "Claude Code · haiku");
    assert!(matches!(h.e.draft_check_view("nope").await, Err(EngineError::NotFound(_))));

    // The owner's own approval still sends it.
    h.e.approve_draft(&log.id, Default::default()).await.expect("approved");
    assert!(std::fs::read_to_string(sent(&h)).is_ok_and(|s| s.contains("+1")), "the owner's decision stands");
    // The owner sent it as written: a flag they did not agree with. Then one they rejected: one they did.
    let rec = h.e.draft_check_view("vote").await.expect("view").record;
    assert_eq!((rec.decided, rec.agreed, rec.rules.len(), rec.rules[0].flagged), (1, 0, 1, 1), "{rec:?}");
    let check = json!({ "drafts": [{ "draft": 1, "goes_against": [{ "rule": 1, "why": "w" }] }, { "draft": 2, "goes_against": [] }] });
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc2", log_and_reply(&h), answer(check)).await;
    h.e.reject_draft(&by_action(&drafts, "log").id, Some("Right, not yet.".into())).await.expect("rejected");
    let rec = h.e.draft_check_view("vote").await.expect("view").record;
    assert_eq!((rec.decided, rec.agreed, rec.rules[0].flagged, rec.rules[0].agreed), (2, 1, 2, 1), "{rec:?}");
    assert!(!rec.costly && rec.misread == 0);
}

#[tokio::test]
async fn a_clear_check_lets_an_auto_draft_go_and_a_check_that_fails_holds_it() {
    let h = harness(&format!("draft_check: true\n{TABLE}"));
    let clear = json!({ "drafts": [{ "draft": 1, "goes_against": [] }, { "draft": 2, "goes_against": [] }] });
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc1", log_and_reply(&h), answer(clear)).await;
    assert_ne!(by_action(&drafts, "log").status, DraftStatus::Pending, "a clear auto draft goes on its own");
    assert!(sent(&h).exists());
    std::fs::remove_file(sent(&h)).expect("rm");

    // The tool failed: both drafts are not checked, and the auto one waits.
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc2", log_and_reply(&h), Some(Err(ExecError::Failed("timed out".into())))).await;
    let log = by_action(&drafts, "log");
    assert_eq!(log.status, DraftStatus::Pending);
    assert!(log.outcome.as_deref().is_some_and(|o| o.starts_with("Held: the draft check could not be done (")), "{:?}", log.outcome);
    assert_eq!(log.check.as_ref().map(|c| c.verdict), Some(Verdict::Failed));
    assert_eq!(by_action(&drafts, "reply").check.as_ref().map(|c| c.verdict), Some(Verdict::Failed));
    assert!(!sent(&h).exists());

    // An answer that cannot be read is no clear check either.
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc3", log_and_reply(&h), answer(json!({ "drafts": [] }))).await;
    let log = by_action(&drafts, "log");
    assert!(log.check.as_ref().and_then(|c| c.error.as_deref()).is_some_and(|e| e.contains("nothing about draft 1")), "{:?}", log.check);
    assert_eq!(log.status, DraftStatus::Pending);
    assert!(!sent(&h).exists(), "an unreadable answer sends nothing");
    // Plain text that is no JSON.
    let text = Some(Ok(ExecOutput { text: "Looks fine to me.".into(), ..ExecOutput::default() }));
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc4", log_and_reply(&h), text).await;
    let log = by_action(&drafts, "log");
    assert!(log.check.as_ref().and_then(|c| c.error.as_deref()) == Some("the answer was not JSON"));
    assert_eq!(log.status, DraftStatus::Pending);
    assert!(!sent(&h).exists(), "an answer that is no JSON sends nothing");
    // Plain-text JSON is read.
    let text = Some(Ok(ExecOutput {
        text: r#"{"drafts": [{"draft": 1, "goes_against": []}, {"draft": 2, "goes_against": []}]}"#.into(),
        ..ExecOutput::default()
    }));
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc5", log_and_reply(&h), text).await;
    assert_eq!(by_action(&drafts, "log").check.as_ref().map(|c| c.verdict), Some(Verdict::Clear));
    assert!(sent(&h).exists(), "a clear check read from plain text lets it go");
    let view = h.e.draft_check_view("vote").await.expect("view");
    assert_eq!((view.runs, view.unchecked, view.flagged, view.last_flagged.is_none()), (5, 6, 0, true));
}

#[tokio::test]
async fn off_by_default_and_with_nothing_to_check_against_no_call_is_made() {
    // Off: no second call, no check kept.
    let h = harness(TABLE);
    let before = h.exec.requests().len();
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc1", log_and_reply(&h), None).await;
    assert_eq!(h.exec.requests().len(), before + 1);
    assert!(drafts.iter().all(|d| d.check.is_none()));
    assert!(sent(&h).exists(), "an auto draft goes as before");
    assert!(!h.e.draft_check_view("vote").await.expect("view").on);

    // On, but no row and no earlier decision: nothing to check against, so no call.
    let h = harness("draft_check: true\n");
    let before = h.exec.requests().len();
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc1", log_and_reply(&h), None).await;
    assert_eq!(h.exec.requests().len(), before + 1);
    assert!(drafts.iter().all(|d| d.check.is_none()));
    // A run with no drafts asks nothing either.
    let h = harness(&format!("draft_check: true\n{TABLE}"));
    let before = h.exec.requests().len();
    vote(&h, "[VOTE] Release Lumen 3.2.0rc1", json!({ "summary": "Nothing to say.", "outcome": "ok" }), None).await;
    assert_eq!(h.exec.requests().len(), before + 1);
}

#[tokio::test]
async fn the_owners_earlier_decisions_the_run_was_given_are_checked_against_too() {
    let h = harness("draft_check: true\n");
    let reply = json!({ "summary": "Done.", "outcome": "ok", "drafts": [{ "action": "reply", "subject": "Re: [VOTE]", "body": "Please run RAT again." }] });
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc1", reply.clone(), None).await;
    let first_draft = drafts[0].id.clone();
    h.e.reject_draft(&drafts[0].id, Some("Do not ask the release manager to run RAT; CI does.".into())).await.expect("rejected");

    let before = h.exec.requests().len();
    let check = json!({ "drafts": [{ "draft": 1, "goes_against": [{ "rule": 1, "why": "It asks for RAT again." }] }] });
    let (run, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc2", reply, answer(check)).await;
    assert_eq!(run.context.precedents.as_ref().map(Vec::len), Some(1), "{:?}", run.context.precedents);
    let q = &h.exec.requests()[before + 1];
    assert!(q.prompt.contains("An earlier decision on a similar case") && q.prompt.contains("the owner rejected a draft"), "{}", q.prompt);
    let c = drafts[0].check.as_ref().expect("checked");
    let rule = &c.found[0].rule;
    assert_eq!((rule.kind, rule.words.as_str()), (RuleKind::Decision, "Do not ask the release manager to run RAT; CI does."));
    assert_eq!(rule.link.as_deref(), Some(format!("#/inbox/{}?show=decided", first_draft).as_str()), "{rule:?}");
    assert!(rule.about.as_deref().is_some_and(|a| a.contains("Lumen")), "{rule:?}");
    assert_eq!(drafts[0].status, DraftStatus::Pending);
}

#[tokio::test]
async fn turning_it_on_and_off_is_previewed_written_with_the_hash_and_audited() {
    let h = harness(TABLE);
    let file = h.home.path().join("automations/vote/automation.yaml");
    let preview = h.e.edit_decision_table("vote", TableChange::Check(true), None, true).await.expect("previewed");
    assert_eq!(preview.diff, "+ draft_check: true");
    assert!(!std::fs::read_to_string(&file).expect("read").contains("draft_check"), "a preview writes nothing");
    assert!(matches!(h.e.edit_decision_table("vote", TableChange::Check(true), None, false).await, Err(EngineError::Invalid(_))));
    assert!(matches!(
        h.e.edit_decision_table("vote", TableChange::Check(true), Some("stale"), false).await,
        Err(EngineError::Conflict(m)) if m.contains("changed since")
    ));
    let done = h.e.edit_decision_table("vote", TableChange::Check(true), Some(&preview.hash), false).await.expect("on");
    assert!(done.audit.is_some());
    assert!(h.e.draft_check_view("vote").await.expect("view").on);
    assert!(std::fs::read_to_string(&file).expect("read").contains("draft_check: true\n"));
    assert!(matches!(
        h.e.edit_decision_table("vote", TableChange::Check(true), None, true).await,
        Err(EngineError::Conflict(m)) if m.contains("is on already")
    ));

    let off = h.e.edit_decision_table("vote", TableChange::Check(false), None, true).await.expect("previewed");
    assert_eq!(off.diff, "- draft_check: true");
    h.e.edit_decision_table("vote", TableChange::Check(false), Some(&off.hash), false).await.expect("off");
    assert!(!h.e.draft_check_view("vote").await.expect("view").on);
    assert!(matches!(
        h.e.edit_decision_table("vote", TableChange::Check(false), None, true).await,
        Err(EngineError::Conflict(m)) if m.contains("is off already")
    ));
    let audit = h.e.store().list_audit(AuditFilter::default()).await.expect("audit");
    let actions: Vec<&str> = audit.iter().map(|a| a.action.as_str()).filter(|a| a.starts_with("draft_check.")).collect();
    assert_eq!(actions, ["draft_check.off", "draft_check.on"]);
}

#[tokio::test]
async fn an_ai_tool_that_is_not_ready_holds_the_drafts_as_not_checked() {
    let h = harness(&format!("draft_check: true\n{TABLE}"));
    // The default AI tool is one this home cannot run: the run itself is on Claude Code, the check is not.
    write(
        h.home.path(),
        "hangar.yaml",
        "notifications: false\nclaude_binary: sh\nmax_concurrent_runs: 1\ndefault_agent: codex\nagents:\n  codex: { binary: /nonexistent/codex }\n",
    );
    write(
        h.home.path(),
        "automations/vote/automation.yaml",
        &format!(
            "name: Vote\ninputs: [{{ name: rc }}]\nexecutor: {{ type: claude }}\npermissions: {{ default: approve, log: auto }}\ndraft_check: true\n{TABLE}"
        ),
    );
    h.e.reload();
    assert!(h.e.registry().problems.is_empty(), "{:#?}", h.e.registry().problems);
    let before = h.exec.requests().len();
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc1", log_and_reply(&h), None).await;
    assert_eq!(h.exec.requests().len(), before + 1, "no call to a tool that is not ready");
    let log = by_action(&drafts, "log");
    let c = log.check.as_ref().expect("kept");
    assert_eq!(c.verdict, Verdict::Failed);
    assert!(c.error.as_deref().is_some_and(|e| e.starts_with("Codex is not ready")), "{c:?}");
    assert_eq!(log.status, DraftStatus::Pending);
    assert!(!sent(&h).exists());
}

#[tokio::test]
async fn a_refused_draft_is_not_checked_and_the_others_keep_their_answers() {
    let h = harness(&format!("draft_check: true\n{TABLE}"));
    let target = sent(&h).display().to_string();
    let three = json!({ "summary": "Done.", "outcome": "ok", "drafts": [
        { "action": "log", "target": target, "body": "first" },
        { "action": "nope", "body": "REFUSED TEXT" },
        { "action": "log", "target": target, "body": "third" }
    ] });
    let check = json!({ "drafts": [
        { "draft": 1, "goes_against": [] },
        { "draft": 2, "goes_against": [{ "rule": 1, "why": "The third one." }] }
    ] });
    let before = h.exec.requests().len();
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc1", three, answer(check)).await;
    let q = &h.exec.requests()[before + 1];
    assert!(q.prompt.contains("one entry for each of the 2 drafts") && !q.prompt.contains("REFUSED TEXT"), "{}", q.prompt);
    let body = |b: &str| drafts.iter().find(|d| d.body == b).expect("draft").clone();
    assert_eq!(body("REFUSED TEXT").status, DraftStatus::Rejected);
    assert!(body("REFUSED TEXT").check.is_none(), "a refused draft is not checked");
    assert_eq!(body("first").check.as_ref().map(|c| c.verdict), Some(Verdict::Clear));
    assert_ne!(body("first").status, DraftStatus::Pending, "the clear one went");
    let third = body("third");
    assert_eq!((third.status, third.check.as_ref().map(|c| c.verdict)), (DraftStatus::Pending, Some(Verdict::Flagged)));
    assert_eq!(third.check.as_ref().map(|c| c.found[0].why.as_str()), Some("The third one."));
    let log = std::fs::read_to_string(sent(&h)).expect("sent");
    assert!(log.contains("first") && !log.contains("third"), "{log}");
}

#[tokio::test]
async fn in_shadow_mode_a_draft_stays_a_shadow_draft_whatever_the_check_found() {
    let h = harness(&format!("shadow: 3\ndraft_check: true\n{TABLE}"));
    let flag = json!({ "drafts": [{ "draft": 1, "goes_against": [{ "rule": 1, "why": "w" }] }, { "draft": 2, "goes_against": [] }] });
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc1", log_and_reply(&h), answer(flag)).await;
    let log = by_action(&drafts, "log");
    assert!(log.shadow && log.status == DraftStatus::Pending, "{log:?}");
    assert!(log.outcome.as_deref().is_some_and(|o| o.starts_with("Held by the draft check")), "{:?}", log.outcome);
    let clear = json!({ "drafts": [{ "draft": 1, "goes_against": [] }, { "draft": 2, "goes_against": [] }] });
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc2", log_and_reply(&h), answer(clear)).await;
    let log = by_action(&drafts, "log");
    assert!(log.shadow && log.status == DraftStatus::Pending && log.outcome.is_none(), "{log:?}");
    assert!(!sent(&h).exists());
}

#[tokio::test]
async fn a_hold_tripped_while_the_run_went_on_says_held_and_nothing_goes() {
    let h = harness_on(&format!("draft_check: true\n{TABLE}"), ScriptedExecutor::holding());
    h.exec.push_json(log_and_reply(&h));
    let flag = json!({ "drafts": [{ "draft": 1, "goes_against": [{ "rule": 1, "why": "w" }] }, { "draft": 2, "goes_against": [] }] });
    h.exec.push_json(flag);
    let mut inputs = Map::new();
    inputs.insert("rc".into(), Value::String("[VOTE] Release Lumen 3.2.0rc1".into()));
    let run = h.e.start_run("vote", StartRun::manual(inputs)).await.expect("starts");
    for _ in 0..1000 {
        if !h.exec.requests().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    h.e.store().trip("vote", &run.id).await.expect("trip");
    h.exec.release();
    h.exec.release();
    settle(&h.e, &run.id).await;
    let drafts = h.e.store().list_drafts(DraftFilter { run_id: Some(run.id.clone()), ..Default::default() }).await.expect("drafts");
    let log = by_action(&drafts, "log");
    assert_eq!(log.outcome.as_deref(), Some(hangar_engine::hold::HELD_OUTCOME), "the hold is said first");
    assert_eq!(log.status, DraftStatus::Pending);
    assert!(!sent(&h).exists());
}

#[tokio::test]
async fn an_eval_run_is_never_checked() {
    let h = harness(&format!("draft_check: true\n{TABLE}"));
    write(h.home.path(), "automations/vote/evals/clean.yaml", "inputs: { rc: \"1\" }\nexpect:\n  drafts: [{ action: log }]\n");
    h.e.reload();
    h.exec.push_json(log_and_reply(&h));
    let before = h.exec.requests().len();
    let set = h.e.start_evals("vote", &[], "me").await.expect("starts");
    tokio::time::timeout(Duration::from_secs(60), h.e.wait_for_evals(&set.id)).await.expect("in time").expect("set");
    assert_eq!(h.exec.requests().len(), before + 1, "the eval run's own call only");
    assert!(!h.exec.requests().iter().any(|r| r.run_id.starts_with("draft-check-")));
    assert!(!sent(&h).exists());
}

#[tokio::test]
async fn the_record_takes_the_owners_latest_decision_and_drops_a_reworded_row() {
    use hangar_core::analyse::{Signal, SignalKind};
    let h = harness(&format!("draft_check: true\n{TABLE}"));
    let flag = json!({ "drafts": [{ "draft": 1, "goes_against": [{ "rule": 1, "why": "w" }] }, { "draft": 2, "goes_against": [] }] });
    let (run, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc1", log_and_reply(&h), answer(flag)).await;
    let log = by_action(&drafts, "log");
    let at = chrono::Utc::now();
    let signal = |kind, secs: i64| Signal {
        id: hangar_core::model::new_id(),
        element: "automation:vote".into(),
        facet: "guideline.text".into(),
        kind,
        run_id: Some(run.id.clone()),
        draft_id: Some(log.id.clone()),
        before: None,
        after: None,
        detail: String::new(),
        at: at - chrono::Duration::seconds(secs),
        used_by: None,
    };
    // Approved with an edit, its delivery failed, then sent as written: the last decision is as written.
    h.e.store().add_signal(signal(SignalKind::DraftEdited, 60)).await.expect("signal");
    h.e.store().add_signal(signal(SignalKind::DraftAsWritten, 10)).await.expect("signal");
    let rec = h.e.draft_check_view("vote").await.expect("view").record;
    assert_eq!((rec.decided, rec.agreed, rec.rules.len()), (1, 0, 1), "{rec:?}");
    // The row reworded: its flags still count in the totals, but it is no rule of the owner's any more.
    let file = h.home.path().join("automations/vote/automation.yaml");
    let text = std::fs::read_to_string(&file).expect("read").replace("Never vote +1 before", "Do not vote +1 until");
    std::fs::write(&file, text).expect("write");
    h.e.reload();
    let rec = h.e.draft_check_view("vote").await.expect("view").record;
    assert_eq!((rec.decided, rec.rules.len()), (1, 0), "{rec:?}");
}

#[tokio::test]
async fn a_draft_too_long_to_read_whole_is_not_checked_and_waits_and_recipients_are_given() {
    let h = harness(&format!("draft_check: true\n{TABLE}"));
    let long = format!("+1. {}\nI have not compared the checksums.", "Fine words. ".repeat(800));
    let result = json!({ "summary": "Done.", "outcome": "ok", "drafts": [
        { "action": "log", "target": sent(&h).display().to_string(), "body": long },
        { "action": "reply", "subject": "Re: [VOTE]", "body": "Thanks." }
    ] });
    let before = h.exec.requests().len();
    let (_, drafts) =
        vote(&h, "[VOTE] Release Lumen 3.2.0rc1", result, answer(json!({ "drafts": [{ "draft": 1, "goes_against": [] }] }))).await;
    let q = &h.exec.requests()[before + 1];
    assert!(q.prompt.contains("one entry for each of the 1 drafts") && !q.prompt.contains("Fine words."), "only the short draft is asked");
    let log = by_action(&drafts, "log");
    let c = log.check.as_ref().expect("kept");
    assert_eq!(c.verdict, Verdict::Failed);
    assert!(c.error.as_deref().is_some_and(|e| e.contains("characters long and the check reads at most 8000")), "{c:?}");
    assert_eq!(log.status, DraftStatus::Pending, "a draft too long to read whole does not go unchecked");
    assert!(!sent(&h).exists());
    assert_eq!(by_action(&drafts, "reply").check.as_ref().map(|c| c.verdict), Some(Verdict::Clear));

    // Every draft too long: no call at all.
    let only = json!({ "summary": "Done.", "outcome": "ok", "drafts": [{ "action": "log", "target": sent(&h).display().to_string(), "body": "x".repeat(9000) }] });
    let before = h.exec.requests().len();
    let (_, drafts) = vote(&h, "[VOTE] Release Lumen 3.2.0rc2", only, None).await;
    assert_eq!(h.exec.requests().len(), before + 1);
    assert_eq!(drafts[0].check.as_ref().map(|c| c.verdict), Some(Verdict::Failed));
}

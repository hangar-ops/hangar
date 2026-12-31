//! AI-F02: accepting a learning proposal never writes while the automation is held, and a proposal whose evidence no
//! longer qualifies goes stale instead of being written.

use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use hangar_core::analyse::ProposalStatus;
use hangar_core::enums::{Closure, RunStatus, TriggerKind};
use hangar_core::model::{Run, RunContext, new_id};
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

fn harness() -> H {
    let home = tempfile::tempdir().expect("tempdir");
    let r = home.path();
    write(r, "hangar.yaml", "notifications: false\nclaude_binary: sh\n");
    write(r, "profile.yaml", "list: { type: email, value: dev@example.org }\n");
    write(
        r,
        "automations/note/automation.yaml",
        "name: Note\nsteps:\n  - { title: Pick, instructions: The highlight. }\n  - { title: Write the note, instructions: \"Two sentences, to {{profile.list}}.\" }\n",
    );
    let exec = ScriptedExecutor::new();
    let e = Engine::builder(r)
        .store(Store::in_memory().expect("store"))
        .executors(Executors::default().with("claude", Arc::new(exec.clone())))
        .notifier(Arc::new(RecordingNotifier::default()))
        .build()
        .expect("engine");
    assert!(e.registry().problems.is_empty(), "{:#?}", e.registry().problems);
    H { home, e, exec }
}

fn record(of: Option<&str>, focus: &[&str], note: Option<&str>) -> Run {
    let at = Utc::now() - chrono::Duration::hours(1);
    Run {
        id: new_id(),
        automation_id: "note".into(),
        case_id: None,
        trigger: TriggerKind::Manual,
        title: "Note".into(),
        status: RunStatus::Succeeded,
        closure: Closure::Closed,
        summary: None,
        error: None,
        inputs: json!({}),
        event: None,
        findings: vec![],
        cost_usd: None,
        agent: None,
        model: None,
        tokens: None,
        steps: vec![serde_json::from_value(json!({ "title": "Write the note", "status": "failed" })).expect("step")],
        deadline: None,
        context: RunContext {
            rerun_of: of.map(str::to_string),
            focus: focus.iter().map(|f| f.to_string()).collect(),
            note: note.map(str::to_string),
            ..Default::default()
        },
        created_at: at,
        started_at: Some(at),
        finished_at: Some(at),
        kind: hangar_core::model::RunKind::Real,
        eval: None,
        stop: None,
    }
}

async fn proposal(h: &H) -> (hangar_core::analyse::Proposal, Run) {
    let e = &h.e;
    let (a, b) = (record(None, &[], None), record(None, &[], None));
    for r in [&a, &b] {
        e.store().save_run(r.clone()).await.expect("save");
    }
    e.store().save_run(record(Some(&a.id), &["Write the note"], Some("Lead with the PR."))).await.expect("save");
    e.store().save_run(record(Some(&a.id), &["Write the note"], Some("The link last."))).await.expect("save");
    e.store().save_run(record(Some(&b.id), &["Write the note"], Some("What changed for users."))).await.expect("save");
    h.exec.push_json(
        json!({ "rule": "Lead with what changed for users, then the link.", "rationale": "Your notes.", "expected": "Fewer re-runs." }),
    );
    (e.propose_step("note", "Write the note").await.expect("asked").expect("a proposal"), a)
}

fn learned(h: &H) -> String {
    std::fs::read_to_string(h.home.path().join("automations/note/guidelines/learned.md")).unwrap_or_default()
}

#[tokio::test]
async fn a_held_automation_gets_no_learned_rule_on_accept_and_keeps_the_proposal_waiting() {
    let h = harness();
    let (p, run) = proposal(&h).await;
    h.e.store().trip("note", &run.id).await.expect("held");
    let err = h.e.accept_proposal(&p.id, None).await.expect_err("held");
    assert!(matches!(err, EngineError::Conflict(_)) && err.to_string().contains("held"), "{err}");
    assert!(learned(&h).is_empty(), "nothing was written: {}", learned(&h));
    let now = h.e.store().get_proposal(&p.id).await.expect("proposal");
    assert_eq!(now.status, ProposalStatus::Pending, "the owner decides the hold first");
}

#[tokio::test]
async fn evidence_that_stopped_qualifying_makes_the_proposal_stale_at_accept() {
    let h = harness();
    let (p, _) = proposal(&h).await;
    // A learning proposal based on a signal of a run; the run tripped after the proposal was made, and the hold
    // was released since (so only the evidence check can refuse).
    let run = record(None, &[], None);
    h.e.store().save_run(run.clone()).await.expect("save");
    let signal = hangar_core::analyse::Signal {
        id: new_id(),
        element: "automation:note".into(),
        facet: "guideline.text".into(),
        kind: hangar_core::analyse::SignalKind::ProposalRejected,
        run_id: Some(run.id.clone()),
        draft_id: None,
        before: None,
        after: None,
        detail: "x".into(),
        at: Utc::now(),
        used_by: Some("earlier-proposal".into()),
    };
    h.e.store().add_signal(signal.clone()).await.expect("signal");
    let learning = hangar_core::analyse::Proposal { id: new_id(), evidence: vec![signal.id.clone()], ..p.clone() };
    h.e.store().save_proposal(learning.clone()).await.expect("saved");
    h.e.store()
        .audit(hangar_core::model::AuditEntry::new("hangar", "run.tripped", format!("run:{}", run.id), json!({})))
        .await
        .expect("audit");
    let err = h.e.accept_proposal(&learning.id, None).await.expect_err("stale");
    assert!(err.to_string().contains("stale"), "{err}");
    assert!(learned(&h).is_empty());
    assert_eq!(h.e.store().get_proposal(&learning.id).await.expect("proposal").status, ProposalStatus::Stale);
    let kinds = [hangar_core::analyse::SignalKind::ProposalRejected];
    let free = h.e.store().unused_signals("automation:note", &kinds).await.expect("unused");
    assert!(free.iter().any(|s| s.id == signal.id), "a stale proposal releases its signals");
}

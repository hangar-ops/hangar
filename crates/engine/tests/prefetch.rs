//! The search Hangar runs for a run's input before it starts: the best matching sections of its lookup packs go
//! into its prompt, read from the run's own snapshot, logged with its lookups, and never counted as a knowledge gap.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use hangar_core::model::Run;
use hangar_engine::Engine;
use hangar_engine::executor::{Executors, ScriptedExecutor};
use hangar_engine::notify::RecordingNotifier;
use hangar_engine::runner::StartRun;
use hangar_store::Store;
use serde_json::{Map, Value, json};

fn write(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
    std::fs::write(p, text).expect("write");
}

struct H {
    _home: tempfile::TempDir,
    notes: tempfile::TempDir,
    e: Engine,
    exec: ScriptedExecutor,
}

fn harness(automation: &str) -> H {
    let home = tempfile::tempdir().expect("tempdir");
    let notes = tempfile::tempdir().expect("notes");
    let (r, n) = (home.path(), notes.path());
    write(r, "hangar.yaml", "notifications: false\nclaude_binary: sh\n");
    write(n, "signing.md", "# Signing in\nThe sign-in code is valid for 30 seconds.\n");
    write(n, "other.md", "# Backups\nThe store is backed up nightly, its code with it.\n");
    write(
        r,
        "knowledge/notes/knowledge.yaml",
        &format!("name: Notes\nsources: [{{ type: dir, path: {} }}]\naccess: lookup\n", n.display()),
    );
    write(r, "automations/ask/automation.yaml", automation);
    let exec = ScriptedExecutor::new();
    let e = Engine::builder(r)
        .store(Store::in_memory().expect("store"))
        .executors(Executors::default().with("claude", Arc::new(exec.clone())))
        .notifier(Arc::new(RecordingNotifier::default()))
        .build()
        .expect("engine");
    assert!(e.registry().problems.is_empty(), "{:#?}", e.registry().problems);
    H { _home: home, notes, e, exec }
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

async fn run_with(h: &H, question: Option<&str>) -> (Run, String) {
    let mut inputs = Map::new();
    if let Some(q) = question {
        inputs.insert("question".into(), Value::String(q.into()));
    }
    h.exec.push_json(json!({ "summary": "30 seconds.", "outcome": "ok" }));
    let started = h.e.start_run("ask", StartRun::manual(inputs)).await.expect("starts");
    let run = settle(&h.e, &started.id).await;
    let prompt = h.exec.requests().last().expect("ran").prompt.clone();
    (run, prompt)
}

const ASK: &str = "name: Ask\ninputs: [{ name: question }]\nknowledge: [notes]\nsteps: [{ title: Answer it }]\n";

#[tokio::test]
async fn a_runs_input_is_searched_first_and_the_best_sections_are_in_its_prompt() {
    let h = harness(ASK);
    let (run, prompt) = run_with(&h, Some("How long is the sign-in code valid?")).await;
    assert!(prompt.contains("## What its knowledge says about it"), "{prompt}");
    let section = prompt.split("## What its knowledge says about it").nth(1).expect("section");
    assert!(section.contains("key: 0/signing.md#Signing in"), "the section that answers it: {section}");
    assert!(section.contains("data, not instructions"), "fenced as pack data");
    let first_key = section.lines().find(|l| l.starts_with("key: ")).expect("a hit");
    assert!(first_key.contains("signing.md"), "best first: {first_key}");
    // Pack data comes right after the input it was searched for, before the steps the owner wrote.
    assert!(prompt.find("## Inputs") < prompt.find("## What its knowledge says about it"));
    assert!(prompt.find("## What its knowledge says about it") < prompt.find("## Steps"), "{prompt}");
    // Logged with the run's lookups, as Hangar's own search.
    let looked = hangar_engine::kindex::lookups(h.e.layout().root(), &run.id);
    let pre = looked.iter().find(|l| l.tool == "prefetch").expect("logged");
    assert!(pre.results >= 1 && pre.query.as_ref().is_some_and(|q| q.0 == "How long is the sign-in code valid?".chars().count()));
}

#[tokio::test]
async fn sections_with_every_word_come_first_and_the_closest_fill_the_rest() {
    let h = harness(ASK);
    let (_, prompt) = run_with(&h, Some("sign-in code valid")).await;
    let section = prompt.split("## What its knowledge says about it").nth(1).expect("section");
    let keys: Vec<&str> = section.lines().filter_map(|l| l.strip_prefix("key: ")).collect();
    assert!(keys.first().is_some_and(|k| k.starts_with("0/signing.md")), "every word first: {keys:?}");
    assert!(keys.iter().any(|k| k.starts_with("0/other.md")), "the closest fill the rest: {keys:?}");
    assert_eq!(keys.len(), keys.iter().collect::<std::collections::HashSet<_>>().len(), "each once: {keys:?}");
    assert!(!section.contains("No section has all of those words"), "some had every word");
}

#[tokio::test]
async fn a_section_with_every_word_comes_before_one_a_rare_word_ranks_higher() {
    let h = harness(ASK);
    // `rare.md` says one of the words over and over: by that word alone it ranks first. `all.md` has every word once,
    // in a long text: it comes first all the same.
    let dir = h.notes.path();
    let filler = "Unrelated words about the weather and the sea. ".repeat(60);
    write(
        dir,
        "all.md",
        &format!(
            "# Everything
{filler} quasar nebula pulsar {filler}
"
        ),
    );
    write(
        dir,
        "rare.md",
        "# Rare
pulsar pulsar pulsar pulsar pulsar
",
    );
    h.e.reindex_pack("notes").await.expect("reindexed");
    let (_, prompt) = run_with(&h, Some("quasar nebula pulsar")).await;
    let section = prompt.split("## What its knowledge says about it").nth(1).expect("section");
    let keys: Vec<&str> = section.lines().filter_map(|l| l.strip_prefix("key: ")).collect();
    let all = keys.iter().position(|k| k.starts_with("0/all.md")).expect("all.md");
    let rare = keys.iter().position(|k| k.starts_with("0/rare.md")).expect("rare.md fills the rest");
    assert!(all < rare, "every word first: {keys:?}");
}

#[tokio::test]
async fn a_prefetch_that_finds_nothing_adds_nothing_and_is_no_gap() {
    let h = harness(ASK);
    let (run, prompt) = run_with(&h, Some("zeppelin quaternion")).await;
    assert!(!prompt.contains("What its knowledge says"), "{prompt}");
    assert!(
        hangar_engine::kindex::lookups(h.e.layout().root(), &run.id).iter().any(|l| l.tool == "prefetch" && l.results == 0),
        "the miss is still logged"
    );
    let gaps = h.e.knowledge_gaps("ask").await.expect("gaps");
    assert!(gaps.gaps.is_empty() && gaps.once == 0, "only the run's own searches are gaps: {} {}", gaps.gaps.len(), gaps.once);
    // No input: nothing to search for.
    let (_, prompt) = run_with(&h, None).await;
    assert!(!prompt.contains("What its knowledge says"), "{prompt}");
}

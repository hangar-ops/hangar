//! Answer reuse (`reuse_answers`, on by default): a manual run asked exactly what an earlier run was,
//! while nothing that run could read has changed, gets that run's answer at once instead of running
//! an AI tool again.
//!
//! "Exactly what" and "nothing changed" are one key, [`answer_key`], made the same way for the run that
//! answered and for the run that would reuse it:
//! - **the prompts**, system and task, with the run's own id and folder left out: the definition, its
//!   guidelines and skills as described, the actions offered, the inputs;
//! - **the print** (`crate::manifest`): the definitions and skill files a run is given, every file it may
//!   read (`paths` knowledge folders included), the AI tool, model and their versions, and Hangar's;
//! - **the knowledge it may look up**: a digest of each `lookup` pack's text and derived values, with when
//!   each section changed, taken from the run's own snapshot when it ran and from the index when a run
//!   would reuse it;
//! - **the day** (local): an answer can depend on today's date, and the AI tools know it;
//! - **the Hangar program** itself (its size and modification time): another build may ask differently.
//!
//! Only in a home with `reads: granted`: under `open` a run can read any file no denial names, which no
//! print covers.
//!
//! Only a run that can do nothing but answer may reuse or give an answer ([`Engine::reuse_refusal`]):
//! a manual run, not a retry, re-run or eval, of an automation that acts through drafts alone
//! ([`Engine::acts_beyond_drafts`]), reads no connector (live data) and runs an AI tool with the model
//! it declares. The answer given is from the newest such run that succeeded and left nothing else: no
//! finding, action item, draft or deadline, no sign of prompt injection, and no Retry or Re-run of it
//! (the owner wanted another answer). The owner asks again with Run fresh (`fresh`).

use hangar_core::enums::{Closure, RunStatus, TriggerKind};
use hangar_core::model::{ReusedFrom, Run, RunKind};
use serde_json::json;
use sha2::Digest as _;

use crate::Engine;

/// Changed when what the key covers changes, so no key made before matches.
const KEY_VERSION: &str = "hangar answer key 1";
/// Earlier runs read for one key: the newest that gave only an answer is used.
const SOURCES: usize = 5;

/// What a run was asked, before the print: its prompts without its own id and folder, and the
/// knowledge it may look up.
pub(crate) struct Asked(String);

impl Asked {
    /// `knowledge`: each lookup pack's id with the digests of its text and its derived values. `day`: the local
    /// day the run starts on.
    pub(crate) fn new(system: &str, task: &str, knowledge: &[(String, String, String)], day: chrono::NaiveDate) -> Self {
        let mut h = sha2::Sha256::new();
        let mut put = |s: &str| {
            h.update((s.len() as u64).to_le_bytes());
            h.update(s.as_bytes());
        };
        put(KEY_VERSION);
        put(program());
        put(&day.to_string());
        put(system);
        put(task);
        let mut packs: Vec<&(String, String, String)> = knowledge.iter().collect();
        packs.sort();
        for (id, text, derived) in packs {
            put(id);
            put(text);
            put(derived);
        }
        Asked(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }
}

/// The Hangar program, as its size and modification time: a rebuild changes how a run is asked (its tool's flags, the
/// result's schema) even when its version does not.
pub(crate) fn program() -> &'static str {
    static P: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    P.get_or_init(|| {
        std::env::current_exe()
            .and_then(std::fs::metadata)
            .map(|m| {
                let at = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
                format!("{} {at}", m.len())
            })
            .unwrap_or_default()
    })
}

/// The local day `at` falls on.
pub(crate) fn day_of(at: chrono::DateTime<chrono::Utc>) -> chrono::NaiveDate {
    at.with_timezone(&chrono::Local).date_naive()
}

/// The key a run's answer is found by: what it was asked, with the print of what it was given.
pub(crate) fn answer_key(asked: &Asked, print: &str) -> String {
    let mut h = sha2::Sha256::new();
    for s in [KEY_VERSION, asked.0.as_str(), print] {
        h.update((s.len() as u64).to_le_bytes());
        h.update(s.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A run's task prompt as the key reads it: its own id and folder left out, the rest as written.
pub(crate) fn task_for_key(r: &hangar_core::registry::Resolved<'_>, run: &Run, precedents: Option<&str>) -> String {
    let blank = Run { id: String::new(), ..run.clone() };
    crate::prompt::task_prompt_with(r, &blank, None, &[], std::path::Path::new(""), None, precedents)
}

impl<S: crate::Scope> Engine<S> {
    /// Why `run` may neither reuse an earlier answer nor give its own to a later run; `None` when it may.
    pub(crate) fn reuse_refusal(&self, run: &Run) -> Option<&'static str> {
        let c = &run.context;
        if run.kind != RunKind::Real || run.trigger != TriggerKind::Manual || run.case_id.is_some() {
            return Some("only a manual run of an automation reuses an answer");
        }
        if c.rerun_of.is_some()
            || !c.focus.is_empty()
            || c.note.is_some()
            || c.max_budget_usd.is_some()
            || c.auto_retry.is_some()
            || c.candidate_rule.is_some()
            || c.history_before.is_some()
        {
            return Some("a re-run, a retry or a run with a note is always run");
        }
        let reg = self.registry();
        if reg.settings.reads != hangar_core::enums::Reads::Granted {
            return Some("only a home with `reads: granted`: under `open` a run can read files nothing fingerprints");
        }
        let Some(r) = reg.resolve(&run.automation_id) else { return Some("the automation is not loaded") };
        if !r.automation.spec.reuse_answers {
            return Some("its automation has `reuse_answers: false`");
        }
        // Its own tool and model only: a run with another has no print to compare.
        let declared = reg.settings.complete(&r.executor);
        if run.agent.is_none() || run.agent != declared.agent() || run.model.as_deref() != declared.model() {
            return Some("it runs another AI tool or model than its automation declares");
        }
        if !r.connectors.is_empty() {
            return Some("its automation reads a connector, whose data can change at any time");
        }
        if self.acts_beyond_drafts(&run.automation_id).is_some() {
            return Some("its automation can do more than answer");
        }
        None
    }

    /// The digests of each lookup pack `run`'s automation links, from the index as it is now; `None` when one
    /// was never indexed (a run would index it first).
    fn knowledge_now(&self, r: &hangar_core::registry::Resolved<'_>) -> Option<Vec<(String, String, String)>> {
        let mut out = Vec::new();
        for k in r.knowledge.iter().filter(|k| k.spec.access.lookup()) {
            let text = self.inner.kindex.content_digest(&k.id).ok()??;
            let derived = self.inner.derived.digest(&k.id).ok()?;
            out.push((k.id.clone(), text, derived));
        }
        Some(out)
    }

    /// What `run`, about to start, is asked ([`Asked`]), its knowledge read from the snapshot `prepare_lookup` just
    /// made for it: what it will really read, whatever the index holds by then. `None` when a snapshot cannot be read.
    pub(crate) fn asked_of_snapshot(
        &self,
        r: &hangar_core::registry::Resolved<'_>,
        run: &Run,
        system: &str,
        lookup: &[&hangar_core::registry::Knowledge],
        precedents: Option<&str>,
    ) -> Option<Asked> {
        let mut knowledge = Vec::new();
        if !lookup.is_empty() {
            let d = crate::tools::dir(self.layout().root(), &run.id);
            let ix = hangar_store::KnowledgeIndex::open_read_only(&d.join("knowledge.db")).ok()?;
            let dv = hangar_store::DerivedStore::open_read_only(&d.join("knowledge-derived.db")).ok()?;
            for k in lookup {
                knowledge.push((k.id.clone(), ix.content_digest(&k.id).ok()??, dv.digest(&k.id).ok()?));
            }
        }
        Some(Asked::new(system, &task_for_key(r, run, precedents), &knowledge, day_of(self.now())))
    }

    /// The key a run like `run` started now would have, from the definitions, files and knowledge as
    /// they are; `None` when it has none (its inputs cannot be settled, a pack was never indexed).
    async fn answer_key_now(&self, run: &Run) -> Option<String> {
        let reg = self.registry();
        let r = reg.resolve(&run.automation_id)?;
        let executor = reg.settings.complete(&r.executor);
        let actions = crate::runner::offered_actions(&reg, &r.automation.spec, &run.automation_id);
        let system = crate::prompt::system_prompt(&r, &actions, executor.agent());
        // The decisions the run would be given now, as the run is given them (its case too): a new one asks again.
        let case = match &run.case_id {
            Some(id) => Some(self.inner.store.get_case(id).await.ok()?),
            None => None,
        };
        // Only a real run reaches here, so `None` is a read that failed: what it would be given is unknown, no key.
        let given = self.precedents_for(run, case.as_ref()).await?;
        // And the decision table's rows for this case, after them, as the run is told them.
        let told = [crate::prompt::precedents_section(&given), crate::decision_table::table_section(&self.table_now(run, case.as_ref()))]
            .into_iter()
            .flatten()
            .collect::<String>();
        let task = task_for_key(&r, run, (!told.is_empty()).then_some(told.as_str()));
        let knowledge = self.knowledge_now(&r)?;
        let print = match self.autopilot_print_now(&run.automation_id).await.ok()? {
            crate::autopilot::PrintNow::Print(p) => p,
            crate::autopilot::PrintNow::Unsettled { .. } => return None,
        };
        Some(answer_key(&Asked::new(&system, &task, &knowledge, day_of(self.now())), &print))
    }

    /// The newest earlier run asked `key` whose answer may be given again: it succeeded with an answer and
    /// left nothing else in the world or for the owner.
    async fn answer_source(&self, automation_id: &str, key: &str) -> Option<Run> {
        let store = &self.inner.store;
        for src in store.answer_sources(automation_id, key, SOURCES).await.ok()? {
            let only_an_answer = src.summary.is_some()
                && src.closure == Closure::Closed
                && src.findings.is_empty()
                && src.deadline.is_none()
                && src.stop.is_none()
                && src.context.reused_from.is_none();
            // Tripped (#2) or done again by the owner (Retry, Re-run): never given again. A record that cannot be
            // read counts as either.
            if !only_an_answer || self.tripped(&src.id).await || store.run_redone(automation_id, &src.id).await.unwrap_or(true) {
                continue;
            }
            let items = store.list_items(hangar_store::ItemFilter { run_id: Some(src.id.clone()), ..Default::default() }).await;
            let drafts = store.list_drafts(hangar_store::DraftFilter { run_id: Some(src.id.clone()), ..Default::default() }).await;
            if matches!((items, drafts), (Ok(i), Ok(d)) if i.is_empty() && d.is_empty()) {
                return Some(src);
            }
        }
        None
    }

    /// Give `run`, saved and queued, an earlier run's answer when it may take one: it then ends here,
    /// succeeded, and is returned. `None` when it must run.
    pub(crate) async fn answer_from_earlier(&self, run: &Run) -> Option<Run> {
        if run.context.fresh || self.reuse_refusal(run).is_some() {
            return None;
        }
        // Not while a check it needs fails: a run now would be blocked, so no answer is given either.
        let reg = self.registry();
        if self.automation_health_in(&reg, &run.automation_id).await.blocking().next().is_some() {
            return None;
        }
        let key = self.answer_key_now(run).await?;
        let src = self.answer_source(&run.automation_id, &key).await?;
        let now = self.now();
        let mut done = run.clone();
        done.status = RunStatus::Succeeded;
        done.closure = Closure::Closed;
        done.summary = src.summary.clone();
        done.steps = src.steps.clone();
        done.cost_usd = Some(0.0);
        done.tokens = None;
        done.started_at = Some(now);
        done.finished_at = Some(now);
        done.context.knowledge = src.context.knowledge.clone();
        done.context.reused_from = Some(ReusedFrom { run: src.id.clone(), cost_usd: src.cost_usd, at: src.created_at });
        if self.inner.store.save_run(done.clone()).await.is_err() {
            return None;
        }
        self.audit(
            "hangar",
            "run.finished",
            format!("run:{}", done.id),
            json!({ "status": done.status, "cost_usd": 0.0, "reused_from": src.id }),
        )
        .await;
        self.inner.bus.publish("run", Some(&done.id));
        Some(done)
    }
}

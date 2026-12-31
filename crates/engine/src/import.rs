//! Import an automation from a bundle (#89): preview, apply, undo and the startup settle.
//!
//! Nothing lands live. The bundle is outside text: it is parsed and checked by `hangar_core::bundle`, shown to the owner
//! with one tick for each reach, and written only for the ticks the owner accepted, on a plan worked out again from the
//! home as it is when the owner presses Import (refused if it differs from what was shown). The automation arrives
//! paused: its id is paused in the store, with no tick owed, before any file exists; each knowledge pack it adds is held
//! until the owner's Reindex; nothing it brings is ever written over anything the home has.
//!
//! A journal row (`home:import`, files named from the home's root) is written before the first file, so a stop
//! halfway is settled at the next start, and Undo puts back the exact bytes while every file is as the import left it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use hangar_core::bundle::plan::{Analysis, Choices, Home, Plan, Prepared};
use hangar_core::bundle::{Bundle, Finding};
use hangar_core::model::AuditEntry;
use hangar_store::{ChangeFile, ChangeRecord};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::Result;
use crate::definitions::{write_atomic, write_new_atomic, write_new_atomic_mode};
use crate::engine::Engine;
use crate::error::EngineError;

/// The journal row's `automation_id` for an import: its files are named from the home's root.
pub const IMPORT_HOME: &str = "home:import";
/// How long a shown bundle is kept.
const KEEP: Duration = Duration::from_secs(30 * 60);

/// A bundle read for an import and shown to the owner.
#[derive(Debug, Clone)]
pub struct KeptImport {
    pub(crate) id: String,
    at: crate::Mono,
    bundle: Bundle,
}

/// What the owner asks to see: a new bundle (`text`) or a kept one (`pid`), with the id, the picks and the ticks so far.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportAsk {
    pub text: Option<String>,
    pub pid: Option<String>,
    /// The id to give the automation; Hangar suggests one when it is left out.
    pub id: Option<String>,
    #[serde(default)]
    pub choices: Choices,
    /// The ticks accepted so far; the preview checks the file those would write.
    pub ticked: Option<Vec<String>>,
    /// Findings the owner says are not secrets, by key.
    #[serde(default)]
    pub not_secret: Vec<String>,
}

/// What the owner presses Import with.
#[derive(Debug, Clone, Deserialize)]
pub struct ImportApply {
    pub pid: String,
    pub id: String,
    pub ticked: Vec<String>,
    #[serde(default)]
    pub choices: Choices,
    #[serde(default)]
    pub not_secret: Vec<String>,
    pub hash: String,
}

/// What the automation needs that this home lacks.
#[derive(Debug, Clone, Serialize)]
pub struct HomeNeed {
    /// `connector`, `profile`.
    pub kind: &'static str,
    pub id: String,
    pub message: String,
}

/// Why Import is disabled right now.
#[derive(Debug, Clone, Serialize)]
pub struct Blocked {
    /// `needs_tick`, `bad_tick`, `name_taken`, `secret_maybe`, `does_not_load`, `unticked_reach`…
    pub kind: &'static str,
    pub message: String,
}

/// One file of the bundle, to read in full.
#[derive(Debug, Clone, Serialize)]
pub struct FileText {
    pub label: String,
    pub text: String,
    pub bytes: usize,
    pub lines: usize,
    /// The first 16 hex digits of the text's SHA-256, to tell two copies of a file apart.
    pub hash: String,
}

/// An import as shown to the owner.
#[derive(Debug, Clone, Serialize)]
pub struct ImportView {
    pub pid: String,
    pub id: String,
    pub name: String,
    pub description: String,
    /// The Hangar version that wrote the file and when (the file's own words: outside text, shown escaped).
    pub hangar_version: String,
    pub exported_at: String,
    /// What would start it, in words (it arrives paused either way).
    pub starts: String,
    pub analysis: Analysis,
    /// Every file of the bundle, as bundled: the instructions it brings, in full.
    pub files: Vec<FileText>,
    /// What `hangar check` would say about the home with these ticks written.
    pub checks: Vec<String>,
    pub needs_home: Vec<HomeNeed>,
    /// The profile keys it reads that this home has (their values are put into its instructions and stay here).
    pub profile_set: Vec<String>,
    /// Random-looking strings the owner may confirm are not secrets.
    pub findings: Vec<Finding>,
    pub blocked: Option<Blocked>,
    pub hash: String,
}

/// What a bundle comes to against a home with the owner's picks, before any tick is judged by the owner.
struct Judged {
    analysis: Analysis,
    spec: hangar_core::spec::AutomationSpec,
    findings: Vec<Finding>,
    checks: Vec<String>,
    blocked: Option<Blocked>,
}

/// An import that was written.
#[derive(Debug, Clone, Serialize)]
pub struct ImportedView {
    pub change: String,
    pub id: String,
    pub name: String,
    pub checks: Vec<String>,
    /// Packs that now wait for the owner's Reindex.
    pub reindex: Vec<String>,
    /// What the owner left off.
    pub left_out: Vec<String>,
}

/// The card on an imported automation's page.
#[derive(Debug, Clone, Serialize)]
pub struct ImportCard {
    pub change: String,
    pub id: String,
    pub at: chrono::DateTime<chrono::Utc>,
    /// `applied` or `reverted`.
    pub state: String,
    pub reindex: Vec<String>,
    /// Why Undo is refused now, if it is.
    pub undo_refused: Option<String>,
}

fn refuse(kind: &'static str, conflict: bool, message: impl Into<String>) -> EngineError {
    EngineError::Refused { kind, conflict, message: message.into() }
}

fn of_refusal(r: hangar_core::bundle::Refusal) -> EngineError {
    refuse(r.kind, false, r.message)
}

fn hash_hex(parts: &[&str]) -> String {
    use sha2::Digest as _;
    let mut h = sha2::Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// What the home holds that this import looks at, as raw text, read without loading anything.
fn read_home(root: &Path, bundle: &Bundle, reg_ids: &BTreeSet<String>, known: &[String], dangling: BTreeSet<String>) -> Result<Home> {
    let lenient = |path: &Path, label: &str| crate::bundle::read_plain(path, label).unwrap_or_else(|_| "(unreadable)".to_string());
    let mut home = Home { root: root.to_path_buf(), dangling, ..Home::default() };
    home.taken_ids.extend(reg_ids.iter().cloned());
    home.taken_ids.extend(known.iter().cloned());
    if let Ok(rd) = std::fs::read_dir(root.join(hangar_core::layout::AUTOMATIONS_DIR)) {
        home.taken_ids.extend(rd.filter_map(std::result::Result::ok).filter_map(|e| e.file_name().into_string().ok()));
    }
    for sid in bundle.skills.keys() {
        let dir = root.join(hangar_core::layout::SKILLS_DIR).join(sid);
        if std::fs::symlink_metadata(&dir).is_ok() {
            let (mut files, mut exec, mut left) = (BTreeMap::new(), BTreeSet::new(), Vec::new());
            if crate::bundle::walk(&dir, "", &[], &mut files, &mut exec, &mut left).is_err() {
                files = BTreeMap::from([("(unreadable)".to_string(), String::new())]);
            }
            home.skills.insert(sid.clone(), files);
        }
    }
    for gid in bundle.guidelines.keys() {
        let path = root.join(hangar_core::layout::GUIDELINES_DIR).join(format!("{gid}.md"));
        if std::fs::symlink_metadata(&path).is_ok() {
            home.guidelines.insert(gid.clone(), lenient(&path, gid));
        }
    }
    if let Ok(rd) = std::fs::read_dir(root.join(hangar_core::layout::KNOWLEDGE_DIR)) {
        for e in rd.filter_map(std::result::Result::ok) {
            let Ok(id) = e.file_name().into_string() else { continue };
            let file = e.path().join(hangar_core::layout::KNOWLEDGE_FILE);
            let text = std::fs::symlink_metadata(&file).is_ok().then(|| lenient(&file, &id));
            home.knowledge.insert(id, text);
        }
    }
    let actions = root.join(hangar_core::layout::ACTIONS_FILE);
    if std::fs::symlink_metadata(&actions).is_ok() {
        home.actions = Some(crate::bundle::read_plain(&actions, "actions.yaml")?);
    }
    Ok(home)
}

/// The words for what would start an automation.
fn starts_words(spec: &hangar_core::spec::AutomationSpec) -> String {
    use hangar_core::spec::automation::TriggerSpec;
    match &spec.trigger {
        TriggerSpec::Manual => "Only when you start it.".into(),
        TriggerSpec::Schedule { cron, catch_up } => format!("On a schedule (`{cron}`, missed ticks: {catch_up}) once you switch it on."),
        TriggerSpec::Event { first_poll, .. } => {
            format!("When its event source reports an event once you switch it on (the first poll: {first_poll}).")
        }
    }
}

impl Engine {
    fn keep_import(&self, bundle: Bundle) -> String {
        let pid = hangar_core::model::new_id();
        let mono = self.inner.clock.mono();
        let mut kept = self.inner.imports.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        kept.retain(|k| mono.since(k.at) < KEEP);
        kept.push(KeptImport { id: pid.clone(), at: mono, bundle });
        // At most a few open at once: the oldest goes.
        while kept.len() > 20 {
            kept.remove(0);
        }
        pid
    }

    fn kept_import(&self, pid: &str) -> Result<Bundle> {
        let mono = self.inner.clock.mono();
        let mut kept = self.inner.imports.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        kept.retain(|k| mono.since(k.at) < KEEP);
        kept.iter().find(|k| k.id == pid).map(|k| k.bundle.clone()).ok_or_else(|| {
            EngineError::Conflict("this import is no longer kept (30 minutes, or Hangar restarted): open the file again".into())
        })
    }

    async fn home_facts(&self, bundle: &Bundle) -> Result<Home> {
        let known = self.inner.store.known_automation_ids().await?;
        let reg_ids: BTreeSet<String> = self.registry().automations.keys().cloned().collect();
        let reg = self.registry();
        let mut dangling = BTreeSet::new();
        for a in reg.automations.values() {
            let s = &a.spec;
            dangling.extend(
                s.skills.iter().filter(|x| !a.local_skills.contains_key(*x) && !reg.skills.contains_key(*x)).map(|x| format!("skill:{x}")),
            );
            dangling.extend(
                s.guidelines
                    .iter()
                    .filter(|x| !a.local_guidelines.contains_key(*x) && !reg.guidelines.contains_key(*x))
                    .map(|x| format!("guideline:{x}")),
            );
            dangling.extend(s.knowledge.iter().filter(|x| !reg.knowledge.contains_key(*x)).map(|x| format!("knowledge:{x}")));
            let acts = s.permissions.actions.keys().chain(s.autopilot.keys()).chain(s.send_after.keys());
            dangling.extend(acts.filter(|x| !reg.actions.contains_key(*x)).map(|x| format!("action:{x}")));
        }
        let (root, b) = (self.layout().root().to_path_buf(), bundle.clone());
        self.blocking(move |_| read_home(&root, &b, &reg_ids, &known, dangling)).await?
    }

    /// The id to offer: the bundle's, or the first free `-N`.
    fn suggest_id(bundle: &Bundle, home: &Home) -> String {
        let base = bundle.suggested_id.clone();
        if !home.taken_ids.contains(&base) {
            return base;
        }
        (2..).map(|n| format!("{base}-{n}")).find(|c| !home.taken_ids.contains(c) && hangar_core::slug::validate(c).is_ok()).unwrap_or(base)
    }

    /// The hash of everything the plan depends on in the home, for the check at Import.
    fn plan_hash(bundle: &Bundle, id: &str, choices: &Choices, home: &Home, registry: u64) -> String {
        let files: String = bundle.labelled().iter().map(|(l, t)| format!("{l}\0{t}\0")).collect();
        let facts =
            format!("{:?}|{:?}|{:?}|{:?}|{}", home.skills, home.guidelines, home.knowledge, home.actions, home.taken_ids.contains(id));
        hash_hex(&[&files, id, &format!("{choices:?}"), &facts, &registry.to_string()])
    }

    /// The problems the import would land with that the home does not have today.
    fn new_problems(&self, plan: &Plan) -> Vec<String> {
        let before = self.registry();
        let after = hangar_core::Registry::load_overlay(self.layout().root(), &plan.overlay());
        let had: BTreeSet<(String, String)> = before.problems.iter().map(|p| (p.file.clone(), p.message.clone())).collect();
        after
            .problems
            .iter()
            .filter(|p| !had.contains(&(p.file.clone(), p.message.clone())))
            .map(|p| format!("{}: {}", p.file, p.message))
            .collect()
    }

    /// What the owner is shown for a bundle, a home and the picks so far: the plan worked out on the files alone. Runs on a
    /// blocking thread: checking, preparing and building cost what the bundle's size and patterns say, never the
    /// async threads' time.
    fn judge_import(&self, bundle: &Bundle, home: &Home, id: &str, ask: &ImportAsk) -> Result<Judged> {
        let confirmed: BTreeSet<String> = ask.not_secret.iter().cloned().collect();
        let prepared = Prepared::new(bundle, home, id, &ask.choices).map_err(of_refusal)?;
        let analysis = prepared.analysis();
        let spec = bundle.parsed().map_err(of_refusal)?.spec;
        let findings = bundle.soft_findings(&confirmed);
        // The ticks so far: reaches start on, programs Hangar runs and what was earned elsewhere start off.
        let ticked: BTreeSet<String> = match &ask.ticked {
            Some(t) => t.iter().cloned().collect(),
            None => analysis.ticks.iter().filter(|t| t.on_by_default).map(|t| t.id.clone()).collect(),
        };
        let (mut checks, mut blocked) = (Vec::new(), None);
        match prepared.build(&ticked) {
            Ok(plan) => checks = self.new_problems(&plan),
            Err(r) => blocked = Some(Blocked { kind: r.kind, message: r.message }),
        }
        if blocked.is_none() && !findings.is_empty() {
            blocked =
                Some(Blocked { kind: "secret_maybe", message: "A string looks random, like a key: say whether it is a secret.".into() });
        }
        Ok(Judged { analysis, spec, findings, checks, blocked })
    }

    /// Read a bundle (or look again at a kept one) and show what importing it would do. Writes nothing.
    pub async fn import_preview(&self, ask: &ImportAsk) -> Result<ImportView> {
        let (pid, bundle) = match (&ask.pid, &ask.text) {
            (Some(pid), _) => (pid.clone(), self.kept_import(pid)?),
            (None, Some(text)) => {
                let text = text.clone();
                let bundle = self.blocking(move |_| hangar_core::bundle::parse(&text)).await?.map_err(of_refusal)?;
                (self.keep_import(bundle.clone()), bundle)
            }
            (None, None) => return Err(EngineError::Invalid("an import needs the file's text or a kept import".into())),
        };
        let home = self.home_facts(&bundle).await?;
        let id = ask.id.clone().unwrap_or_else(|| Self::suggest_id(&bundle, &home));
        let (b2, h2, id2, ask2) = (bundle.clone(), home.clone(), id.clone(), ask.clone());
        let Judged { analysis, spec, findings, checks, blocked } = self.blocking(move |e| e.judge_import(&b2, &h2, &id2, &ask2)).await??;
        let reg = self.registry();
        let mut needs_home = Vec::new();
        for (c, level) in &analysis.needs.connectors {
            if !reg.connectors.contains_key(c) {
                needs_home.push(HomeNeed {
                    kind: "connector",
                    id: c.clone(),
                    message: format!("needs the connector `{c}` ({level}), which this home does not have; Hangar never creates one"),
                });
            }
        }
        let mut profile_set = Vec::new();
        for k in &analysis.needs.profile {
            if reg.profile.values.contains_key(k) {
                profile_set.push(k.clone());
            } else {
                needs_home.push(HomeNeed {
                    kind: "profile",
                    id: k.clone(),
                    message: format!("uses {{{{profile.{k}}}}}, which your profile does not have"),
                });
            }
        }
        let hash = Self::plan_hash(&bundle, &id, &ask.choices, &home, self.registry().fingerprint);
        Ok(ImportView {
            pid,
            id,
            name: hangar_core::kindex::strip_hidden(&spec.name),
            description: hangar_core::kindex::strip_hidden(&spec.description),
            hangar_version: hangar_core::kindex::strip_hidden(&bundle.hangar_version),
            exported_at: hangar_core::kindex::strip_hidden(&bundle.exported_at),
            starts: starts_words(&spec),
            analysis,
            files: bundle
                .labelled()
                .into_iter()
                .map(|(label, text)| {
                    // Shown as it will be written: a decision table's rows arrive without their `from` ids.
                    let text = if label == "automation/automation.yaml" {
                        hangar_core::decision_table::without_from(text).unwrap_or_else(|_| text.to_string())
                    } else {
                        text.to_string()
                    };
                    FileText {
                        bytes: text.len(),
                        lines: text.lines().count(),
                        hash: hash_hex(&[&text]).chars().take(16).collect(),
                        text,
                        label,
                    }
                })
                .collect(),
            checks,
            needs_home,
            profile_set,
            findings,
            blocked,
            hash,
        })
    }

    /// Write an import for the owner's ticks. Under the edits lock, on the plan worked out again from the home as it is now.
    ///
    /// The write runs in a task the engine owns, so a request that is dropped (a closed tab, a timeout, a cancelled
    /// future) does not stop it halfway: it finishes, or rolls itself back, and settles its journal row either way.
    pub async fn import_apply(&self, ask: &ImportApply) -> Result<ImportedView> {
        let (me, ask) = (self.clone(), ask.clone());
        tokio::spawn(async move { me.import_apply_owned(&ask).await })
            .await
            .map_err(|e| EngineError::Io(format!("the import task stopped: {e}")))?
    }

    async fn import_apply_owned(&self, ask: &ImportApply) -> Result<ImportedView> {
        let _one_at_a_time = self.inner.edits.lock().await;
        let bundle = self.kept_import(&ask.pid)?;
        let home = self.home_facts(&bundle).await?;
        if Self::plan_hash(&bundle, &ask.id, &ask.choices, &home, self.registry().fingerprint) != ask.hash {
            return Err(refuse(
                "stale",
                true,
                "This home changed since the file was shown (an id, a skill, a pack or an action): open it again.",
            ));
        }
        let ticked: BTreeSet<String> = ask.ticked.iter().cloned().collect();
        let (b2, h2, a2, t2) = (bundle.clone(), home.clone(), ask.clone(), ticked.clone());
        let (plan, total, seen) = self
            .blocking(move |e| -> Result<(Plan, usize, BTreeSet<String>)> {
                let confirmed: BTreeSet<String> = a2.not_secret.iter().cloned().collect();
                if !b2.soft_findings(&confirmed).is_empty() {
                    return Err(refuse("secret_maybe", false, "A string that looks random has not been confirmed as not a secret."));
                }
                let prepared = Prepared::new(&b2, &h2, &a2.id, &a2.choices).map_err(of_refusal)?;
                let plan = prepared.build(&t2).map_err(of_refusal)?;
                let seen: BTreeSet<String> = e.new_problems(&plan).into_iter().collect();
                Ok((plan, prepared.ticks().len(), seen))
            })
            .await??;
        let name = plan.spec.name.clone();

        let id = plan.id.clone();
        let change = hangar_core::model::new_id();
        let mut files: Vec<ChangeFile> =
            plan.dirs.iter().map(|d| ChangeFile { file: format!("{d}/"), before: None, after: String::new() }).collect();
        files.extend(plan.files.iter().map(|(p, w)| ChangeFile { file: p.clone(), before: None, after: w.text.clone() }));
        if let Some((before, after)) = &plan.actions {
            files.push(ChangeFile { file: hangar_core::layout::ACTIONS_FILE.into(), before: before.clone(), after: after.clone() });
        }
        let n = u32::try_from(plan.files.len()).unwrap_or(u32::MAX);
        let rec = ChangeRecord {
            id: change.clone(),
            automation_id: IMPORT_HOME.into(),
            applied_at: self.now(),
            reverted_at: None,
            state: "applying".into(),
            sentence: format!("imported {id}"),
            files,
            included: u32::try_from(ticked.len()).unwrap_or(u32::MAX),
            total: u32::try_from(total).unwrap_or(u32::MAX),
            widening_offered: n,
            widening_ticked: n,
            checked: "import".into(),
            cost_usd: None,
        };
        // The journal row first, then the store (paused before the folder exists, packs held), then the files.
        self.inner.store.add_change(rec.clone()).await?;
        let mut held = Vec::new();
        let state_before = self.inner.store.trigger_state(&id).await?;
        let mut st = state_before.clone();
        st.paused = true;
        let fired_at = self.now();
        st.last_fired_at = Some(fired_at);
        let stored = async {
            // Claimed, never overwritten: another process importing the same id first keeps its row (and its Undo).
            if !self.inner.store.claim_trigger_state(&id, st).await? {
                return Err(EngineError::Conflict(format!("`{id}` is being imported by another process; open the file again")));
            }
            for k in &plan.new_packs {
                if self.inner.store.hold_knowledge(k, self.now()).await? {
                    held.push(k.clone());
                }
            }
            Ok::<(), EngineError>(())
        }
        .await;
        if let Err(e) = stored {
            if matches!(e, EngineError::Conflict(_)) && held.is_empty() {
                // The row is another process's: only this journal row is ours to take back.
                let _ = self.inner.store.roll_back_change(&change, None).await;
                return Err(e);
            }
            self.undo_store(&id, &held, &state_before, fired_at).await;
            let _ = self.inner.store.roll_back_change(&change, None).await;
            return Err(e);
        }
        // The files carry their own descriptions: nothing recorded for an earlier file of the same name judges them.
        let _ = self.inner.store.forget_descriptions(&description_subjects(&plan)).await;
        let before = self.registry();
        let p2 = plan.clone();
        let (written, failure) = self.blocking(move |e| e.write_import(&p2)).await?;
        let mut failure = failure;
        if failure.is_none() {
            let after = self.reload();
            failure = Self::import_problem(&before, &after, &id, &seen);
        }
        if let Some(e) = failure {
            let stuck = self.blocking(move |_| put_back(&written)).await?;
            self.reload();
            if stuck.is_empty() {
                self.undo_store(&id, &held, &state_before, fired_at).await;
                let _ = self.inner.store.roll_back_change(&change, None).await;
                return Err(e);
            }
            // What could not be put back stays, with the automation paused and its packs held. The row is settled now,
            // as rolled back with those files kept and named (the audit), so nothing later reads the files that are
            // still there as an import that took effect.
            self.settle_stuck(&change, &stuck, &id, &held).await;
            return Err(refuse(
                "stuck",
                false,
                format!(
                    "{e}. These files still have the import and are kept (the automation stays paused): remove them by hand: {}",
                    stuck.join("; ")
                ),
            ));
        }
        let audit = AuditEntry::new(
            "me",
            "automation.imported",
            format!("automation:{id}"),
            // Ids and counts only: never a text of the bundle.
            json!({ "change": change, "automation": id, "files": plan.files.len(), "ticked": ticked.len(), "of": rec.total,
                "packs": plan.new_packs.len(), "left_out": plan.left_out.len() }),
        );
        let store = &self.inner.store;
        if !self.settle_with_audits(vec![audit], |a| store.move_change_audits(&change, "applying", "applied", a)).await? {
            return Err(EngineError::Conflict("this import was settled by another process while it was written".into()));
        }
        self.inner.imports.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|k| k.id != ask.pid);
        self.inner.bus.publish("registry", None);
        self.inner.bus.publish("change", None);
        Ok(ImportedView {
            change,
            id,
            name,
            checks: seen.into_iter().collect(),
            reindex: plan.new_packs.clone(),
            left_out: plan.left_out.clone(),
        })
    }

    /// Settle an import row whose files could not all be put back: rolled back, the files that stayed named in the audit
    /// (`change.rolled_back`, as the startup settle does for a file it keeps).
    ///
    /// The automation's pause and its packs' holds stay in the store while those files do; the audit names the automation
    /// and the held packs so that [`Self::release_kept_imports`] can give them back once the files are gone.
    async fn settle_stuck(&self, change: &str, stuck: &[String], id: &str, held: &[String]) -> bool {
        let audit = AuditEntry::new(
            "hangar",
            "change.rolled_back",
            format!("change:{change}"),
            json!({ "change": change, "kept": stuck, "id": id, "held": held }),
        );
        let store = &self.inner.store;
        self.settle_with_audits(vec![audit], |a| store.roll_back_change_audits(change, a)).await.unwrap_or(false)
    }

    /// Give the store back what an import took: the holds this import took, and the id's state.
    async fn undo_store(&self, id: &str, held: &[String], before: &hangar_store::TriggerState, fired_at: chrono::DateTime<chrono::Utc>) {
        for k in held {
            let _ = self.inner.store.release_knowledge(k).await;
        }
        let fresh = before.last_fired_at.is_none() && !before.paused && before.last_polled_at.is_none();
        let _ = if fresh {
            self.inner.store.forget_trigger_state_written_at(id, fired_at).await.map(|_| ())
        } else {
            self.inner.store.set_trigger_state(id, before.clone()).await
        };
    }

    /// Why the home as loaded after the write is worse than the preview said: the automation did not load, or it has a
    /// problem the preview did not show, or something that loaded before no longer does.
    fn import_problem(
        before: &hangar_core::Registry,
        after: &hangar_core::Registry,
        id: &str,
        seen: &BTreeSet<String>,
    ) -> Option<EngineError> {
        let bad =
            |why: String| Some(EngineError::Invalid(format!("With this import the home would not load ({why}), so nothing was written")));
        if !after.automations.contains_key(id) {
            let why = after
                .problems
                .iter()
                .find(|p| p.file.contains(&format!("/{id}/")))
                .map_or_else(|| "it did not load".to_string(), |p| format!("{}: {}", p.file, p.message));
            return bad(why);
        }
        if let Some(lost) = before.automations.keys().find(|a| !after.automations.contains_key(*a)) {
            return bad(format!("{lost} stopped loading"));
        }
        for (kind, b, a) in [
            ("skill", before.skills.len(), after.skills.len()),
            ("guideline", before.guidelines.len(), after.guidelines.len()),
            ("pack", before.knowledge.len(), after.knowledge.len()),
        ] {
            if a < b {
                return bad(format!("a {kind} stopped loading"));
            }
        }
        let had: BTreeSet<String> = before.problems.iter().map(|p| format!("{}: {}", p.file, p.message)).collect();
        after.problems.iter().map(|p| format!("{}: {}", p.file, p.message)).find(|p| !had.contains(p) && !seen.contains(p)).and_then(bad)
    }

    /// Write the files of a plan: each folder created (never entered if it exists), each file new, `actions.yaml` over
    /// the text it was planned from. Returns what was written, to be put back, and why it stopped, if it did.
    #[allow(clippy::type_complexity)]
    fn write_import(&self, plan: &Plan) -> (Vec<Written>, Option<EngineError>) {
        let root = self.layout().root().to_path_buf();
        let mut written = Vec::new();
        let r = (|| -> Result<()> {
            for d in &plan.dirs {
                let path = root.join(d);
                if let Some(parent) = path.parent() {
                    crate::bundle::no_link_below(&root, parent, d)?;
                    std::fs::create_dir_all(parent).map_err(|e| EngineError::Io(format!("{d}: {e}")))?;
                }
                std::fs::create_dir(&path).map_err(|e| {
                    EngineError::Conflict(format!("{d} could not be made ({e}); it appeared while this was open: open the file again"))
                })?;
                written.push(Written::Dir(path));
            }
            for (rel, w) in &plan.files {
                let path = root.join(rel);
                if let Some(parent) = path.parent() {
                    crate::bundle::no_link_below(&root, parent, rel)?;
                    std::fs::create_dir_all(parent).map_err(|e| EngineError::Io(format!("{rel}: {e}")))?;
                }
                // The mode is set on the file before it is published: a stop never leaves a script that is not executable.
                write_new_atomic_mode(&path, &w.text, w.executable.then_some(0o755)).map_err(|e| crate::definitions::file_error(rel, e))?;
                written.push(Written::File(path.clone(), w.text.clone()));
            }
            if let Some((before, after)) = &plan.actions {
                let path = root.join(hangar_core::layout::ACTIONS_FILE);
                crate::bundle::no_link_below(&root, &path, hangar_core::layout::ACTIONS_FILE)?;
                match before {
                    Some(b) => write_atomic(&path, after, b),
                    None => write_new_atomic(&path, after),
                }
                .map_err(|e| crate::definitions::file_error(hangar_core::layout::ACTIONS_FILE, e))?;
                written.push(Written::Replaced(path, before.clone(), after.clone()));
            }
            Ok(())
        })();
        (written, r.err())
    }
}

/// What a write put in the home, newest last.
#[derive(Debug)]
enum Written {
    /// A folder this import made (and so everything inside it).
    Dir(PathBuf),
    File(PathBuf, String),
    /// `actions.yaml`: the text it had (none: it was not there) and the text it was given.
    Replaced(PathBuf, Option<String>, String),
}

/// Put everything back, newest first. What could not be put back is named.
fn put_back(written: &[Written]) -> Vec<String> {
    let mut stuck = Vec::new();
    for w in written.iter().rev() {
        let r = match w {
            Written::Replaced(p, Some(before), after) => write_atomic(p, before, after),
            Written::Replaced(p, None, after) => match std::fs::read(p) {
                Ok(now) if now == after.as_bytes() => std::fs::remove_file(p),
                Ok(_) => Err(std::io::Error::other("changed since it was written")),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            },
            // Files inside a folder this import made go with the folder; the others are removed only as written.
            Written::File(p, text) => match std::fs::read(p) {
                Ok(now) if now == text.as_bytes() => std::fs::remove_file(p),
                Ok(_) => Err(std::io::Error::other("changed since it was written")),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            },
            // A folder goes with what is in it only while nothing in it was kept.
            Written::Dir(p) if stuck.is_empty() => std::fs::remove_dir_all(p),
            Written::Dir(p) => std::fs::remove_dir(p),
        };
        if let Err(e) = r {
            stuck.push(format!("{}: {e}", p_of(w).display()));
        }
    }
    stuck
}

fn p_of(w: &Written) -> &Path {
    match w {
        Written::Dir(p) | Written::File(p, _) | Written::Replaced(p, ..) => p,
    }
}

// ---- undo, the card, and the settle at startup ----

/// The description subjects (`TagTarget::key`) of the definitions a plan writes.
fn description_subjects(plan: &Plan) -> Vec<String> {
    let mut out = Vec::new();
    for f in plan.files.keys() {
        let parts: Vec<&str> = f.split('/').collect();
        let subject = match parts.as_slice() {
            ["automations", id, "automation.yaml"] => Some(format!("automation:{id}")),
            ["automations", a, "skills", id, "SKILL.md"] => Some(format!("skill:{id}@{a}")),
            ["automations", a, "guidelines", g] => g.strip_suffix(".md").map(|id| format!("guideline:{id}@{a}")),
            ["skills", id, "SKILL.md"] => Some(format!("skill:{id}")),
            ["guidelines", g] => g.strip_suffix(".md").map(|id| format!("guideline:{id}")),
            ["knowledge", id, "knowledge.yaml"] => Some(format!("knowledge:{id}")),
            _ => None,
        };
        out.extend(subject);
    }
    out
}

/// The automation an import row made: the `automations/<id>/automation.yaml` of its journal.
fn automation_of(rec: &ChangeRecord) -> Option<String> {
    rec.files.iter().find_map(|f| {
        f.file.strip_prefix("automations/")?.strip_suffix("/automation.yaml").filter(|id| !id.contains('/')).map(String::from)
    })
}

/// Whether the automation was made by an import that is still applied (not undone).
pub(crate) async fn made_by_open_import(store: &hangar_store::Store, id: &str) -> bool {
    let prefix = format!("{}/{id}/automation.yaml", hangar_core::layout::AUTOMATIONS_DIR);
    let rows = store.changes_touching(IMPORT_HOME, &prefix, 5).await.unwrap_or_default();
    rows.iter().find(|r| automation_of(r).as_deref() == Some(id)).is_some_and(|r| r.state == "applied")
}

/// The packs an import row added.
fn packs_of(rec: &ChangeRecord) -> Vec<String> {
    rec.files.iter().filter_map(|f| f.file.strip_prefix("knowledge/")?.strip_suffix("/knowledge.yaml").map(String::from)).collect()
}

/// The ids an import row added to the home beside the automation, by kind.
fn made_of(rec: &ChangeRecord) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    for f in &rec.files {
        if let Some(rest) = f.file.strip_prefix("skills/").and_then(|r| r.strip_suffix("/SKILL.md")) {
            out.push(("skill", rest.to_string()));
        } else if let Some(g) = f.file.strip_prefix("guidelines/").and_then(|r| r.strip_suffix(".md")) {
            out.push(("guideline", g.to_string()));
        }
    }
    out.extend(packs_of(rec).into_iter().map(|k| ("knowledge", k)));
    out
}

impl Engine {
    fn import_path(&self, rel: &str) -> Result<PathBuf> {
        let ok = !rel.is_empty() && !rel.starts_with('/') && rel.split('/').all(|p| !p.is_empty() && p != "." && p != "..");
        if !ok {
            return Err(EngineError::Invalid(format!("{rel} is not a path inside the home")));
        }
        Ok(self.layout().root().join(rel))
    }

    async fn import_row(&self, change_id: &str) -> Result<ChangeRecord> {
        let rec = self.inner.store.change(change_id).await?.ok_or_else(|| EngineError::NotFound(format!("change {change_id}")))?;
        if rec.automation_id != IMPORT_HOME {
            return Err(EngineError::Invalid("this is not an import".into()));
        }
        Ok(rec)
    }

    /// Why Undo is refused for an applied import, if it is: a file changed since, a folder holds more than the import
    /// wrote, something outside the import now uses what it added, or the automation has run.
    async fn undo_problem(&self, rec: &ChangeRecord) -> Result<Option<String>> {
        let Some(id) = automation_of(rec) else { return Ok(Some("this import has no automation to take out".into())) };
        let r2 = rec.clone();
        let files = self.blocking(move |e| e.undo_file_problem(&r2)).await??;
        if files.is_some() {
            return Ok(files);
        }
        if self.inner.store.automation_has_history(&id).await? {
            return Ok(Some(format!("{id} has run or kept records since it was imported, so it is not taken out; delete it by hand")));
        }
        let reg = self.registry();
        for (kind, made) in made_of(rec) {
            if let Some(user) = reg.used_by(kind, &made).into_iter().find(|u| *u != id) {
                return Ok(Some(format!("{user} uses the {kind} `{made}` this import added")));
            }
        }
        for f in rec.files.iter().filter(|f| f.file == hangar_core::layout::ACTIONS_FILE) {
            let added: Vec<String> = hangar_core::yaml::from_str_guarded::<Option<hangar_core::spec::action::ActionsFile>>(&f.after)
                .ok()
                .flatten()
                .unwrap_or_default()
                .into_keys()
                .filter(|k| {
                    f.before
                        .as_deref()
                        .and_then(|b| {
                            hangar_core::yaml::from_str_guarded::<Option<hangar_core::spec::action::ActionsFile>>(b).ok().flatten()
                        })
                        .is_none_or(|b| !b.contains_key(k))
                })
                .collect();
            for a in added {
                if let Some(user) = reg.used_by("action", &a).into_iter().find(|u| *u != id) {
                    return Ok(Some(format!("{user} uses the action `{a}` this import added")));
                }
            }
        }
        Ok(None)
    }

    /// Every file as the import left it, and nothing else in the folders it made.
    fn undo_file_problem(&self, rec: &ChangeRecord) -> Result<Option<String>> {
        let listed: BTreeSet<&str> = rec.files.iter().filter(|f| !f.file.ends_with('/')).map(|f| f.file.as_str()).collect();
        for f in rec.files.iter().filter(|f| !f.file.ends_with('/')) {
            // Bytes against bytes: a file that is no longer text, or cannot be read, is a changed file, not an error.
            let current = match std::fs::read(self.import_path(&f.file)?) {
                Ok(t) => Some(t),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(_) => Some(b"\0unreadable".to_vec()),
            };
            // A file already as it was before is left (so an Undo that stopped halfway is finished by running it again).
            if current.as_deref() != Some(f.after.as_bytes()) && current.as_deref() != f.before.as_deref().map(str::as_bytes) {
                return Ok(Some(format!("{} changed since it was imported, so nothing is undone", f.file)));
            }
        }
        for d in rec.files.iter().filter(|f| f.file.ends_with('/')) {
            let dir = d.file.trim_end_matches('/');
            let mut stack = vec![(self.import_path(dir)?, dir.to_string())];
            while let Some((p, rel)) = stack.pop() {
                let Ok(rd) = std::fs::read_dir(&p) else { continue };
                for e in rd.filter_map(std::result::Result::ok) {
                    let name = e.file_name();
                    if hangar_core::registry::is_junk(&name) {
                        continue;
                    }
                    let here = format!("{rel}/{}", name.to_string_lossy());
                    if e.file_type().is_ok_and(|t| t.is_dir()) {
                        stack.push((e.path(), here));
                    } else if !listed.contains(here.as_str()) {
                        return Ok(Some(format!("{here} was added since it was imported, so nothing is undone")));
                    }
                }
            }
        }
        Ok(None)
    }

    /// The files Hangar writes nothing of its own into (no description) so that an Undo still finds each as the import
    /// left it, or `None` when that cannot be told (then nothing is written this time). Every file of an open import
    /// counts, the shared skills, guidelines and packs it added too (a description written into one would make Undo
    /// refuse), while the import is being written and while it is applied and the automation is still paused.
    pub(crate) async fn open_import_files(&self) -> Option<BTreeSet<PathBuf>> {
        let rows = match self.inner.store.open_change_files(IMPORT_HOME).await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("could not tell which files belong to an import that is still open, so nothing is described this time: {e}");
                return None;
            }
        };
        let mut by_change: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (change, _state, file) in rows {
            by_change.entry(change).or_default().push(file);
        }
        let mut out = BTreeSet::new();
        for files in by_change.values() {
            let id = files.iter().find_map(|f| {
                f.strip_prefix("automations/")?.strip_suffix("/automation.yaml").filter(|id| !id.contains('/')).map(String::from)
            });
            let Some(id) = id else { continue };
            if !self.inner.store.trigger_state(&id).await.is_ok_and(|s| s.paused) {
                continue;
            }
            out.extend(files.iter().filter(|f| !f.ends_with('/')).map(|f| self.layout().root().join(f)));
        }
        Some(out)
    }

    /// The card of an import on its automation's page.
    async fn import_card(&self, rec: &ChangeRecord) -> Result<ImportCard> {
        let undo_refused = if rec.state == "applied" { self.undo_problem(rec).await? } else { None };
        let mut reindex = Vec::new();
        for k in packs_of(rec) {
            if self.inner.store.knowledge_held(&k).await.unwrap_or(false) {
                reindex.push(k);
            }
        }
        Ok(ImportCard {
            change: rec.id.clone(),
            id: automation_of(rec).unwrap_or_default(),
            at: rec.applied_at,
            state: rec.state.clone(),
            reindex,
            undo_refused,
        })
    }

    /// Settle the imports whose writer is gone, while Hangar keeps running: a `hangar import` killed halfway (kill -9, a
    /// closed terminal) leaves its journal row `applying` with some of its files written, and nothing else would finish
    /// it until the next start. Called by every tick, by Undo and by the card; returns how many rows it settled.
    ///
    /// A writer of this process holds the edits lock for as long as it writes, so a lock that is free means none is;
    /// a `hangar import` of another process holds the foreground lock while it writes, so the same free
    /// `recovery_gate` the run sweep asks (`sweep_orphaned_runs`) means none is alive. What is settled is what the
    /// startup settles: every file at its new text took effect, anything else is put back.
    pub(crate) async fn settle_stale_imports(&self) -> usize {
        let Ok(_one_at_a_time) = self.inner.edits.try_lock() else { return 0 };
        self.settle_stale_imports_locked().await
    }

    /// [`Self::settle_stale_imports`] by a caller that holds the edits lock.
    async fn settle_stale_imports_locked(&self) -> usize {
        let open = || async {
            let rows = self.inner.store.applying_changes().await.unwrap_or_default();
            rows.into_iter().filter(|r| r.automation_id == IMPORT_HOME).collect::<Vec<ChangeRecord>>()
        };
        if open().await.is_empty() {
            return 0;
        }
        let Ok(_gate) = crate::authority::recovery_gate(self.layout().root()) else { return 0 };
        // Read again under the gate: a row another process settled, or began, while this one waited is not the one seen.
        let rows = open().await;
        let mut settled = 0;
        for rec in &rows {
            if self.settle_import_row(rec).await {
                settled += 1;
            }
        }
        if settled > 0 {
            self.reload();
            self.inner.bus.publish("registry", None);
            self.inner.bus.publish("change", None);
        }
        settled
    }

    /// The last import that made this automation, for its page.
    pub async fn last_import(&self, automation_id: &str) -> Result<Option<ImportCard>> {
        // A row left `applying` by a writer that is gone is settled before the card is drawn from it.
        self.settle_stale_imports().await;
        let prefix = format!("{}/{automation_id}/automation.yaml", hangar_core::layout::AUTOMATIONS_DIR);
        let rows = self.inner.store.changes_touching(IMPORT_HOME, &prefix, 5).await?;
        match rows.iter().find(|r| automation_of(r).as_deref() == Some(automation_id)) {
            Some(r) => Ok(Some(self.import_card(r).await?)),
            None => Ok(None),
        }
    }

    /// Undo an import: every file goes back to its exact bytes, only while each is as the import left it, and only while
    /// nothing outside the import uses what it made.
    ///
    /// Like the apply, it runs in a task the engine owns: a dropped request does not leave it halfway.
    pub async fn import_undo(&self, change_id: &str) -> Result<ImportCard> {
        let (me, change) = (self.clone(), change_id.to_string());
        tokio::spawn(async move { me.import_undo_owned(&change).await })
            .await
            .map_err(|e| EngineError::Io(format!("the undo task stopped: {e}")))?
    }

    async fn import_undo_owned(&self, change_id: &str) -> Result<ImportCard> {
        let _one_at_a_time = self.inner.edits.lock().await;
        // What is on disk now, not what was loaded a while ago: another automation may have linked what the import added.
        self.reload();
        let mut rec = self.import_row(change_id).await?;
        if rec.state == "applying" {
            // A writer that is gone left it so (this process's own writer holds the lock taken above): settle it first.
            self.settle_stale_imports_locked().await;
            rec = self.import_row(change_id).await?;
        }
        if rec.state != "applied" {
            return Err(EngineError::Conflict(match rec.state.as_str() {
                "reverted" => "this import is already undone".into(),
                "applying" => "this import is still being written by another Hangar process: try again when it has finished".into(),
                other => format!("this import is {other}, not applied"),
            }));
        }
        if let Some(why) = self.undo_problem(&rec).await? {
            return Err(EngineError::Conflict(why));
        }
        let r2 = rec.clone();
        self.blocking(move |e| e.undo_import_files(&r2)).await??;
        // The registry first: the scheduler must not see the automation's state given back while its folder is still known.
        self.reload();
        self.undo_store_of(&rec).await;
        let audit = AuditEntry::new(
            "me",
            "automation.import_undone",
            format!("automation:{}", automation_of(&rec).unwrap_or_default()),
            json!({ "change": rec.id, "files": rec.files.len() }),
        );
        let (store, at) = (&self.inner.store, self.now());
        if self.settle_with_audits(vec![audit], |a| store.revert_change_audits(change_id, at, a)).await? {
            self.inner.bus.publish("registry", None);
            self.inner.bus.publish("change", None);
        }
        let done = self.import_row(change_id).await?;
        self.import_card(&done).await
    }

    /// Put every file of an import back: `actions.yaml` to its old bytes, new files and folders removed.
    fn undo_import_files(&self, rec: &ChangeRecord) -> Result<()> {
        for f in rec.files.iter().filter(|f| !f.file.ends_with('/')) {
            let path = self.import_path(&f.file)?;
            let r = match &f.before {
                // Already as it was before (a first Undo got this far): nothing to swap.
                Some(b) if std::fs::read(&path).is_ok_and(|now| now == b.as_bytes()) => Ok(()),
                Some(b) => write_atomic(&path, b, &f.after),
                None => std::fs::remove_file(&path),
            };
            match r {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(crate::definitions::file_error(&f.file, e)),
                _ => {}
            }
        }
        for d in rec.files.iter().filter(|f| f.file.ends_with('/')).rev() {
            let path = self.import_path(d.file.trim_end_matches('/'))?;
            match std::fs::remove_dir_all(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(crate::definitions::file_error(&d.file, e)),
                _ => {}
            }
        }
        Ok(())
    }

    /// What an import took from the store: the holds on its packs and the id's pause.
    async fn undo_store_of(&self, rec: &ChangeRecord) {
        for k in packs_of(rec) {
            let _ = self.inner.store.release_knowledge(&k).await;
        }
        if let Some(id) = automation_of(rec) {
            let _ = self.inner.store.forget_trigger_state(&id).await;
        }
    }

    /// At startup: an import a stop caught between its first file and its end. Every file at its new text: it took
    /// effect. Otherwise what is at its new text is put back, the folders it made are removed when they hold nothing
    /// else, and the store gives back the hold and the pause; a file that is neither is kept and named.
    pub(crate) async fn settle_import_row(&self, rec: &ChangeRecord) -> bool {
        let r2 = rec.clone();
        let Ok(state) = self.blocking(move |e| e.import_state(&r2)).await else { return false };
        let Some(state) = state else {
            self.warn_import_unsettled("an import row names a file that is not a path inside the home");
            return false;
        };
        let id = automation_of(rec).unwrap_or_default();
        if state.kept.is_empty() && state.all_new {
            let audit = AuditEntry::new(
                "me",
                "automation.imported",
                format!("automation:{id}"),
                json!({ "change": rec.id, "automation": id, "files": rec.files.len(), "after_stop": true }),
            );
            let store = &self.inner.store;
            return self
                .settle_with_audits(vec![audit], |a| store.move_change_audits(&rec.id, "applying", "applied", a))
                .await
                .unwrap_or(false);
        }
        let r3 = rec.clone();
        if !self.blocking(move |e| e.import_put_back(&r3)).await.unwrap_or(false) {
            self.warn_import_unsettled("an import from before a stop could not be put back");
            return false;
        }
        // What the owner kept stays held and paused; the rest of the store is given back.
        if state.kept.is_empty() {
            self.undo_store_of(rec).await;
        }
        let audits = if state.kept.is_empty() {
            vec![]
        } else {
            vec![AuditEntry::new(
                "hangar",
                "change.rolled_back",
                format!("change:{}", rec.id),
                json!({ "change": rec.id, "kept": state.kept, "id": id, "held": packs_of(rec) }),
            )]
        };
        let store = &self.inner.store;
        self.settle_with_audits(audits, |a| store.roll_back_change_audits(&rec.id, a)).await.unwrap_or(false)
    }

    /// Say that an import row cannot be settled: it is tried by every tick, so it is said once in ten minutes.
    fn warn_import_unsettled(&self, what: &str) {
        let now = self.inner.clock.mono();
        let due = {
            let mut at = self.inner.import_warned.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let due = at.is_none_or(|t| now.since(t) >= Duration::from_secs(600));
            if due {
                *at = Some(now);
            }
            due
        };
        if due {
            tracing::warn!("{what}; it is tried again until it can be settled");
        }
    }

    /// The tick's look at [`Self::release_kept_imports`], at most once a minute.
    pub(crate) async fn release_kept_imports_now_and_then(&self) {
        let now = self.inner.clock.mono();
        let due = {
            let mut at = self.inner.import_kept_checked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let due = at.is_none_or(|t| now.since(t) >= Duration::from_secs(60));
            if due {
                *at = Some(now);
            }
            due
        };
        if due {
            self.release_kept_imports().await;
        }
    }

    /// Give back what the files an import left behind (rolled back, "kept": `change.rolled_back` with an `id` and the
    /// `held` packs) were holding in the store, once those files are gone: the automation's pause when its folder is
    /// gone and nothing loaded has its id, each pack's hold when its folder is gone. A row with everything given back is
    /// marked with an `import.kept_released` entry. Returns how many rows it finished.
    pub(crate) async fn release_kept_imports(&self) -> usize {
        use hangar_store::AuditFilter;
        let list = |prefix: &str, limit: usize| {
            self.inner.store.list_audit(AuditFilter { action_prefix: Some(prefix.into()), limit: Some(limit), ..Default::default() })
        };
        let (Ok(kept), Ok(done)) = (list("change.rolled_back", 200).await, list("import.kept_released", 1000).await) else { return 0 };
        let done: BTreeSet<String> = done.iter().filter_map(|a| a.detail["change"].as_str().map(String::from)).collect();
        let root = self.layout().root().to_path_buf();
        let mut finished = 0;
        for a in kept {
            let (Some(change), Some(id)) = (a.detail["change"].as_str(), a.detail["id"].as_str()) else { continue };
            // Only an import's row, and only what it named: ids that are plain names, never a path.
            if done.contains(change) || hangar_core::slug::validate(id).is_err() {
                continue;
            }
            if !self.inner.store.change(change).await.ok().flatten().is_some_and(|r| r.automation_id == IMPORT_HOME) {
                continue;
            }
            let mut all = true;
            for k in a.detail["held"].as_array().into_iter().flatten().filter_map(|k| k.as_str()) {
                if hangar_core::slug::validate(k).is_err() {
                    continue;
                }
                if root.join(hangar_core::layout::KNOWLEDGE_DIR).join(k).exists() {
                    all = false;
                } else {
                    let _ = self.inner.store.release_knowledge(k).await;
                }
            }
            if root.join(hangar_core::layout::AUTOMATIONS_DIR).join(id).exists() || self.registry().automations.contains_key(id) {
                all = false;
            } else {
                let _ = self.inner.store.forget_trigger_state(id).await;
            }
            if all {
                self.audit("hangar", "import.kept_released", format!("change:{change}"), json!({ "change": change, "id": id })).await;
                finished += 1;
            }
        }
        if finished > 0 {
            self.inner.bus.publish("change", None);
        }
        finished
    }

    /// Where each file of an import row stands: `None` when one cannot be read.
    fn import_state(&self, rec: &ChangeRecord) -> Option<ImportState> {
        let mut all_new = true;
        let mut kept = Vec::new();
        for f in rec.files.iter().filter(|f| !f.file.ends_with('/')) {
            let path = self.import_path(&f.file).ok()?;
            // A file that cannot be read is a file that is not as the import left it (kept and named), never a row that
            // stays `applying` for good; and bytes are compared with bytes.
            let now = match std::fs::read(&path) {
                Ok(t) => Some(t),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(_) => Some(b"\0unreadable".to_vec()),
            };
            if now.as_deref() != Some(f.after.as_bytes()) {
                all_new = false;
                if now.as_deref() != f.before.as_deref().map(str::as_bytes) {
                    kept.push(f.file.clone());
                }
            }
        }
        Some(ImportState { all_new, kept })
    }

    /// Put back what a stop left: files at their new text go, folders made go when nothing else is in them.
    fn import_put_back(&self, rec: &ChangeRecord) -> bool {
        let mut ok = true;
        for f in rec.files.iter().filter(|f| !f.file.ends_with('/')) {
            let Ok(path) = self.import_path(&f.file) else { continue };
            if std::fs::read(&path).ok().as_deref() != Some(f.after.as_bytes()) {
                continue;
            }
            let r = match &f.before {
                Some(b) => write_atomic(&path, b, &f.after),
                None => std::fs::remove_file(&path),
            };
            ok &= r.is_ok();
        }
        for d in rec.files.iter().filter(|f| f.file.ends_with('/')).rev() {
            if let Ok(path) = self.import_path(d.file.trim_end_matches('/')) {
                // Only what is empty after the files went: a folder with a file the owner added stays.
                let _ = remove_empty_tree(&path);
            }
        }
        ok
    }
}

#[derive(Debug)]
struct ImportState {
    all_new: bool,
    kept: Vec<String>,
}

/// Remove a folder and the folders inside it, only while no file is left in any of them.
fn remove_empty_tree(path: &Path) -> std::io::Result<()> {
    if let Ok(rd) = std::fs::read_dir(path) {
        for e in rd.filter_map(std::result::Result::ok) {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                let _ = remove_empty_tree(&e.path());
            }
        }
    }
    std::fs::remove_dir(path)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use hangar_store::{ChangeFile, Store};

    use super::*;

    fn engine(root: &Path) -> Engine {
        std::fs::write(root.join("hangar.yaml"), "min_free_disk_gb: 0\n").expect("write");
        Engine::builder(root).store(Store::in_memory().expect("store")).build().expect("engine")
    }

    async fn row(e: &Engine, id: &str, files: Vec<ChangeFile>) {
        let rec = ChangeRecord {
            id: id.into(),
            automation_id: IMPORT_HOME.into(),
            applied_at: chrono::Utc::now(),
            reverted_at: None,
            state: "applying".into(),
            sentence: format!("imported {id}"),
            files,
            included: 0,
            total: 0,
            widening_offered: 0,
            widening_ticked: 0,
            checked: "import".into(),
            cost_usd: None,
        };
        e.store().add_change(rec).await.expect("row");
    }

    fn file(p: &str, after: &str) -> ChangeFile {
        ChangeFile { file: p.into(), before: None, after: after.into() }
    }

    /// #108 review F4: a tick during a live apply of this process (which holds the edits lock) settles nothing.
    #[tokio::test]
    async fn a_tick_during_a_live_apply_settles_nothing() {
        let t = tempfile::tempdir().expect("tempdir");
        let e = engine(t.path());
        std::fs::create_dir_all(t.path().join("automations/live")).expect("mkdir");
        std::fs::write(t.path().join("automations/live/automation.yaml"), "name: Live\n").expect("write");
        row(&e, "c-live", vec![file("automations/live/automation.yaml", "name: Live\n")]).await;
        {
            let _writing = e.inner.edits.lock().await;
            assert_eq!(e.settle_stale_imports().await, 0);
            assert_eq!(e.store().change("c-live").await.expect("row").expect("row").state, "applying");
        }
        assert_eq!(e.settle_stale_imports().await, 1, "no writer holds the lock now");
        assert_eq!(e.store().change("c-live").await.expect("row").expect("row").state, "applied");
        assert_eq!(e.settle_stale_imports().await, 0, "and a settled row is not settled twice");
    }

    /// An import whose files could not all be put back is settled as rolled back with those files named, never as applied.
    #[tokio::test]
    async fn an_import_that_could_not_be_put_back_is_settled_as_kept_not_applied() {
        let t = tempfile::tempdir().expect("tempdir");
        let e = engine(t.path());
        row(&e, "c-stuck", vec![file("automations/s/automation.yaml", "name: S\n")]).await;
        assert!(e.settle_stuck("c-stuck", &["automations/s/automation.yaml: permission denied".into()], "s", &[]).await);
        assert_eq!(e.store().change("c-stuck").await.expect("row").expect("row").state, "rolled_back");
        assert!(e.store().applying_changes().await.expect("rows").is_empty());
        let audits = e.store().list_audit(Default::default()).await.expect("audit");
        let said = audits.iter().find(|a| a.action == "change.rolled_back").expect("an audit entry");
        assert!(said.detail.to_string().contains("permission denied"), "{said:?}");
        assert_eq!(e.settle_stale_imports().await, 0, "the files that stayed are not read as an import that took effect");
    }

    /// #108 review 4.1: what a kept import held in the store is given back once its files are gone, and not before.
    #[tokio::test]
    async fn what_a_kept_import_held_is_released_once_its_files_are_gone() {
        let t = tempfile::tempdir().expect("tempdir");
        let e = engine(t.path());
        std::fs::create_dir_all(t.path().join("automations/kept1")).expect("mkdir");
        std::fs::create_dir_all(t.path().join("knowledge/pk")).expect("mkdir");
        row(&e, "c-kept", vec![file("automations/kept1/automation.yaml", "name: K\n")]).await;
        e.store().set_trigger_state("kept1", hangar_store::TriggerState { paused: true, ..Default::default() }).await.expect("state");
        e.store().hold_knowledge("pk", chrono::Utc::now()).await.expect("hold");
        assert!(e.settle_stuck("c-kept", &["automations/kept1/automation.yaml: denied".into()], "kept1", &["pk".into()]).await);
        // The files are still there: the pause and the hold stay.
        assert_eq!(e.release_kept_imports().await, 0);
        assert!(e.store().known_automation_ids().await.expect("ids").contains(&"kept1".to_string()));
        assert!(e.store().knowledge_held("pk").await.expect("held"));
        // The pack's folder goes first: its hold is given back, the automation's pause is not.
        std::fs::remove_dir_all(t.path().join("knowledge/pk")).expect("rm");
        assert_eq!(e.release_kept_imports().await, 0);
        assert!(!e.store().knowledge_held("pk").await.expect("held"));
        assert!(e.store().known_automation_ids().await.expect("ids").contains(&"kept1".to_string()));
        // Then the automation's: everything is given back, once.
        std::fs::remove_dir_all(t.path().join("automations/kept1")).expect("rm");
        assert_eq!(e.release_kept_imports().await, 1);
        assert!(!e.store().known_automation_ids().await.expect("ids").contains(&"kept1".to_string()), "the id is free again");
        assert_eq!(e.release_kept_imports().await, 0, "and not again");
        let audits = e.store().list_audit(Default::default()).await.expect("audit");
        assert!(audits.iter().any(|a| a.action == "import.kept_released"));
    }

    /// #108 review 4.2: a row that names a path outside the home is warned about like any other that cannot be settled.
    #[tokio::test]
    async fn a_row_with_a_path_outside_the_home_is_warned_about_not_silently_skipped() {
        let t = tempfile::tempdir().expect("tempdir");
        let e = engine(t.path());
        row(&e, "c-odd", vec![file("automations/../outside.md", "x\n")]).await;
        assert!(e.inner.import_warned.lock().expect("lock").is_none());
        assert_eq!(e.settle_stale_imports().await, 0);
        assert!(e.inner.import_warned.lock().expect("lock").is_some(), "said");
    }

    /// A row that cannot be put back is tried by every tick but said once in a while.
    #[tokio::test]
    async fn a_row_that_cannot_be_put_back_is_warned_about_once_in_a_while() {
        let t = tempfile::tempdir().expect("tempdir");
        let e = engine(t.path());
        let dir = t.path().join("automations/half");
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::write(dir.join("automation.yaml"), "name: Half\n").expect("write");
        row(&e, "c-half", vec![file("automations/half/automation.yaml", "name: Half\n"), file("automations/half/b.md", "b\n")]).await;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).expect("chmod");
        if std::fs::write(dir.join("probe"), "x").is_ok() {
            return; // a user that ignores permissions (root) cannot make a removal fail this way
        }
        assert_eq!(e.settle_stale_imports().await, 0, "it cannot be put back, so it stays for the next tick");
        let first = *e.inner.import_warned.lock().expect("lock");
        assert!(first.is_some(), "said");
        assert_eq!(e.settle_stale_imports().await, 0);
        assert_eq!(*e.inner.import_warned.lock().expect("lock"), first, "not said again at the next tick");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        assert_eq!(e.settle_stale_imports().await, 1, "and settled as soon as it can be");
    }
}

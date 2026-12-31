//! The decision table at work (`hangar_core::decision_table`): which of the owner's rows apply to a run's case, what
//! the run is told of them, which drafts they hold or keep from being proposed, and the owner's edits to the table.
//!
//! A row only ever restricts. The rows a draft is held to are the ones that applied when its run started (recorded
//! in `RunContext::table`, what the run was told) and any that apply now from the definitions as they are (a row
//! added while the run went on holds its drafts too): never fewer than either.

use std::collections::BTreeSet;

use hangar_core::decision_table::{self as core, Outcome, Row};
use hangar_core::model::{AuditEntry, Case, Draft, Run};
use serde::Serialize;
use serde_json::json;

use crate::{Engine, EngineError, Result};

/// The task-prompt section for the rows that apply to a run's case; `None` when none does. The owner's own words,
/// from their own file: rules, not data.
pub fn table_section(rows: &[Row]) -> Option<String> {
    if rows.is_empty() {
        return None;
    }
    let mut s = String::from(
        "\n## Your owner's decision table\n\nRules your owner made from their own decisions on cases like this one. They apply to this case: follow them.\n",
    );
    for r in rows {
        let words = r.words.trim();
        let line = match (r.outcome, r.action.as_deref()) {
            (Outcome::Tell, _) => format!("- {words}"),
            (Outcome::Hold, Some(a)) => format!("- A `{a}` draft for this case waits for your owner, whatever its policy: {words}"),
            (Outcome::Hold, None) => format!("- Any draft for this case waits for your owner, whatever its policy: {words}"),
            (Outcome::Never, Some(a)) => format!("- Do not propose a `{a}` draft for this case: it would be refused. {words}"),
            (Outcome::Never, None) => format!("- Do not propose any draft for this case: it would be refused. {words}"),
        };
        s.push_str(&line);
        s.push('\n');
    }
    Some(s)
}

/// What the table says about one draft (`Engine::table_hold`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableHold {
    /// A row holds it.
    Held,
    /// Whether a row does could not be read.
    Unread,
}

/// The tables read in one list or batch call, by run: each run's rows are read once, not once per draft.
#[derive(Debug, Default)]
pub struct TableCache(std::sync::Mutex<std::collections::HashMap<String, std::result::Result<Vec<Row>, String>>>);

/// Why a draft waits when the table cannot be checked for it.
pub(crate) const UNREADABLE: &str = "Waiting for you: Hangar could not read its run or case to check your decision table.";

/// Why the table keeps a draft from going on its own.
pub(crate) enum Stop {
    /// A row that holds or refuses it.
    Row(Row),
    /// Its run or case could not be read, so whether a row applies cannot be told.
    Unreadable,
}

impl Stop {
    /// What the draft says while it waits for the owner (a refusing row waits too once a draft is on its way).
    pub(crate) fn held(&self) -> String {
        match self {
            Stop::Row(r) => format!("Held by your decision table: “{}”", r.words.trim()),
            Stop::Unreadable => UNREADABLE.into(),
        }
    }

    /// What the draft says when it is refused: only a `never` row refuses.
    pub(crate) fn refusal(&self) -> Option<String> {
        match self {
            Stop::Row(r) if r.outcome == Outcome::Never => Some(format!("Never proposed: your decision table says “{}”", r.words.trim())),
            _ => None,
        }
    }
}

/// What the table does to a draft of `action`, given the rows its run is held to (`Err`: which apply cannot be told,
/// so it waits for the owner). The one rule ingest and every later check apply.
pub(crate) fn stop_for(rows: &std::result::Result<Vec<Row>, String>, action: &str) -> Option<Stop> {
    match rows {
        Err(_) => Some(Stop::Unreadable),
        Ok(rows) => core::for_draft(rows, action).cloned().map(Stop::Row),
    }
}

/// One change the owner makes to a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableChange {
    Add(Row),
    /// Remove row `index` (0-based), which must still be this row.
    Remove(usize, Row),
    /// Turn the draft check (`draft_check`) on or off.
    Check(bool),
}

/// The exact change, as previewed or written.
#[derive(Debug, Clone, Serialize)]
pub struct TablePreview {
    pub file: String,
    pub diff: String,
    pub hash: String,
    /// The audit row of a change that was written; `None` for a preview.
    pub audit: Option<String>,
}

/// A row made from one of the owner's decisions, for them to change before it is added.
#[derive(Debug, Clone, Serialize)]
pub struct RuleDraft {
    pub row: Row,
    /// Every word the row could name, those it names first: the owner ticks or unticks each.
    pub words: Vec<String>,
    /// The home's actions, for a row about one of them.
    pub actions: Vec<String>,
}

impl<S: crate::Scope> Engine<S> {
    /// The rows of `run`'s automation's table that apply to its case, from the definitions as they are now.
    pub(crate) fn table_now(&self, run: &Run, case: Option<&Case>) -> Vec<Row> {
        let situation = crate::precedents::situation_of(run, case);
        self.policy_now().automation_spec(&run.automation_id).map(|s| core::applying(&s.decision_table, &situation)).unwrap_or_default()
    }

    /// The rows `run`'s drafts are held to: those it was told when it started and any that apply now. `Err` (why)
    /// when its case cannot be read, so whether a row applies cannot be told: its drafts then wait for the owner.
    pub(crate) async fn table_for(&self, run: &Run) -> std::result::Result<Vec<Row>, String> {
        let case = match &run.case_id {
            Some(id) => Some(self.inner.store.get_case(id).await.map_err(|_| UNREADABLE.to_string())?),
            None => None,
        };
        let mut rows = run.context.table.clone().unwrap_or_default();
        for r in self.table_now(run, case.as_ref()) {
            if !rows.contains(&r) {
                rows.push(r);
            }
        }
        Ok(rows)
    }

    /// Whether the decision table keeps a draft that could go on its own from going now, and why: a row that
    /// refuses it or holds it, or (failing closed) a run or case that cannot be read. Asked by a countdown and before
    /// every automatic send (at once, or at the end of an autopilot's undo window), so a row added after the draft
    /// was made stops it too.
    pub(crate) async fn table_holds(&self, d: &Draft) -> Option<Stop> {
        let Ok(run) = self.inner.store.get_run(&d.run_id).await else { return Some(Stop::Unreadable) };
        stop_for(&self.table_for(&run).await, &d.action)
    }

    /// What the decision table says about `d`, reading its run's table once per run through `cache`: the Inbox tags it,
    /// a batch leaves it out and no chat or notification offers it buttons.
    pub async fn table_hold(&self, d: &Draft, cache: &TableCache) -> Option<TableHold> {
        let cached = cache.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&d.run_id).cloned();
        let rows = match cached {
            Some(rows) => rows,
            None => {
                let rows = match self.inner.store.get_run(&d.run_id).await {
                    Ok(run) => self.table_for(&run).await,
                    Err(_) => Err(UNREADABLE.to_string()),
                };
                cache.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(d.run_id.clone(), rows.clone());
                rows
            }
        };
        stop_for(&rows, &d.action).map(|s| match s {
            Stop::Row(_) => TableHold::Held,
            Stop::Unreadable => TableHold::Unread,
        })
    }
}

impl Engine {
    /// Change one automation's decision table: the exact change is previewed (`dry_run`), and written only with the
    /// file's hash as previewed, atomically, reloaded and undone if it would not load. Audited.
    pub async fn edit_decision_table(
        &self,
        automation_id: &str,
        change: TableChange,
        hash: Option<&str>,
        dry_run: bool,
    ) -> Result<TablePreview> {
        if let TableChange::Add(row) = &change {
            let problems = row.validate();
            if !problems.is_empty() {
                return Err(EngineError::Invalid(problems.join("; ")));
            }
            if let Some(a) = &row.action
                && !self.registry().actions.contains_key(a)
            {
                return Err(EngineError::Invalid(format!("`{a}` is not an action in actions.yaml")));
            }
        }
        if !dry_run && hash.is_none() {
            return Err(EngineError::Invalid("send the hash shown with the preview".into()));
        }
        let path = self.automation_file_of(automation_id)?;
        let rel = self.layout().relative(&path);
        let original = crate::definitions::read_lf(&path, &rel)?;
        // What the table holds decides first: a row no longer as shown, or a decision that is a rule already, is a
        // conflict with the file as it is, not a bad request.
        let apply = |t: &str| -> Result<String> {
            let rows = core::rows_in(t);
            match &change {
                TableChange::Add(row) => {
                    if row.from.is_some() && rows.iter().any(|r| r.from == row.from) {
                        return Err(EngineError::Conflict("that decision is a rule already".into()));
                    }
                    core::add_row(t, row).map_err(EngineError::Invalid)
                }
                TableChange::Remove(i, row) => {
                    if rows.get(*i) != Some(row) {
                        return Err(EngineError::Conflict("that row is not in the table as it was shown: look at the table again".into()));
                    }
                    core::remove_row(t, *i, row).map_err(EngineError::Invalid)
                }
                TableChange::Check(on) => {
                    let entry = on.then_some("draft_check: true");
                    let edited =
                        hangar_core::tag_edit::set_top_entry(t, hangar_core::draft_check::KEY, entry, &["decision_table", "permissions"]);
                    if hangar_core::endings::normalized(&edited) == hangar_core::endings::normalized(t) {
                        let state = if *on { "on" } else { "off" };
                        return Err(EngineError::Conflict(format!("the draft check is {state} already: look at the automation again")));
                    }
                    Ok(edited)
                }
            }
        };
        let edited = apply(&original)?;
        let preview = TablePreview {
            file: rel.clone(),
            diff: hangar_core::tag_edit::line_diff(&original, &edited),
            hash: crate::tune::sha(&original),
            audit: None,
        };
        if dry_run {
            return Ok(preview);
        }
        let want = hash.map(str::to_string);
        let stale = || EngineError::Conflict(format!("{rel} changed since this was shown: look at the change again"));
        let what = match &change {
            TableChange::Add(_) => "adding a row to the decision table",
            TableChange::Remove(..) => "removing a row from the decision table",
            TableChange::Check(true) => "turning the draft check on",
            TableChange::Check(false) => "turning the draft check off",
        };
        self.edit_definition(
            &path,
            |t| {
                if want.as_deref() != Some(crate::tune::sha(t).as_str()) {
                    return Err(stale());
                }
                apply(t)
            },
            what,
        )
        .await?;
        let (action, detail) = match &change {
            TableChange::Add(r) => ("decision_table.added", json!({ "automation": automation_id, "file": rel, "row": r, "index": null })),
            TableChange::Remove(i, r) => {
                ("decision_table.removed", json!({ "automation": automation_id, "file": rel, "row": r, "index": i }))
            }
            TableChange::Check(on) => {
                (if *on { "draft_check.on" } else { "draft_check.off" }, json!({ "automation": automation_id, "file": rel }))
            }
        };
        let entry = AuditEntry::new("me", action, format!("automation:{automation_id}"), detail);
        let audit_id = entry.id.clone();
        let audit = match self.inner.store.audit(entry).await {
            Ok(()) => Some(audit_id),
            Err(e) => {
                tracing::warn!("could not write the audit log: {e}");
                None
            }
        };
        self.inner.bus.publish("automation", Some(automation_id));
        Ok(TablePreview { audit, ..preview })
    }

    /// A row made from one of the decisions `run_id` was given (`source`, as `context.precedents` names it), for the
    /// owner to change before adding it: the words that made it alike (the case's words both share, the automation's
    /// own name left out), the draft's action for a rejected draft, hold for a rejected draft and tell otherwise, and
    /// the owner's own words.
    pub async fn rule_from_precedent(&self, run_id: &str, source: &str) -> Result<RuleDraft> {
        let run = self.inner.store.get_run(run_id).await?;
        if !run.context.precedents.iter().flatten().any(|s| s == source) {
            return Err(EngineError::NotFound(format!("a decision {source} given to this run")));
        }
        let given = self.precedents_given(&run).await;
        let p = given
            .iter()
            .find(|p| p.source == source)
            .ok_or_else(|| EngineError::NotFound("that decision is no longer kept (deleted or reopened since)".into()))?;
        let case = match &run.case_id {
            Some(id) => self.inner.store.get_case(id).await.ok(),
            None => None,
        };
        let reg = self.registry();
        let name = reg.automations.get(&run.automation_id).map(|a| a.spec.name.clone()).unwrap_or_default();
        let named = hangar_core::precedent::words(&format!("{name} {}", run.automation_id));
        let theirs: BTreeSet<String> = hangar_core::precedent::words(&p.situation).difference(&named).cloned().collect();
        let mine = hangar_core::precedent::words(&crate::precedents::situation_of(&run, case.as_ref()));
        let shared: Vec<String> = theirs.intersection(&mine).cloned().collect();
        let words: Vec<String> = shared.iter().cloned().chain(theirs.iter().filter(|w| !shared.contains(w)).cloned()).collect();
        let about: Vec<String> = shared.into_iter().take(core::MAX_ABOUT).collect();
        // The rejected draft's action, for a rejection; an action no longer defined drafts nothing, so no row for it.
        let rejected = match source.strip_prefix("signal:") {
            Some(id) => self.inner.store.signals_by_id(&[id.to_string()]).await.ok().and_then(|s| s.into_iter().next()),
            None => None,
        };
        let draft = rejected.filter(|s| s.kind == hangar_core::analyse::SignalKind::DraftRejected).and_then(|s| s.draft_id);
        let action = match draft {
            Some(d) => self.inner.store.get_draft(&d).await.ok().map(|d| d.action).filter(|a| reg.actions.contains_key(a)),
            None => None,
        };
        let outcome = if action.is_some() { Outcome::Hold } else { Outcome::Tell };
        // `cut` adds an ellipsis: one character fewer, so the row stays within the limit.
        let one_line: String = p.words.split_whitespace().collect::<Vec<_>>().join(" ");
        let row = Row {
            about,
            action,
            outcome,
            words: hangar_core::analyse::cut(&one_line, core::MAX_WORDS - 1),
            from: Some(source.to_string()),
        };
        let actions: Vec<String> = reg.actions.keys().cloned().collect();
        Ok(RuleDraft { row, words, actions })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_outcome_is_told_in_its_own_words() {
        let row = |outcome, action: Option<&str>| Row {
            about: vec!["vote".into()],
            action: action.map(String::from),
            outcome,
            words: "Mine.".into(),
            from: None,
        };
        let told = table_section(&[
            row(Outcome::Tell, None),
            row(Outcome::Hold, Some("reply")),
            row(Outcome::Hold, None),
            row(Outcome::Never, Some("reply")),
            row(Outcome::Never, None),
        ])
        .expect("told");
        for line in [
            "- Mine.",
            "- A `reply` draft for this case waits for your owner, whatever its policy: Mine.",
            "- Any draft for this case waits for your owner, whatever its policy: Mine.",
            "- Do not propose a `reply` draft for this case: it would be refused. Mine.",
            "- Do not propose any draft for this case: it would be refused. Mine.",
        ] {
            assert!(told.contains(line), "{line}\n{told}");
        }
        assert_eq!(table_section(&[]), None);
        assert_eq!(Stop::Unreadable.held(), UNREADABLE);
        assert_eq!(Stop::Unreadable.refusal(), None);
        assert_eq!(Stop::Row(row(Outcome::Never, None)).refusal().as_deref(), Some("Never proposed: your decision table says “Mine.”"));
        assert_eq!(Stop::Row(row(Outcome::Hold, None)).refusal(), None);
        // A run whose rows cannot be told holds every draft; rows that speak for none hold nothing.
        assert!(matches!(stop_for(&Err("unreadable".into()), "reply"), Some(Stop::Unreadable)));
        assert!(stop_for(&Ok(vec![row(Outcome::Hold, Some("post"))]), "reply").is_none());
        assert!(matches!(stop_for(&Ok(vec![row(Outcome::Never, None)]), "reply"), Some(Stop::Row(_))));
    }
}

//! Precedents (`hangar_core::precedent`): the owner's earlier decisions, with their own words, on the most similar
//! cases of a run's automation, read where those decisions live, as they stand now:
//! - a draft rejected with a reason (its `signals` row, through the same trust filter as learned rules), while the
//!   draft is still rejected;
//! - an item dropped with a reason, read from the item itself: an item deleted or reopened since is no decision, and
//!   its text is never read again (`.agents/rules/security.md`: deleted text is gone);
//! - a re-run the owner started with a note (not its retries, which copy the note);
//! - a case the owner closed with a reason.
//!
//! Never a reason Hangar wrote itself, nor anything from a run that tripped or a flagged case; when that cannot be
//! told (a record that cannot be read), the decision is left out. A run on an AI tool is given them in its task prompt
//! as data (`prompt::precedents_section`) and records their sources (`RunContext::precedents`); the run page reads
//! them back by those sources.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use hangar_core::analyse::{Signal, SignalKind, cut};
use hangar_core::enums::{CaseCloser, DraftStatus, ItemStatus};
use hangar_core::kindex::strip_hidden;
use hangar_core::model::{Case, Run, RunKind};
use hangar_core::precedent::{self, Kind, Precedent};
use hangar_store::{CaseFilter, RunFilter};

use crate::Engine;

/// The longest situation or owner's words a run is given, in characters (a long pasted note is cut, not repeated).
const MAX_TEXT: usize = 500;

/// Outside or owner text as a precedent holds it: invisible characters out, cut to [`MAX_TEXT`].
fn clean(text: &str) -> String {
    cut(strip_hidden(text).trim(), MAX_TEXT)
}

/// What a run is about, by its title: a re-run's is its run's, without Hangar's "Re-run:" label.
fn title_of(run: &Run) -> &str {
    run.title.trim_start_matches("Re-run: ")
}

/// The run's own titles: its title, its event's title and its case's title.
fn titles_of(run: &Run, case: Option<&Case>) -> Vec<String> {
    let mut s = vec![title_of(run).to_string()];
    if let Some(t) = run.event.as_ref().and_then(|e| e.get("title")).and_then(|t| t.as_str()) {
        s.push(t.to_string());
    }
    if let Some(c) = case {
        s.push(c.title.clone());
    }
    s
}

/// The text inputs of a run, outside text.
fn text_inputs(run: &Run) -> Vec<String> {
    run.inputs.as_object().map(|o| o.values().filter_map(|v| v.as_str()).map(String::from).collect()).unwrap_or_default()
}

/// The words a run's situation is made of: its title, its text inputs, its event's title and its case's title.
pub(crate) fn situation_of(run: &Run, case: Option<&Case>) -> String {
    let mut s = titles_of(run, case);
    s.extend(text_inputs(run));
    s.join("\n")
}

/// What `precedent::pick` matches a run on: its titles, then at most [`precedent::MAX_INPUT_WORDS`] words of its text
/// inputs (outside text must not drown the titles), and the titles alone.
pub(crate) fn matching_of(run: &Run, case: Option<&Case>) -> (String, String) {
    let titles = titles_of(run, case).join("\n");
    // The first words of the inputs, in the order they are written (not the alphabet's).
    let inputs: Vec<String> =
        precedent::words_in_order(&text_inputs(run).join("\n")).into_iter().take(precedent::MAX_INPUT_WORDS).collect();
    (format!("{titles}\n{}", inputs.join(" ")), titles)
}

/// A re-run's note as a decision: `None` for a run that is no re-run, or one Hangar retried on its own. A retry of a
/// re-run copies its note; the two count once (`Engine::decisions_of` keeps the first).
fn decision_of_note(r: &Run) -> Option<Precedent> {
    let note = r.context.note.as_deref().filter(|n| !n.trim().is_empty())?;
    if r.context.rerun_of.is_none() || r.context.auto_retry.is_some() {
        return None;
    }
    Some(Precedent {
        kind: Kind::Noted,
        at: r.created_at,
        situation: clean(title_of(r)),
        words: clean(note),
        source: format!("run:{}", r.id),
        case_id: r.case_id.clone(),
        link: format!("#/runs/{}", r.id),
    })
}

/// A case the owner closed, saying why, as a decision.
fn decision_of_case(c: &Case) -> Option<Precedent> {
    let closed = c.closed.as_ref().filter(|x| x.by == CaseCloser::Me && !x.reason.trim().is_empty())?;
    Some(Precedent {
        kind: Kind::Closed,
        at: closed.at,
        situation: clean(&c.title),
        words: clean(&closed.reason),
        source: format!("case:{}", c.id),
        case_id: Some(c.id.clone()),
        link: format!("#/cases/{}", c.id),
    })
}

impl<S: crate::Scope> Engine<S> {
    /// A rejected draft's or dropped item's decision, as it stands now: `None` when the draft is no longer rejected,
    /// the item is gone, reopened or has no reason of the owner's, or its run cannot be read.
    async fn decision_of_signal(&self, s: &Signal) -> Option<Precedent> {
        let store = &self.inner.store;
        let run = match &s.run_id {
            Some(id) => Some(store.get_run(id).await.ok()?),
            None => None,
        };
        let (kind, about, words, link) = match s.kind {
            SignalKind::DraftRejected => {
                let d = store.get_draft(s.draft_id.as_deref()?).await.ok()?;
                if d.status != DraftStatus::Rejected {
                    return None;
                }
                (Kind::Rejected, d.subject.clone(), s.detail.clone(), format!("#/inbox/{}?show=decided", d.id))
            }
            SignalKind::ItemDropped => {
                // The item's id is kept where a draft's would be (`SignalKind::ItemDropped`).
                let item = store.get_item(s.draft_id.as_deref()?).await.ok()?;
                let reason = item.drop_reason.clone().filter(|_| item.status == ItemStatus::Dropped)?;
                (Kind::Dropped, Some(item.title.clone()), reason, format!("#/items/{}", item.id))
            }
            _ => return None,
        };
        if words.trim().is_empty() || crate::change::system_reason(&words) {
            return None;
        }
        let situation = [about, run.as_ref().map(|r| title_of(r).to_string())].into_iter().flatten().collect::<Vec<_>>().join("\n");
        Some(Precedent {
            kind,
            at: s.at,
            situation: clean(&situation),
            words: clean(&words),
            source: format!("signal:{}", s.id),
            case_id: run.and_then(|r| r.case_id),
            link,
        })
    }

    /// Every decision of the owner's, with their words, on `automation_id` from [`precedent::DAYS`] before `until`
    /// until then (a decision made at `until` too), newest first. `None` when what tells them apart cannot be read
    /// (the signals, which runs tripped, which cases are flagged): then none is given, never an unchecked one.
    pub(crate) async fn decisions_of(&self, automation_id: &str, until: DateTime<Utc>) -> Option<Vec<Precedent>> {
        let store = &self.inner.store;
        let since = until - chrono::Duration::days(precedent::DAYS);
        let in_window = |at: DateTime<Utc>| at >= since && at <= until;
        let mut out = Vec::new();
        let signals = store.signals(&format!("automation:{automation_id}"), since).await.ok()?;
        let signals: Vec<Signal> = signals
            .into_iter()
            .filter(|s| matches!(s.kind, SignalKind::DraftRejected | SignalKind::ItemDropped) && in_window(s.at))
            .collect();
        for s in self.trusted(signals).await.ok()? {
            out.extend(self.decision_of_signal(&s).await);
        }
        let flagged = store.flagged_case_ids(Some(automation_id)).await.ok()?;
        // Every run with a note in the window: made by hand, so few, and none left out by a cap.
        let runs = store
            .list_runs(RunFilter { automation_id: Some(automation_id.to_string()), with_note: true, uncapped: true, ..Default::default() })
            .await
            .ok()?;
        let noted: Vec<(Precedent, Option<String>)> = runs
            .iter()
            .filter(|r| in_window(r.created_at) && !r.case_id.as_ref().is_some_and(|c| flagged.contains(c)))
            .filter_map(|r| decision_of_note(r).map(|p| (p, r.context.rerun_of.clone())))
            .collect();
        // Neither the re-run nor the run it re-ran may have tripped: the note is about what that run saw.
        let ids: Vec<String> =
            noted.iter().flat_map(|(p, of)| std::iter::once(p.source["run:".len()..].to_string()).chain(of.clone())).collect();
        let suspect = store.suspect_among(&ids).await.ok()?;
        out.extend(
            noted
                .into_iter()
                .filter(|(p, of)| !suspect.contains(&p.source["run:".len()..]) && !of.as_ref().is_some_and(|o| suspect.contains(o)))
                .map(|(p, _)| p),
        );
        let cases = store
            // Every case closed in the window: a cap would leave out the owner's older closes, silently (#108 RS-F01).
            .list_cases(CaseFilter {
                automation_id: Some(automation_id.to_string()),
                closed_after: Some(since),
                uncapped: true,
                ..Default::default()
            })
            .await
            .ok()?;
        out.extend(cases.iter().filter(|c| !flagged.contains(&c.id)).filter_map(decision_of_case).filter(|p| in_window(p.at)));
        // One decision once: the same words about the same thing count once, as first written (a retry of a re-run
        // copies its note and title).
        let mut seen = HashSet::new();
        out.sort_by_key(|p| p.at);
        out.retain(|p| seen.insert((p.kind, p.words.clone(), p.case_id.clone(), p.situation.clone())));
        out.reverse();
        Some(out)
    }

    /// The precedents to give `run`: the owner's decisions on the most similar earlier cases of its automation
    /// (`precedent::pick`), never one made on this run itself nor its own note again (a retry's copy). A trial's twin
    /// is given those of its real run's (`context.precedents`) that still pass every check, so the two compare on
    /// the same prompt. `None`: not looked for (an eval, a shadow run, a twin of a run given none) or not readable.
    pub(crate) async fn precedents_for(&self, run: &Run, case: Option<&Case>) -> Option<Vec<Precedent>> {
        let all = match run.kind {
            RunKind::Real | RunKind::Trial => self.decisions_of(&run.automation_id, self.now()).await?,
            _ => return None,
        };
        if run.kind == RunKind::Trial {
            let sources = run.context.precedents.as_ref()?;
            return Some(sources.iter().filter_map(|s| all.iter().find(|p| &p.source == s).cloned()).collect());
        }
        let mine = format!("run:{}", run.id);
        let own_note = run.context.note.as_deref().map(clean);
        let candidates: Vec<Precedent> =
            all.into_iter().filter(|p| p.source != mine && !(p.kind == Kind::Noted && Some(&p.words) == own_note.as_ref())).collect();
        let named = format!(
            "{} {}",
            self.registry().resolve(&run.automation_id).map(|r| r.automation.spec.name.clone()).unwrap_or_default(),
            run.automation_id
        );
        let (situation, titles) = matching_of(run, case);
        Some(precedent::pick(candidates, &situation, &titles, run.case_id.as_deref(), &named))
    }

    /// The precedents `run` was given, read again by their sources (one no longer there, such as an item deleted
    /// since, is left out), in the order it was given them.
    pub async fn precedents_given(&self, run: &Run) -> Vec<Precedent> {
        let store = &self.inner.store;
        let mut out = Vec::new();
        for src in run.context.precedents.iter().flatten() {
            let found = if let Some(id) = src.strip_prefix("signal:") {
                match store.signals_by_id(&[id.to_string()]).await.ok().and_then(|s| s.into_iter().next()) {
                    Some(s) => self.decision_of_signal(&s).await,
                    None => None,
                }
            } else if let Some(id) = src.strip_prefix("run:") {
                store.get_run(id).await.ok().as_ref().and_then(decision_of_note)
            } else if let Some(id) = src.strip_prefix("case:") {
                store.get_case(id).await.ok().as_ref().and_then(decision_of_case)
            } else {
                None
            };
            out.extend(found);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(title: &str, inputs: serde_json::Value) -> Run {
        Run {
            id: "r".into(),
            automation_id: "a".into(),
            case_id: None,
            trigger: hangar_core::enums::TriggerKind::Event,
            title: title.into(),
            status: hangar_core::enums::RunStatus::Running,
            closure: hangar_core::enums::Closure::Open,
            summary: None,
            error: None,
            inputs,
            event: None,
            findings: vec![],
            cost_usd: None,
            agent: None,
            model: None,
            tokens: None,
            steps: vec![],
            deadline: None,
            context: Default::default(),
            kind: RunKind::Real,
            eval: None,
            stop: None,
            created_at: Utc::now(),
            started_at: None,
            finished_at: None,
        }
    }

    /// DM-F01: what a run's text inputs add to its matching is capped, and the titles are matched on their own too.
    #[test]
    fn text_inputs_add_a_few_words_and_the_titles_alone_are_kept_apart() {
        let padding: Vec<String> = (0..100).map(|i| format!("padword{i:03}")).collect();
        let r = run("[VOTE] Release Lumen 3.2.0rc1", serde_json::json!({ "notes": padding.join(" ") }));
        let (situation, titles) = matching_of(&r, None);
        assert_eq!(titles, "[VOTE] Release Lumen 3.2.0rc1");
        let from_inputs = precedent::words(&situation).into_iter().filter(|w| w.starts_with("padword")).count();
        assert_eq!(from_inputs, precedent::MAX_INPUT_WORDS);
        assert!(!precedent::words(&titles).iter().any(|w| w.starts_with("padword")));
        // The words kept are the first written, not the first in the alphabet.
        let r = run(
            "T",
            serde_json::json!({ "n": "zulu yankee xray whiskey victor uniform tango sierra romeo quebec papa oscar november mike" }),
        );
        let (situation, _) = matching_of(&r, None);
        assert!(situation.contains("zulu") && !situation.contains("november") && !situation.contains("mike"), "{situation}");
    }
}

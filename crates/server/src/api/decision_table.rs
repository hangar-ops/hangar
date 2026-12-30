//! The decision table (`hangar_core::decision_table`): the owner adds a row, often made from one of their own
//! decisions a run was given, or removes one. Each change is previewed first and written with the file's hash.

use axum::Json;
use axum::extract::{Path, Query, State};
use hangar_core::decision_table::Row;
use hangar_engine::Engine;
use hangar_engine::decision_table::{RuleDraft, TableChange, TablePreview};
use hangar_engine::draft_check::CheckView;
use serde::Deserialize;

use crate::error::ApiResult;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddBody {
    row: Row,
    #[serde(default)]
    dry_run: bool,
    hash: Option<String>,
}

/// Add a row: previewed, then written with the hash.
pub async fn add(State(e): State<Engine>, Path(id): Path<String>, Json(b): Json<AddBody>) -> ApiResult<TablePreview> {
    Ok(Json(e.edit_decision_table(&id, TableChange::Add(b.row), b.hash.as_deref(), b.dry_run).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoveBody {
    /// The row's place in the table, from 0.
    index: usize,
    /// The row as the owner was shown it: refused if the table changed since.
    row: Row,
    #[serde(default)]
    dry_run: bool,
    hash: Option<String>,
}

/// Remove a row: previewed, then written with the hash.
pub async fn remove(State(e): State<Engine>, Path(id): Path<String>, Json(b): Json<RemoveBody>) -> ApiResult<TablePreview> {
    Ok(Json(e.edit_decision_table(&id, TableChange::Remove(b.index, b.row), b.hash.as_deref(), b.dry_run).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleQuery {
    /// One of the decisions the run was given, as its `context.precedents` names it.
    source: String,
}

/// A row made from one of the decisions a run was given, for the owner to change before adding it.
pub async fn rule(State(e): State<Engine>, Path(id): Path<String>, Query(q): Query<RuleQuery>) -> ApiResult<RuleDraft> {
    Ok(Json(e.rule_from_precedent(&id, &q.source).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckBody {
    /// On or off.
    on: bool,
    #[serde(default)]
    dry_run: bool,
    hash: Option<String>,
}

/// Turn the draft check on or off: previewed, then written with the hash.
pub async fn check(State(e): State<Engine>, Path(id): Path<String>, Json(b): Json<CheckBody>) -> ApiResult<TablePreview> {
    Ok(Json(e.edit_decision_table(&id, TableChange::Check(b.on), b.hash.as_deref(), b.dry_run).await?))
}

/// What the draft check of an automation did this month, and whether it is on.
pub async fn check_view(State(e): State<Engine>, Path(id): Path<String>) -> ApiResult<CheckView> {
    Ok(Json(e.draft_check_view(&id).await?))
}

//! What a started Claude Code finds in its environment (`executor::claude::ENV`, applied by
//! `executor::call_env`): no auto-memory, a 5-minute prompt cache unless the owner passes another, the account's
//! connectors off unless the run is granted one of their tools, and never the tool search turned off, whatever
//! the owner's `pass_env` and the run's own environment (`ExecRequest::env`) say.

mod common;

use hangar_confine::confinement::Grants;
use hangar_confine::executor::{Approver, ClaudeExecutor, ExecRequest, Executor};
use hangar_core::spec::automation::ExecutorSpec;
use serde_json::json;
use tokio_util::sync::CancellationToken;

/// The environment the stand-in was started with, one `NAME=value` a line, for a run with `grants` whose
/// own environment (`ExecRequest::env`) asks for the tool search off.
async fn started_env(grants: Grants) -> String {
    started_env_with(grants, None).await
}

async fn started_env_with(grants: Grants, approver: Option<Approver>) -> String {
    let d = tempfile::tempdir().expect("tempdir");
    let ws = d.path().join("ws");
    std::fs::create_dir_all(&ws).expect("mkdir");
    let seen = d.path().join("env.txt");
    // It ends without a result: what it was started with is what is looked at.
    let tool = common::stand_in(&d.path().join("claude"), &json!({ "env_file": seen }));
    let req = ExecRequest {
        run_id: "r".into(),
        workdir: ws,
        run_dir: d.path().to_path_buf(),
        prompt: "p".into(),
        system_prompt: "s".into(),
        grants,
        schema: json!({"type": "object"}),
        timeout: std::time::Duration::from_secs(10),
        spec: ExecutorSpec::Claude { model: None, effort: None, max_budget_usd: None },
        binary: tool.display().to_string(),
        env: [("ENABLE_TOOL_SEARCH".to_string(), "false".to_string())].into(),
        no_tools: false,
        approver,
    };
    let out = ClaudeExecutor.execute(req, CancellationToken::new(), Box::new(|_| {})).await;
    std::fs::read_to_string(&seen).unwrap_or_else(|e| panic!("the stand-in did not run ({e}): {out:?}"))
}

/// Grants whose environment plan passes `vars` from a parent environment that has them, with `PATH`.
fn passing(vars: &[(&str, &str)]) -> Grants {
    let mut g = Grants::default();
    g.env.pass = vars.iter().map(|(k, _)| (*k).to_string()).collect();
    let mut parent = vec![("PATH".to_string(), "/usr/bin:/bin".to_string())];
    parent.extend(vars.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())));
    g.env.parent = Some(parent);
    g
}

#[tokio::test]
async fn a_run_with_an_account_connector_keeps_the_tool_search_and_the_owners_cache_lifetime() {
    let mut g =
        passing(&[("ENABLE_TOOL_SEARCH", "false"), ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "0"), ("CLAUDE_CODE_PROMPT_CACHE_TTL", "1h")]);
    g.connector_tools.insert("mcp__claude_ai_Gmail__search_threads".into());
    let env = started_env(g).await;
    // Passed on as 0 by the owner, set to 1 by Hangar: Hangar's value wins.
    assert!(env.lines().any(|l| l == "CLAUDE_CODE_DISABLE_AUTO_MEMORY=1"), "{env}");
    assert!(env.lines().any(|l| l == "PATH=/usr/bin:/bin"), "the environment plan still reaches it: {env}");
    assert!(env.lines().any(|l| l == "CLAUDE_CODE_PROMPT_CACHE_TTL=1h"), "the owner's choice is kept: {env}");
    assert!(!env.lines().any(|l| l.starts_with("ENABLE_TOOL_SEARCH=")), "{env}");
    assert!(!env.lines().any(|l| l.starts_with("ENABLE_CLAUDEAI_MCP_SERVERS=")), "its connectors stay on: {env}");
}

#[tokio::test]
async fn a_run_with_no_account_connector_has_them_off() {
    let mut g = passing(&[("ENABLE_TOOL_SEARCH", "false"), ("ENABLE_CLAUDEAI_MCP_SERVERS", "true")]);
    // A tool of a server Hangar starts, and a command rule, are not the account's connectors.
    g.connector_tools.insert("mcp__hangar_tools_ab12cd34__gh_pr_view".into());
    g.connector_tools.insert("Bash(gh pr view *)".into());
    let env = started_env(g).await;
    assert!(env.lines().any(|l| l == "ENABLE_CLAUDEAI_MCP_SERVERS=false"), "Hangar's value wins: {env}");
    assert_eq!(env.lines().filter(|l| l.starts_with("ENABLE_CLAUDEAI_MCP_SERVERS=")).count(), 1, "{env}");
    assert!(!env.lines().any(|l| l.starts_with("ENABLE_TOOL_SEARCH=")), "{env}");
    assert!(env.lines().any(|l| l == "CLAUDE_CODE_PROMPT_CACHE_TTL=5m"), "{env}");
    assert!(env.lines().any(|l| l == "CLAUDE_CODE_DISABLE_AUTO_MEMORY=1"), "{env}");
}

#[tokio::test]
async fn a_delivery_keeps_the_account_connectors_its_approver_lets_through() {
    // A delivery pre-allows no connector tool: the outward one is allowed by the approver when called, so the
    // account's connectors must stay on (`executor::uses_outside_servers`).
    let d = tempfile::tempdir().expect("tempdir");
    let approver = Approver { program: d.path().join("hangar"), expect: d.path().join("expect.json"), log: d.path().join("log") };
    let env = started_env_with(passing(&[]), Some(approver)).await;
    assert!(!env.lines().any(|l| l.starts_with("ENABLE_CLAUDEAI_MCP_SERVERS=")), "{env}");
    assert!(env.lines().any(|l| l == "CLAUDE_CODE_PROMPT_CACHE_TTL=5m"), "{env}");
}

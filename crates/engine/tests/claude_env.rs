//! What a started Claude Code finds in its environment: no auto-memory, and never the tool search turned off,
//! even when the owner's `pass_env` and an automation's `env` both name it (`executor::claude::claude_env`).

mod common;

use hangar_confine::confinement::Grants;
use hangar_confine::executor::{ClaudeExecutor, ExecRequest, Executor};
use hangar_core::spec::automation::ExecutorSpec;
use serde_json::json;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn the_started_claude_code_has_no_auto_memory_and_the_tool_search_on() {
    let d = tempfile::tempdir().expect("tempdir");
    let ws = d.path().join("ws");
    std::fs::create_dir_all(&ws).expect("mkdir");
    let seen = d.path().join("env.txt");
    // It ends without a result: what it was started with is what is looked at.
    let tool = common::stand_in(&d.path().join("claude"), &json!({ "env_file": seen }));
    let mut grants = Grants::default();
    grants.env.pass = vec!["ENABLE_TOOL_SEARCH".into(), "CLAUDE_CODE_DISABLE_AUTO_MEMORY".into()];
    grants.env.parent = Some(vec![
        ("PATH".into(), "/usr/bin:/bin".into()),
        ("ENABLE_TOOL_SEARCH".into(), "false".into()),
        ("CLAUDE_CODE_DISABLE_AUTO_MEMORY".into(), "0".into()),
    ]);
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
        approver: None,
    };
    let out = ClaudeExecutor.execute(req, CancellationToken::new(), Box::new(|_| {})).await;
    let env = std::fs::read_to_string(&seen).unwrap_or_else(|e| panic!("the stand-in did not run ({e}): {out:?}"));
    // Passed on as 0 by the owner, set to 1 by Hangar: Hangar's value wins.
    assert!(env.lines().any(|l| l == "CLAUDE_CODE_DISABLE_AUTO_MEMORY=1"), "{env}");
    assert!(env.lines().any(|l| l == "PATH=/usr/bin:/bin"), "the environment plan still reaches it: {env}");
    assert!(!env.lines().any(|l| l.starts_with("ENABLE_TOOL_SEARCH=")), "{env}");
}

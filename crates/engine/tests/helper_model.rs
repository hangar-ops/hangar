//! PA-F01: every no-tools helper call picks its tool's model through `Settings::helper_spec`, so the per-tool
//! `agents.<tool>.triage_model` can never be skipped by one call site.

use std::path::Path;

fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for e in std::fs::read_dir(dir).expect("dir").flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push((p.display().to_string(), std::fs::read_to_string(&p).expect("read")));
        }
    }
}

#[test]
fn no_helper_call_reads_the_global_triage_model_or_builds_its_own_spec() {
    let mut files = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let mut bad = Vec::new();
    for (path, text) in &files {
        // Verify safety's probe picks its own model per tool on purpose (haiku on Claude Code, the tool's default
        // elsewhere) and is not a helper call.
        if path.contains("tests") || path.ends_with("src/agents.rs") {
            continue;
        }
        for (i, line) in text.lines().enumerate() {
            let t = line.trim_start();
            if t.starts_with("//") {
                continue;
            }
            // The one place that reads it is `Settings::triage_model_for`; the helpers' specs come from `helper_spec`.
            if line.contains("settings.triage_model") && !line.contains("triage_model_for") {
                bad.push(format!("{path}:{}: reads the global triage_model", i + 1));
            }
            if line.contains("ExecutorSpec::for_agent(") && line.contains("Some(\"low\".into())") {
                bad.push(format!("{path}:{}: builds a helper spec by hand", i + 1));
            }
        }
    }
    assert!(bad.is_empty(), "use Settings::helper_spec / triage_model_for:\n{}", bad.join("\n"));
}

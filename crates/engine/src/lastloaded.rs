//! The text each definition file had the last time it loaded without a problem (AI-F01): what a model's Fix of a file
//! that no longer loads is compared with (`hangar_core::deffix::model_fix_refusal`).
//!
//! Kept in memory (`Inner::last_loaded`) and as plain files under the home's `state/last-loaded/`, one per definition
//! file, named by the hex of its path relative to the home, written atomically whenever a file loads clean with new
//! text and removed when the file is gone. They survive a restart, so a fix is not left without a baseline; `state/` is
//! denied to every run, so a run can never plant one. No database table.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use hangar_core::layout;
use hangar_core::registry::Registry;

/// The folder the copies live in.
fn dir(root: &Path) -> PathBuf {
    root.join(layout::STATE_DIR).join("last-loaded")
}

/// A file's name there: the hex of its relative path (a path too long for a file name is not kept).
fn name(rel: &str) -> Option<String> {
    let hex: String = rel.bytes().map(|b| format!("{b:02x}")).collect();
    (hex.len() <= 200).then_some(hex)
}

/// The relative path a file name stands for.
fn rel_of(file: &str) -> Option<String> {
    let bytes: Option<Vec<u8>> = (0..file.len() / 2).map(|i| u8::from_str_radix(file.get(2 * i..2 * i + 2)?, 16).ok()).collect();
    String::from_utf8(bytes?).ok().filter(|r| name(r).as_deref() == Some(file))
}

/// What an earlier run of Hangar kept.
pub(crate) fn read(root: &Path) -> BTreeMap<String, String> {
    let Ok(entries) = std::fs::read_dir(dir(root)) else { return BTreeMap::new() };
    entries
        .flatten()
        .filter_map(|e| {
            let rel = rel_of(e.file_name().to_str()?)?;
            Some((rel, std::fs::read_to_string(e.path()).ok()?))
        })
        .collect()
}

/// Bring `kept` up to the registry just loaded, and the folder with it: a file that loaded clean is replaced by its text
/// now; a file that is there but has a problem keeps its earlier text; a file that is no longer there is dropped.
pub(crate) fn update(root: &Path, kept: &mut BTreeMap<String, String>, fresh: &Registry) {
    let clean: BTreeMap<&String, &String> = fresh.loaded_texts().collect();
    let mut next = BTreeMap::new();
    for rel in fresh.texts.keys() {
        match (clean.get(rel), kept.get(rel)) {
            (Some(text), _) => next.insert(rel.clone(), (*text).clone()),
            (None, Some(old)) => next.insert(rel.clone(), old.clone()),
            (None, None) => None,
        };
    }
    let folder = dir(root);
    for (rel, text) in &next {
        if kept.get(rel) == Some(text) {
            continue;
        }
        let Some(file) = name(rel) else { continue };
        if let Err(e) = write(&folder, &file, text) {
            tracing::warn!("could not keep the last loaded text of {rel}: {e}");
        }
    }
    for rel in kept.keys().filter(|r| !next.contains_key(*r)) {
        if let Some(file) = name(rel) {
            let _ = std::fs::remove_file(folder.join(file));
        }
    }
    *kept = next;
}

/// Write `text` as `file` in `folder`, whole or not at all.
fn write(folder: &Path, file: &str, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let tmp = folder.join(format!(".{file}.tmp"));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, folder.join(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_round_trips_through_its_file_name() {
        for rel in ["automations/a/automation.yaml", "skills/é/SKILL.md", "hangar.yaml"] {
            assert_eq!(rel_of(&name(rel).expect("name")).as_deref(), Some(rel));
        }
        assert_eq!(rel_of("zz"), None);
        assert_eq!(rel_of("abc"), None, "an odd length is no name of ours");
        assert!(name(&"a".repeat(101)).is_none(), "too long for a file name");
    }
}

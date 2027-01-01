use crate::doctor::probe_external_tools;
use crate::error::{MakeyError, MakeyResult};
use crate::sandbox::ProjectSandbox;
use crate::schema::{
    EvidenceReport, MANIFEST_FILENAME, ProjectManifest, sha256_bytes, sha256_file,
};
use crate::temp::validate_safe_identifier;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

const HISTORY_REL_DIR: &str = ".makey/history";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffField {
    pub pointer: String,
    pub before: Value,
    pub after: Value,
}

/// Loads `makey.project.json` strictly inside the given sandbox.
pub fn load_manifest(sandbox: &ProjectSandbox) -> MakeyResult<(PathBuf, ProjectManifest)> {
    let path = sandbox.resolve_existing(std::path::Path::new(MANIFEST_FILENAME))?;
    let bytes = std::fs::read(&path)?;
    let manifest: ProjectManifest = serde_json::from_slice(&bytes)?;
    Ok((path, manifest))
}

/// Computes a structural JSON diff between the current manifest and a JSON
/// merge patch without touching disk.
pub fn preview_diff(sandbox: &ProjectSandbox, patch: &Value) -> MakeyResult<EvidenceReport> {
    let (manifest_path, current) = load_manifest(sandbox)?;
    let manifest_hash = sha256_file(&manifest_path)?;

    let before_val = serde_json::to_value(&current)?;
    let (mut candidate, used_keyed_merge) = apply_manifest_patch(&before_val, patch)?;
    validate_safe_identifier(&candidate.project_id)?;
    candidate.revision = current.revision + 1;
    let after_checked = serde_json::to_value(&candidate)?;

    let mut diffs = Vec::new();
    collect_diffs("", &before_val, &after_checked, &mut diffs);

    let mut report = EvidenceReport::new("diff", sandbox.root_display(), current.revision);
    report
        .input_hashes
        .insert(MANIFEST_FILENAME.to_string(), manifest_hash);
    report.tool_versions = probe_external_tools();
    report.assumptions.push(
        "Preview only; disk state unchanged until apply is executed with expected_revision."
            .to_string(),
    );
    if used_keyed_merge {
        report.assumptions.push(
            "Applied keyed-element partial merge by ref_des/name while preserving untouched array items."
                .to_string(),
        );
    }
    report.data = serde_json::json!({
        "current_revision": current.revision,
        "proposed_revision": candidate.revision,
        "keyed_array_merge_applied": used_keyed_merge,
        "changes": diffs,
    });
    Ok(report)
}

/// Applies a JSON merge patch to `makey.project.json` only if `expected_revision`
/// matches the live manifest revision. Saves a snapshot to `.makey/history/`
/// so `undo` can cleanly revert.
pub fn apply_patch(
    sandbox: &ProjectSandbox,
    expected_revision: u64,
    patch: &Value,
) -> MakeyResult<EvidenceReport> {
    let (manifest_path, current) = load_manifest(sandbox)?;
    if current.revision != expected_revision {
        return Err(MakeyError::RevisionConflict {
            expected: expected_revision,
            actual: current.revision,
        });
    }

    let before_bytes = std::fs::read(&manifest_path)?;
    let before_hash = sha256_bytes(&before_bytes);
    let before_val = serde_json::to_value(&current)?;
    let (mut updated, used_keyed_merge) = apply_manifest_patch(&before_val, patch)?;
    validate_safe_identifier(&updated.project_id)?;
    updated.revision = current.revision + 1;

    // Persist snapshot for undo before overwriting manifest.
    let history_dir = sandbox.resolve(std::path::Path::new(HISTORY_REL_DIR))?;
    std::fs::create_dir_all(&history_dir)?;
    let snapshot_name = format!("rev-{:06}.json", current.revision);
    let snapshot_path = history_dir.join(snapshot_name);
    std::fs::write(&snapshot_path, &before_bytes)?;

    let updated_json = serde_json::to_vec_pretty(&updated)?;
    std::fs::write(&manifest_path, &updated_json)?;
    let after_hash = sha256_bytes(&updated_json);

    let mut report = EvidenceReport::new("apply", sandbox.root_display(), updated.revision);
    report
        .input_hashes
        .insert(MANIFEST_FILENAME.to_string(), before_hash);
    report
        .artifact_digests
        .insert(MANIFEST_FILENAME.to_string(), after_hash);
    report.tool_versions = probe_external_tools();
    if used_keyed_merge {
        report.assumptions.push(
            "Applied keyed-element partial merge by ref_des/name while preserving untouched array items."
                .to_string(),
        );
    }
    report.data = serde_json::json!({
        "previous_revision": current.revision,
        "new_revision": updated.revision,
        "keyed_array_merge_applied": used_keyed_merge,
        "snapshot": sandbox.relative_posix(&snapshot_path)?,
    });
    Ok(report)
}

/// Restores the most recent manifest snapshot from `.makey/history/`.
pub fn undo_last(sandbox: &ProjectSandbox) -> MakeyResult<EvidenceReport> {
    let (manifest_path, current) = load_manifest(sandbox)?;
    let before_hash = sha256_file(&manifest_path)?;
    let history_dir = sandbox.resolve(std::path::Path::new(HISTORY_REL_DIR))?;
    if !history_dir.exists() {
        return Err(MakeyError::NothingToUndo);
    }

    let mut snapshots: Vec<PathBuf> = std::fs::read_dir(&history_dir)?
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("rev-") && n.ends_with(".json"))
                .unwrap_or(false)
        })
        .collect();
    snapshots.sort();

    let latest = snapshots.pop().ok_or(MakeyError::NothingToUndo)?;
    let latest = sandbox.resolve_existing(&latest)?;
    let prev_bytes = std::fs::read(&latest)?;
    let restored: ProjectManifest = serde_json::from_slice(&prev_bytes)?;
    std::fs::write(&manifest_path, &prev_bytes)?;
    std::fs::remove_file(&latest)?;
    let restored_hash = sha256_bytes(&prev_bytes);

    let mut report = EvidenceReport::new("undo", sandbox.root_display(), restored.revision);
    report
        .input_hashes
        .insert(MANIFEST_FILENAME.to_string(), before_hash);
    report
        .artifact_digests
        .insert(MANIFEST_FILENAME.to_string(), restored_hash);
    report.tool_versions = probe_external_tools();
    report.data = serde_json::json!({
        "reverted_from_revision": current.revision,
        "restored_revision": restored.revision,
    });
    Ok(report)
}

/// Inspects `makey.project.json` and returns manifest metadata + input digests.
pub fn inspect_project(sandbox: &ProjectSandbox) -> MakeyResult<EvidenceReport> {
    let (manifest_path, manifest) = load_manifest(sandbox)?;
    let mut report = EvidenceReport::new("inspect", sandbox.root_display(), manifest.revision);
    report
        .input_hashes
        .insert(MANIFEST_FILENAME.to_string(), sha256_file(&manifest_path)?);
    report.tool_versions = probe_external_tools();
    report.data = serde_json::to_value(&manifest)?;
    Ok(report)
}

fn apply_manifest_patch(before_val: &Value, patch: &Value) -> MakeyResult<(ProjectManifest, bool)> {
    // 1. Standard RFC 7396 merge patch first (preserves exact whole-array replacements and deletions).
    let mut rfc7396_val = before_val.clone();
    apply_json_merge_patch(&mut rfc7396_val, patch);
    match serde_json::from_value::<ProjectManifest>(rfc7396_val) {
        Ok(manifest) => Ok((manifest, false)),
        Err(rfc_err) => {
            // 2. Fallback only for partial keyed-element updates on parts (ref_des),
            //    mechanical.connector_cutouts (name), and mechanical.button_openings (name).
            let mut keyed_val = before_val.clone();
            let mut used_keyed = false;
            match apply_keyed_merge_patch(&mut keyed_val, patch, "", &mut used_keyed) {
                Ok(()) if used_keyed => {
                    let manifest: ProjectManifest =
                        serde_json::from_value(keyed_val).map_err(|e| {
                            MakeyError::InvalidInput(format!(
                                "patch produces invalid manifest after keyed merge: {e}"
                            ))
                        })?;
                    Ok((manifest, true))
                }
                Ok(()) => Err(MakeyError::InvalidInput(format!(
                    "patch produces invalid manifest: {rfc_err}"
                ))),
                Err(keyed_err) => Err(keyed_err),
            }
        }
    }
}

fn keyed_array_id_field(pointer: &str) -> Option<&'static str> {
    match pointer {
        "/parts" => Some("ref_des"),
        "/mechanical/connector_cutouts" | "/mechanical/button_openings" => Some("name"),
        _ => None,
    }
}

fn apply_keyed_merge_patch(
    target: &mut Value,
    patch: &Value,
    pointer: &str,
    used_keyed: &mut bool,
) -> MakeyResult<()> {
    if let Value::Object(patch_map) = patch {
        if !target.is_object() {
            *target = Value::Object(serde_json::Map::new());
        }
        if let Value::Object(target_map) = target {
            for (k, v) in patch_map {
                let child_ptr = format!("{pointer}/{k}");
                if v.is_null() {
                    target_map.remove(k);
                } else if let (
                    Some(id_field),
                    Some(Value::Array(target_items)),
                    Value::Array(patch_items),
                ) = (keyed_array_id_field(&child_ptr), target_map.get_mut(k), v)
                {
                    if patch_items.is_empty() {
                        target_items.clear();
                        continue;
                    }
                    let mut seen_keys = std::collections::HashSet::new();
                    for item in patch_items {
                        let obj = item.as_object().ok_or_else(|| {
                            MakeyError::InvalidInput(format!(
                                "keyed partial update at '{child_ptr}' requires object items with '{id_field}'"
                            ))
                        })?;
                        let key_val = obj
                            .get(id_field)
                            .and_then(|kv| kv.as_str())
                            .filter(|s| !s.trim().is_empty())
                            .ok_or_else(|| {
                                MakeyError::InvalidInput(format!(
                                    "keyed partial update at '{child_ptr}' missing string key '{id_field}'"
                                ))
                            })?;
                        if !seen_keys.insert(key_val.to_string()) {
                            return Err(MakeyError::InvalidInput(format!(
                                "keyed partial update at '{child_ptr}' has duplicate '{id_field}' '{key_val}'"
                            )));
                        }
                        let existing = target_items
                            .iter_mut()
                            .find(|elem| {
                                elem.get(id_field).and_then(|ev| ev.as_str()) == Some(key_val)
                            })
                            .ok_or_else(|| {
                                MakeyError::InvalidInput(format!(
                                    "keyed partial update at '{child_ptr}' references unknown {id_field} '{key_val}'"
                                ))
                            })?;
                        apply_json_merge_patch(existing, item);
                    }
                    *used_keyed = true;
                } else if v.is_object() {
                    let entry = target_map
                        .entry(k.clone())
                        .or_insert_with(|| Value::Object(serde_json::Map::new()));
                    apply_keyed_merge_patch(entry, v, &child_ptr, used_keyed)?;
                } else {
                    target_map.insert(k.clone(), v.clone());
                }
            }
        }
    } else {
        *target = patch.clone();
    }
    Ok(())
}

fn apply_json_merge_patch(target: &mut Value, patch: &Value) {
    if let Value::Object(patch_map) = patch {
        if !target.is_object() {
            *target = Value::Object(serde_json::Map::new());
        }
        if let Value::Object(target_map) = target {
            for (k, v) in patch_map {
                if v.is_null() {
                    target_map.remove(k);
                } else if v.is_object() {
                    let entry = target_map
                        .entry(k.clone())
                        .or_insert_with(|| Value::Object(serde_json::Map::new()));
                    apply_json_merge_patch(entry, v);
                } else {
                    target_map.insert(k.clone(), v.clone());
                }
            }
        }
    } else {
        *target = patch.clone();
    }
}

fn collect_diffs(prefix: &str, before: &Value, after: &Value, out: &mut Vec<DiffField>) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(bm), Value::Object(am)) => {
            let mut keys: Vec<&String> = bm.keys().chain(am.keys()).collect();
            keys.sort();
            keys.dedup();
            for key in keys {
                let ptr = format!("{prefix}/{key}");
                let bv = bm.get(key).unwrap_or(&Value::Null);
                let av = am.get(key).unwrap_or(&Value::Null);
                collect_diffs(&ptr, bv, av, out);
            }
        }
        _ => out.push(DiffField {
            pointer: if prefix.is_empty() {
                "/".to_string()
            } else {
                prefix.to_string()
            },
            before: before.clone(),
            after: after.clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::init::ProjectTemplate;
    use crate::init::init_project;

    #[test]
    fn apply_rejects_stale_revision_and_undo_restores() {
        let dir = std::env::temp_dir().join("makey_ledger_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        init_project(&dir, ProjectTemplate::FleetLanternBaseline, "Test Lantern").unwrap();
        let sb = ProjectSandbox::new(&dir).unwrap();

        let err = apply_patch(&sb, 99, &serde_json::json!({"name": "Oops"})).unwrap_err();
        assert_eq!(err.code(), "REVISION_CONFLICT");

        let applied = apply_patch(&sb, 1, &serde_json::json!({"name": "Lantern v2"})).unwrap();
        assert_eq!(applied.project_revision, 2);

        let undone = undo_last(&sb).unwrap();
        assert_eq!(undone.project_revision, 1);

        let (_, restored) = load_manifest(&sb).unwrap();
        assert_eq!(restored.name, "Test Lantern");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

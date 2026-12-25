use crate::doctor::probe_external_tools;
use crate::error::MakeyResult;
use crate::sandbox::ProjectSandbox;
use crate::schema::{EvidenceReport, sha256_bytes, sha256_file};
use serde::{Deserialize, Serialize};
use std::path::Path;

const EMBEDDED_BOARDS_JSON: &str = include_str!("../data/boards.json");
const PROJECT_CATALOG_REL: &str = "catalog/boards.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinnedBoardSpec {
    pub profile_id: String,
    pub manufacturer: String,
    pub module_name: String,
    pub length_mm: f64,
    pub width_mm: f64,
    pub header_pitch_mm: f64,
    pub header_pins: u32,
    pub usb_port_count: u32,
    pub supports_usb_midi: bool,
    pub doc_url: String,
}

/// Loads embedded verified board profiles and merges any project-local
/// `catalog/boards.json` overrides inside `sandbox`.
pub fn load_board_catalog(sandbox: Option<&ProjectSandbox>) -> MakeyResult<Vec<PinnedBoardSpec>> {
    let mut boards: Vec<PinnedBoardSpec> = serde_json::from_str(EMBEDDED_BOARDS_JSON)?;
    if let Some(sb) = sandbox {
        let override_path = sb.resolve(Path::new(PROJECT_CATALOG_REL))?;
        if override_path.exists() {
            let extra_bytes = std::fs::read(&override_path)?;
            let extra: Vec<PinnedBoardSpec> = serde_json::from_slice(&extra_bytes)?;
            for item in extra {
                if let Some(slot) = boards.iter_mut().find(|b| b.profile_id == item.profile_id) {
                    *slot = item;
                } else {
                    boards.push(item);
                }
            }
        }
    }
    Ok(boards)
}

pub fn lookup_board_profile(
    sandbox: Option<&ProjectSandbox>,
    profile_id: &str,
) -> MakeyResult<Option<PinnedBoardSpec>> {
    let boards = load_board_catalog(sandbox)?;
    Ok(boards.into_iter().find(|b| b.profile_id == profile_id))
}

/// Lists all available verified dev-board profiles as an `EvidenceReport`.
pub fn run_catalog(sandbox: &ProjectSandbox) -> MakeyResult<EvidenceReport> {
    let boards = load_board_catalog(Some(sandbox))?;
    let mut report = EvidenceReport::new("catalog", sandbox.root_display(), 0);
    report.tool_versions = probe_external_tools();
    report.input_hashes.insert(
        "embedded:boards.json".to_string(),
        sha256_bytes(EMBEDDED_BOARDS_JSON.as_bytes()),
    );

    let override_path = sandbox.resolve(Path::new(PROJECT_CATALOG_REL))?;
    let has_local_override = override_path.exists();
    if has_local_override {
        report.input_hashes.insert(
            PROJECT_CATALOG_REL.to_string(),
            sha256_file(&override_path)?,
        );
    }

    report.assumptions.push(
        "Board dimensions and capabilities must be matched against manufacturer drawings and silkscreen confirmation before enclosure or carrier fabrication."
            .to_string(),
    );
    report.data = serde_json::json!({
        "board_count": boards.len(),
        "local_override_present": has_local_override,
        "boards": boards,
    });
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_catalog_contains_five_verified_boards() {
        let boards = load_board_catalog(None).unwrap();
        assert!(boards.len() >= 5);
        let c6 = boards
            .iter()
            .find(|b| b.profile_id == "ESP32-C6-DevKitC-1-v1.2")
            .unwrap();
        assert!(!c6.supports_usb_midi);
        let s3 = boards
            .iter()
            .find(|b| b.profile_id == "ESP32-S3-DevKitC-1")
            .unwrap();
        assert!(s3.supports_usb_midi);
    }
}

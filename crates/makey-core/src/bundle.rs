use crate::check::run_check_without_staleness;
use crate::doctor::probe_external_tools;
use crate::error::{MakeyError, MakeyResult};
use crate::ledger::load_manifest;
use crate::sandbox::ProjectSandbox;
use crate::schema::{
    Diagnostic, EvidenceReport, MANIFEST_FILENAME, ProjectManifest, Severity, sha256_bytes,
    sha256_file,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleManifest {
    pub schema_version: String,
    pub project_id: String,
    pub source_revision: u64,
    pub source_hashes: BTreeMap<String, String>,
    pub bundle_files: BTreeMap<String, String>,
}

/// Collects SHA-256 digests of every canonical input file in `manifest`.
pub fn collect_source_hashes(
    sandbox: &ProjectSandbox,
    manifest: &ProjectManifest,
) -> MakeyResult<BTreeMap<String, String>> {
    let mut hashes = BTreeMap::new();
    let manifest_path = sandbox.resolve_existing(Path::new(MANIFEST_FILENAME))?;
    hashes.insert(MANIFEST_FILENAME.to_string(), sha256_file(&manifest_path)?);

    let single_files = [
        &manifest.artifacts.schematic,
        &manifest.artifacts.pcb,
        &manifest.artifacts.enclosure_scad,
        &manifest.artifacts.enclosure_freecad,
        &manifest.artifacts.enclosure_stl,
        &manifest.artifacts.enclosure_3mf,
        &manifest.artifacts.bom_csv,
        &manifest.artifacts.cpl_csv,
        &manifest.artifacts.firmware_src,
    ];
    for rel in single_files.into_iter().flatten() {
        let p = sandbox.resolve_existing(Path::new(rel))?;
        hashes.insert(rel.clone(), sha256_file(&p)?);
    }

    if let Some(gdir_rel) = &manifest.artifacts.gerber_dir {
        let gdir = sandbox.resolve_existing(Path::new(gdir_rel))?;
        let mut entries: Vec<_> = std::fs::read_dir(&gdir)?
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.is_file())
            .collect();
        entries.sort();
        for p in entries {
            let rel = sandbox.relative_posix(&p)?;
            hashes.insert(rel, sha256_file(&p)?);
        }
    }

    Ok(hashes)
}

/// Validates manufacturing deliverables (Gerbers, drill, BOM CSV, CPL CSV) and
/// checks export freshness against `bundle-manifest.json` / `manifest.exports`.
pub fn verify_bundle_files(
    sandbox: &ProjectSandbox,
    manifest: &ProjectManifest,
    check_staleness: bool,
    report: &mut EvidenceReport,
) -> MakeyResult<()> {
    if let Some(gdir_rel) = &manifest.artifacts.gerber_dir {
        let gdir = sandbox.resolve_existing(Path::new(gdir_rel))?;
        let mut entries: Vec<_> = std::fs::read_dir(&gdir)?
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.is_file())
            .collect();
        entries.sort();
        let mut has_gerber = false;
        let mut has_drill = false;
        for p in entries {
            let rel = sandbox.relative_posix(&p)?;
            report.input_hashes.insert(rel.clone(), sha256_file(&p)?);
            let txt = std::fs::read_to_string(&p)?;
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(ext.as_str(), "gtl" | "gbl" | "gm1" | "gbr") {
                has_gerber = true;
                if !txt.contains("FSLAX") || !txt.contains("M02*") {
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "BUNDLE_INVALID_GERBER".to_string(),
                        design_object: rel,
                        message: "Gerber missing RS-274X format (%FSLAX) or EOF (M02*)."
                            .to_string(),
                        evidence: "invalid RS-274X header/footer".to_string(),
                        remediation: "Re-export Gerbers with RS-274X format.".to_string(),
                    });
                }
            } else if ext == "drl" {
                has_drill = true;
                if !txt.contains("M48") || !txt.contains("M30") {
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "BUNDLE_INVALID_DRILL".to_string(),
                        design_object: rel,
                        message: "Excellon drill file missing M48 header or M30 EOF.".to_string(),
                        evidence: "invalid Excellon drill syntax".to_string(),
                        remediation: "Re-export Excellon drill file.".to_string(),
                    });
                }
            }
        }
        if !has_gerber || !has_drill {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "BUNDLE_INCOMPLETE_FAB".to_string(),
                design_object: gdir_rel.clone(),
                message: "Gerber directory missing copper/outline Gerber or Excellon drill file."
                    .to_string(),
                evidence: format!("has_gerber={has_gerber}, has_drill={has_drill}"),
                remediation: "Generate complete Gerber layers and drill file.".to_string(),
            });
        }
    }

    if let Some(bom_rel) = &manifest.artifacts.bom_csv {
        let p = sandbox.resolve_existing(Path::new(bom_rel))?;
        report
            .input_hashes
            .insert(bom_rel.clone(), sha256_file(&p)?);
        let bom_txt = std::fs::read_to_string(&p)?;
        let mut refs_in_csv = BTreeSet::new();
        for (idx, line) in bom_txt.lines().enumerate() {
            let trimmed = line.trim();
            if idx == 0 || trimmed.is_empty() {
                continue;
            }
            if let Some(first) = trimmed.split(',').next() {
                refs_in_csv.insert(first.trim().to_string());
            }
        }
        for part in &manifest.parts {
            if !refs_in_csv.contains(&part.ref_des) {
                report.push_diag(Diagnostic {
                    severity: Severity::Error,
                    code: "BUNDLE_BOM_MISMATCH".to_string(),
                    design_object: part.ref_des.clone(),
                    message: format!(
                        "Manifest part '{}' missing from '{}'.",
                        part.ref_des, bom_rel
                    ),
                    evidence: "missing BOM row".to_string(),
                    remediation: "Regenerate bom.csv from canonical manifest.".to_string(),
                });
            }
        }
    }

    if let Some(cpl_rel) = &manifest.artifacts.cpl_csv {
        let p = sandbox.resolve_existing(Path::new(cpl_rel))?;
        report
            .input_hashes
            .insert(cpl_rel.clone(), sha256_file(&p)?);
        let cpl_txt = std::fs::read_to_string(&p)?;
        if cpl_txt.lines().count() < 2 {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "BUNDLE_CPL_MISMATCH".to_string(),
                design_object: cpl_rel.clone(),
                message: "Placement CSV (cpl.csv) contains no component rows.".to_string(),
                evidence: "empty CPL".to_string(),
                remediation: "Export valid pick-and-place coordinates.".to_string(),
            });
        }
    }

    if check_staleness {
        verify_export_freshness(sandbox, manifest, report)?;
    }

    Ok(())
}

fn verify_export_freshness(
    sandbox: &ProjectSandbox,
    manifest: &ProjectManifest,
    report: &mut EvidenceReport,
) -> MakeyResult<()> {
    let current_hashes = collect_source_hashes(sandbox, manifest)?;

    // Check bundle-manifest.json if declared via exports or artifacts.bundle_dir
    let bm_rel = manifest
        .exports
        .as_ref()
        .map(|e| e.bundle_manifest_path.clone())
        .or_else(|| {
            manifest
                .artifacts
                .bundle_dir
                .as_ref()
                .map(|d| format!("{d}/bundle-manifest.json"))
        });

    if let Some(rel) = bm_rel {
        let p = sandbox.resolve(Path::new(&rel))?;
        if p.exists() {
            let bytes = std::fs::read(&p)?;
            let bm: BundleManifest = serde_json::from_slice(&bytes)?;
            if bm.source_revision != manifest.revision {
                report.push_diag(Diagnostic {
                    severity: Severity::Error,
                    code: "BUNDLE_STALE_EXPORT".to_string(),
                    design_object: rel.clone(),
                    message: format!(
                        "Export bundle revision {} is stale behind project revision {}.",
                        bm.source_revision, manifest.revision
                    ),
                    evidence: format!(
                        "bundle_rev={} current_rev={}",
                        bm.source_revision, manifest.revision
                    ),
                    remediation: "Run `makey export` to rebuild deterministic bundle.".to_string(),
                });
            }
            for (file, live_hash) in &current_hashes {
                match bm.source_hashes.get(file) {
                    Some(recorded) if recorded == live_hash => {}
                    other => {
                        report.push_diag(Diagnostic {
                            severity: Severity::Error,
                            code: "BUNDLE_STALE_EXPORT".to_string(),
                            design_object: file.clone(),
                            message: format!(
                                "Source file '{file}' changed since bundle-manifest.json was generated."
                            ),
                            evidence: format!("recorded={other:?} live={live_hash}"),
                            remediation: "Run `makey export` so fabrication outputs match latest sources.".to_string(),
                        });
                    }
                }
            }
        }
    }

    if let Some(exp) = &manifest.exports
        && exp.source_revision != manifest.revision
    {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "BUNDLE_STALE_EXPORT".to_string(),
            design_object: "exports".to_string(),
            message: format!(
                "Manifest export record revision {} != current revision {}.",
                exp.source_revision, manifest.revision
            ),
            evidence: format!("export_rev={}", exp.source_revision),
            remediation: "Re-export fabrication bundle for current revision.".to_string(),
        });
    }

    Ok(())
}

/// Runs verification and creates a deterministic fabrication ZIP bundle inside `out_rel`.
pub fn run_export(sandbox: &ProjectSandbox, out_rel: &Path) -> MakeyResult<EvidenceReport> {
    let (_, manifest) = load_manifest(sandbox)?;
    let check_report = run_check_without_staleness(sandbox)?;
    if !check_report.status.is_ok() {
        let mut failed = check_report;
        failed.command = "export".to_string();
        return Ok(failed);
    }

    let out_dir = sandbox.resolve(out_rel)?;
    std::fs::create_dir_all(&out_dir)?;

    let source_hashes = collect_source_hashes(sandbox, &manifest)?;
    let mut payload_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();

    // Package project manifest + fabrication files cleanly using sorted deterministic paths.
    let manifest_bytes = std::fs::read(sandbox.resolve_existing(Path::new(MANIFEST_FILENAME))?)?;
    payload_files.insert("makey.project.json".to_string(), manifest_bytes);

    let mapped: [(&Option<String>, &str); 8] = [
        (&manifest.artifacts.schematic, "source/eda/"),
        (&manifest.artifacts.pcb, "source/eda/"),
        (&manifest.artifacts.enclosure_scad, "fab/enclosure/"),
        (&manifest.artifacts.enclosure_freecad, "fab/enclosure/"),
        (&manifest.artifacts.enclosure_stl, "fab/enclosure/"),
        (&manifest.artifacts.enclosure_3mf, "fab/enclosure/"),
        (&manifest.artifacts.bom_csv, "fab/pcb/"),
        (&manifest.artifacts.cpl_csv, "fab/pcb/"),
    ];

    for (opt, prefix) in mapped {
        if let Some(rel) = opt {
            let p = sandbox.resolve_existing(Path::new(rel))?;
            let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("artifact");
            payload_files.insert(format!("{prefix}{fname}"), std::fs::read(&p)?);
        }
    }

    if let Some(fw_rel) = &manifest.artifacts.firmware_src {
        let p = sandbox.resolve_existing(Path::new(fw_rel))?;
        let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("firmware");
        payload_files.insert(format!("firmware/{fname}"), std::fs::read(&p)?);
    }

    if let Some(gdir_rel) = &manifest.artifacts.gerber_dir {
        let gdir = sandbox.resolve_existing(Path::new(gdir_rel))?;
        let mut entries: Vec<_> = std::fs::read_dir(&gdir)?
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.is_file())
            .collect();
        entries.sort();
        for p in entries {
            let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("layer");
            payload_files.insert(format!("fab/pcb/gerbers/{fname}"), std::fs::read(&p)?);
        }
    }

    let mut embedded_report = check_report.clone();
    embedded_report.project_root = ".".to_string();
    let check_json = serde_json::to_vec_pretty(&embedded_report)?;
    payload_files.insert("evidence/check-report.json".to_string(), check_json);

    let mut bundle_files_hashes = BTreeMap::new();
    for (k, bytes) in &payload_files {
        bundle_files_hashes.insert(k.clone(), sha256_bytes(bytes));
    }

    let bundle_manifest = BundleManifest {
        schema_version: "1.0.0".to_string(),
        project_id: manifest.project_id.clone(),
        source_revision: manifest.revision,
        source_hashes: source_hashes.clone(),
        bundle_files: bundle_files_hashes,
    };
    let bm_bytes = serde_json::to_vec_pretty(&bundle_manifest)?;
    payload_files.insert("bundle-manifest.json".to_string(), bm_bytes.clone());

    let bm_path = out_dir.join("bundle-manifest.json");
    std::fs::write(&bm_path, &bm_bytes)?;

    let zip_name = format!(
        "makey-bundle-{}-rev{}.zip",
        manifest.project_id, manifest.revision
    );
    let zip_path = out_dir.join(&zip_name);
    write_deterministic_zip(&zip_path, &payload_files)?;
    let zip_hash = sha256_file(&zip_path)?;

    let mut report = EvidenceReport::new("export", sandbox.root_display(), manifest.revision);
    report.input_hashes = source_hashes;
    report.tool_versions = probe_external_tools();
    report
        .artifact_digests
        .insert(sandbox.relative_posix(&zip_path)?, zip_hash.clone());
    report
        .artifact_digests
        .insert(sandbox.relative_posix(&bm_path)?, sha256_bytes(&bm_bytes));
    report.assumptions.push(
        "Bundle ZIP uses deterministic lexicographical order, deflate compression, and 1980-01-01 timestamps for bit-identical reproducibility.".to_string(),
    );
    report.coverage_limits = check_report.coverage_limits;
    report.data = serde_json::json!({
        "zip_path": sandbox.relative_posix(&zip_path)?,
        "zip_sha256": zip_hash,
        "bundle_manifest_path": sandbox.relative_posix(&bm_path)?,
        "file_count": payload_files.len(),
    });
    Ok(report)
}

fn write_deterministic_zip(zip_path: &Path, files: &BTreeMap<String, Vec<u8>>) -> MakeyResult<()> {
    let f = std::fs::File::create(zip_path)?;
    let mut zw = ZipWriter::new(f);
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(
            DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0)
                .map_err(|e| MakeyError::InvalidInput(format!("zip date error: {e:?}")))?,
        )
        .unix_permissions(0o644);
    for (name, bytes) in files {
        zw.start_file(name, opts)
            .map_err(|e| MakeyError::ParseError(format!("zip start_file error: {e}")))?;
        zw.write_all(bytes)?;
    }
    zw.finish()
        .map_err(|e| MakeyError::ParseError(format!("zip finish error: {e}")))?;
    Ok(())
}

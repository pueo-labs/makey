use crate::cad::try_export_freecad_step;
use crate::check::run_check_without_staleness;
use crate::doctor::probe_external_tools;
use crate::error::{MakeyError, MakeyResult};
use crate::ledger::load_manifest;
use crate::sandbox::ProjectSandbox;
use crate::schema::{
    Diagnostic, EvidenceReport, MANIFEST_FILENAME, ProjectManifest, Severity, sha256_bytes,
    sha256_file,
};
use crate::temp::{ScopedTempDir, validate_safe_identifier};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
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

#[derive(Debug, Clone)]
struct CplRow {
    ref_des: String,
    pos_x: f64,
    pos_y: f64,
    rot: f64,
    side: String,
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
            let safe_p = sandbox.resolve_existing(&p)?;
            let rel = sandbox.relative_posix(&safe_p)?;
            hashes.insert(rel, sha256_file(&safe_p)?);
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
            let safe_p = sandbox.resolve_existing(&p)?;
            let rel = sandbox.relative_posix(&safe_p)?;
            report
                .input_hashes
                .insert(rel.clone(), sha256_file(&safe_p)?);
            let txt = std::fs::read_to_string(&safe_p)?;
            let ext = safe_p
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
        verify_bom_csv_rows(bom_rel, &bom_txt, manifest, report);
    }

    if let Some(cpl_rel) = &manifest.artifacts.cpl_csv {
        let p = sandbox.resolve_existing(Path::new(cpl_rel))?;
        report
            .input_hashes
            .insert(cpl_rel.clone(), sha256_file(&p)?);
        let cpl_txt = std::fs::read_to_string(&p)?;
        verify_cpl_csv_rows(cpl_rel, &cpl_txt, manifest, report);
    }

    if check_staleness {
        verify_export_freshness(sandbox, manifest, report)?;
    }

    Ok(())
}

fn verify_bom_csv_rows(
    bom_rel: &str,
    bom_txt: &str,
    manifest: &ProjectManifest,
    report: &mut EvidenceReport,
) {
    let mut lines = bom_txt.lines().filter(|l| !l.trim().is_empty());
    let Some(header_line) = lines.next() else {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "BUNDLE_BOM_MISMATCH".to_string(),
            design_object: bom_rel.to_string(),
            message: format!("BOM CSV '{bom_rel}' is empty."),
            evidence: "missing header".to_string(),
            remediation: "Regenerate bom.csv from canonical manifest.".to_string(),
        });
        return;
    };
    let headers: Vec<String> = parse_csv_line(header_line)
        .into_iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();
    let idx_ref = find_col(&headers, &["ref", "designator"]).unwrap_or(0);
    let idx_mpn = find_col(&headers, &["mpn", "part number"]);
    let idx_qty = find_col(&headers, &["qty", "quantity"]);
    let idx_fp = find_col(&headers, &["footprint", "package"]);

    let mut rows_by_ref: HashMap<String, Vec<String>> = HashMap::new();
    for line in lines {
        let cols = parse_csv_line(line);
        if let Some(ref_val) = cols.get(idx_ref) {
            let key = ref_val.trim().to_string();
            if !key.is_empty() {
                rows_by_ref.insert(key, cols);
            }
        }
    }

    for part in &manifest.parts {
        match rows_by_ref.get(&part.ref_des) {
            None => report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "BUNDLE_BOM_MISMATCH".to_string(),
                design_object: part.ref_des.clone(),
                message: format!(
                    "Manifest part '{}' missing from '{}'.",
                    part.ref_des, bom_rel
                ),
                evidence: "missing BOM row".to_string(),
                remediation: "Regenerate bom.csv from canonical manifest.".to_string(),
            }),
            Some(cols) => {
                if let Some(i) = idx_mpn
                    && cols.get(i).map(|s| s.trim()) != Some(part.mpn.as_str())
                {
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "BUNDLE_BOM_MISMATCH".to_string(),
                        design_object: part.ref_des.clone(),
                        message: format!(
                            "BOM MPN mismatch for '{}': csv {:?} != manifest '{}'.",
                            part.ref_des,
                            cols.get(i),
                            part.mpn
                        ),
                        evidence: "MPN mismatch".to_string(),
                        remediation: "Synchronize bom.csv MPN with manifest.".to_string(),
                    });
                }
                if let Some(i) = idx_qty
                    && cols.get(i).and_then(|s| s.trim().parse::<u32>().ok()) != Some(part.quantity)
                {
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "BUNDLE_BOM_MISMATCH".to_string(),
                        design_object: part.ref_des.clone(),
                        message: format!(
                            "BOM quantity mismatch for '{}': csv {:?} != manifest {}.",
                            part.ref_des,
                            cols.get(i),
                            part.quantity
                        ),
                        evidence: "Qty mismatch".to_string(),
                        remediation: "Synchronize bom.csv quantities with manifest.".to_string(),
                    });
                }
                if let Some(i) = idx_fp
                    && cols.get(i).map(|s| s.trim()) != Some(part.footprint.as_str())
                {
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "BUNDLE_BOM_MISMATCH".to_string(),
                        design_object: part.ref_des.clone(),
                        message: format!(
                            "BOM footprint mismatch for '{}': csv {:?} != manifest '{}'.",
                            part.ref_des,
                            cols.get(i),
                            part.footprint
                        ),
                        evidence: "Footprint mismatch".to_string(),
                        remediation: "Synchronize bom.csv footprints with manifest.".to_string(),
                    });
                }
            }
        }
    }
}

fn verify_cpl_csv_rows(
    cpl_rel: &str,
    cpl_txt: &str,
    manifest: &ProjectManifest,
    report: &mut EvidenceReport,
) -> Vec<CplRow> {
    let parsed = parse_cpl_rows(cpl_txt);
    let Ok(rows) = parsed else {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "BUNDLE_CPL_MISMATCH".to_string(),
            design_object: cpl_rel.to_string(),
            message: format!(
                "Placement CSV '{cpl_rel}' failed validation: {}",
                parsed.unwrap_err()
            ),
            evidence: "invalid CPL rows".to_string(),
            remediation:
                "Export valid pick-and-place coordinates with numeric PosX/PosY/Rot and Side."
                    .to_string(),
        });
        return Vec::new();
    };
    if rows.is_empty() {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "BUNDLE_CPL_MISMATCH".to_string(),
            design_object: cpl_rel.to_string(),
            message: "Placement CSV (cpl.csv) contains no component rows.".to_string(),
            evidence: "empty CPL".to_string(),
            remediation: "Export valid pick-and-place coordinates.".to_string(),
        });
        return rows;
    }

    let cpl_refs: BTreeSet<&str> = rows.iter().map(|r| r.ref_des.as_str()).collect();
    for part in &manifest.parts {
        if !cpl_refs.contains(part.ref_des.as_str()) {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "BUNDLE_CPL_MISMATCH".to_string(),
                design_object: part.ref_des.clone(),
                message: format!(
                    "Manifest part '{}' missing from placement CSV '{}'.",
                    part.ref_des, cpl_rel
                ),
                evidence: "missing CPL row".to_string(),
                remediation: "Include all placed components in cpl.csv.".to_string(),
            });
        }
    }
    rows
}

fn parse_cpl_rows(cpl_txt: &str) -> Result<Vec<CplRow>, String> {
    let mut lines = cpl_txt.lines().filter(|l| !l.trim().is_empty());
    let header_line = lines.next().ok_or_else(|| "empty CPL file".to_string())?;
    let headers: Vec<String> = parse_csv_line(header_line)
        .into_iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();
    let idx_ref = find_col(&headers, &["ref", "designator"]).unwrap_or(0);
    let idx_x = find_col(&headers, &["posx", "mid x", "mid x(mm)"]).unwrap_or(3);
    let idx_y = find_col(&headers, &["posy", "mid y", "mid y(mm)"]).unwrap_or(4);
    let idx_rot = find_col(&headers, &["rot", "rotation"]).unwrap_or(5);
    let idx_side = find_col(&headers, &["side", "layer"]).unwrap_or(6);

    let mut out = Vec::new();
    for line in lines {
        let cols = parse_csv_line(line);
        let ref_des = cols
            .get(idx_ref)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "missing CPL designator".to_string())?;
        let pos_x = cols
            .get(idx_x)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("invalid PosX for '{ref_des}'"))?;
        let pos_y = cols
            .get(idx_y)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("invalid PosY for '{ref_des}'"))?;
        let rot = cols
            .get(idx_rot)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("invalid Rotation for '{ref_des}'"))?;
        let side_raw = cols
            .get(idx_side)
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(side_raw.as_str(), "top" | "bottom" | "f.cu" | "b.cu") {
            return Err(format!("invalid layer/side '{side_raw}' for '{ref_des}'"));
        }
        let side = if side_raw == "b.cu" {
            "bottom".to_string()
        } else if side_raw == "f.cu" {
            "top".to_string()
        } else {
            side_raw
        };
        out.push(CplRow {
            ref_des,
            pos_x,
            pos_y,
            rot,
            side,
        });
    }
    Ok(out)
}

fn find_col(headers: &[String], candidates: &[&str]) -> Option<usize> {
    headers
        .iter()
        .position(|h| candidates.iter().any(|c| h == c))
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => {
                fields.push(std::mem::take(&mut cur));
            }
            other => cur.push(other),
        }
    }
    fields.push(cur);
    fields
}

fn csv_cell(val: &str) -> String {
    if val.contains(',') || val.contains('"') || val.contains('\n') {
        format!("\"{}\"", val.replace('"', "\"\""))
    } else {
        val.to_string()
    }
}

fn verify_export_freshness(
    sandbox: &ProjectSandbox,
    manifest: &ProjectManifest,
    report: &mut EvidenceReport,
) -> MakeyResult<()> {
    let current_hashes = collect_source_hashes(sandbox, manifest)?;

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
    validate_safe_identifier(&manifest.project_id)?;

    let mut check_report = run_check_without_staleness(sandbox)?;
    if !check_report.status.is_ok() {
        check_report.command = "export".to_string();
        return Ok(check_report);
    }

    let out_dir = sandbox.resolve(out_rel)?;
    std::fs::create_dir_all(&out_dir)?;

    let source_hashes = collect_source_hashes(sandbox, &manifest)?;
    let mut payload_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();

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
            let safe_p = sandbox.resolve_existing(&p)?;
            let fname = safe_p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("layer");
            payload_files.insert(format!("fab/pcb/gerbers/{fname}"), std::fs::read(&safe_p)?);
        }
    }

    // Generate deterministic vendor-formatted BOM and CPL CSV profiles (JLCPCB & PCBWay).
    let (jlc_bom, pw_bom) = format_vendor_boms(&manifest);
    payload_files.insert(
        "fab/vendors/jlcpcb/bom.csv".to_string(),
        jlc_bom.into_bytes(),
    );
    payload_files.insert(
        "fab/vendors/pcbway/bom.csv".to_string(),
        pw_bom.into_bytes(),
    );

    if let Some(cpl_rel) = &manifest.artifacts.cpl_csv {
        let p = sandbox.resolve_existing(Path::new(cpl_rel))?;
        let cpl_txt = std::fs::read_to_string(&p)?;
        if let Ok(rows) = parse_cpl_rows(&cpl_txt) {
            let (jlc_cpl, pw_cpl) = format_vendor_cpls(&rows);
            payload_files.insert(
                "fab/vendors/jlcpcb/cpl.csv".to_string(),
                jlc_cpl.into_bytes(),
            );
            payload_files.insert(
                "fab/vendors/pcbway/cpl.csv".to_string(),
                pw_cpl.into_bytes(),
            );
        }
    }

    let tools = probe_external_tools();
    if let Some(fc_rel) = &manifest.artifacts.enclosure_freecad {
        let fc_path = sandbox.resolve_existing(Path::new(fc_rel))?;
        if let Ok(tmp) = ScopedTempDir::new("makey-step") {
            let step_path = tmp.path().join("enclosure.step");
            match try_export_freecad_step(&fc_path, &step_path, &tools) {
                Ok(true) => {
                    payload_files.insert(
                        "fab/enclosure/enclosure.step".to_string(),
                        std::fs::read(&step_path)?,
                    );
                }
                Ok(false) => {
                    check_report.coverage_limits.push(
                        "FreeCADCmd not installed; enclosure.step omitted from bundle (editable enclosure.py included)."
                            .to_string(),
                    );
                }
                Err(msg) => {
                    check_report
                        .coverage_limits
                        .push(format!("FreeCADCmd STEP export skipped: {msg}"));
                }
            }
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

    let bm_path = sandbox.resolve(&out_rel.join("bundle-manifest.json"))?;
    std::fs::write(&bm_path, &bm_bytes)?;

    let zip_name = format!(
        "makey-bundle-{}-rev{}.zip",
        manifest.project_id, manifest.revision
    );
    let zip_path = sandbox.resolve(&out_rel.join(&zip_name))?;
    write_deterministic_zip(&zip_path, &payload_files)?;
    let zip_hash = sha256_file(&zip_path)?;

    let mut report = EvidenceReport::new("export", sandbox.root_display(), manifest.revision);
    report.input_hashes = source_hashes;
    report.tool_versions = tools;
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

pub fn format_vendor_boms(manifest: &ProjectManifest) -> (String, String) {
    use std::fmt::Write;
    let mut jlc = String::from("Comment,Designator,Footprint,LCSC Part #\n");
    let mut pw =
        String::from("Designator,Quantity,Manufacturer,Part Number,Footprint,Description\n");
    for part in &manifest.parts {
        let lcsc = part.lcsc_part.as_deref().unwrap_or("");
        let _ = writeln!(
            jlc,
            "{},{},{},{}",
            csv_cell(&part.mpn),
            csv_cell(&part.ref_des),
            csv_cell(&part.footprint),
            csv_cell(lcsc)
        );
        let _ = writeln!(
            pw,
            "{},{},{},{},{},{}",
            csv_cell(&part.ref_des),
            part.quantity,
            csv_cell(&part.manufacturer),
            csv_cell(&part.mpn),
            csv_cell(&part.footprint),
            csv_cell(&part.notes)
        );
    }
    (jlc, pw)
}

fn format_vendor_cpls(rows: &[CplRow]) -> (String, String) {
    use std::fmt::Write;
    let mut jlc = String::from("Designator,Mid X,Mid Y,Rotation,Layer\n");
    let mut pw = String::from("Designator,Layer,Mid X(mm),Mid Y(mm),Rotation\n");
    for r in rows {
        let _ = writeln!(
            jlc,
            "{},{:.3},{:.3},{:.1},{}",
            csv_cell(&r.ref_des),
            r.pos_x,
            r.pos_y,
            r.rot,
            csv_cell(&r.side)
        );
        let _ = writeln!(
            pw,
            "{},{},{:.3},{:.3},{:.1}",
            csv_cell(&r.ref_des),
            csv_cell(&r.side),
            r.pos_x,
            r.pos_y,
            r.rot
        );
    }
    (jlc, pw)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp::ScopedTempDir;
    use std::io::Read;
    use zip::ZipArchive;

    fn copy_dir_all(src: &Path, dst: &Path) {
        std::fs::create_dir_all(dst).unwrap();
        for entry in std::fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            let ty = entry.file_type().unwrap();
            if ty.is_dir() {
                copy_dir_all(&entry.path(), &dst.join(entry.file_name()));
            } else {
                std::fs::copy(entry.path(), dst.join(entry.file_name())).unwrap();
            }
        }
    }

    #[test]
    fn exported_zip_contains_valid_jlcpcb_and_pcbway_csvs() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("fixtures/fleet-lantern/custom-carrier");
        let tmp = ScopedTempDir::new("makey_bundle_zip_test").unwrap();
        let ws = tmp.path().join("ws");
        copy_dir_all(&root, &ws);
        let sb = ProjectSandbox::new(&ws).unwrap();
        let exp = run_export(&sb, Path::new("out")).unwrap();
        let zip_path = ws.join(exp.data["zip_path"].as_str().unwrap());
        let mut arc = ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
        for (entry, expected_hdr) in [
            (
                "fab/vendors/jlcpcb/bom.csv",
                "Comment,Designator,Footprint,LCSC Part #",
            ),
            (
                "fab/vendors/jlcpcb/cpl.csv",
                "Designator,Mid X,Mid Y,Rotation,Layer",
            ),
            (
                "fab/vendors/pcbway/bom.csv",
                "Designator,Quantity,Manufacturer,Part Number,Footprint,Description",
            ),
            (
                "fab/vendors/pcbway/cpl.csv",
                "Designator,Layer,Mid X(mm),Mid Y(mm),Rotation",
            ),
        ] {
            let mut f = arc.by_name(entry).unwrap();
            let mut s = String::new();
            f.read_to_string(&mut s).unwrap();
            assert_eq!(s.lines().next().unwrap(), expected_hdr);
            assert!(s.lines().count() >= 6);
        }
    }
}

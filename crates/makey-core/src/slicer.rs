use crate::cad::parse_mesh_file;
use crate::doctor::probe_external_tools;
use crate::error::{MakeyError, MakeyResult};
use crate::ledger::load_manifest;
use crate::sandbox::ProjectSandbox;
use crate::schema::{Diagnostic, EvidenceReport, MANIFEST_FILENAME, Severity, sha256_file};
use crate::temp::ScopedTempDir;
use serde::Serialize;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use zip::ZipArchive;

#[derive(Debug, Clone, Serialize)]
pub struct SlicePreviewReport {
    pub printer_profile: String,
    pub material_profile: String,
    pub process_profile: String,
    pub layer_height_mm: f64,
    pub wall_loops: u32,
    pub infill_percent: u32,
    pub mesh_file: String,
    pub bbox_mm: [f64; 3],
    pub part_volume_cm3: f64,
    pub estimated_layers: u32,
    pub estimated_filament_grams: f64,
    pub estimated_filament_cost_usd: f64,
    pub estimated_print_minutes: u32,
    pub slicer_backend: String,
    pub print_dispatched: bool,
    pub slicer_warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BambuSliceMetrics {
    pub used_g: Option<f64>,
    pub minutes: u32,
    pub layers: Option<u32>,
    pub wall_loops: Option<u32>,
    pub infill_percent: Option<u32>,
    pub warning_message: Option<String>,
}

/// Computes an offline local slicing preview using pinned Bambu printer,
/// filament, and process parameters without triggering any printer action.
/// Invokes headless `bambu-studio` CLI when installed to extract real slice
/// metadata; otherwise falls back cleanly to deterministic mesh estimation.
pub fn run_preview(
    sandbox: &ProjectSandbox,
    printer: &str,
    material: &str,
    layer_height_mm: f64,
) -> MakeyResult<EvidenceReport> {
    if !layer_height_mm.is_finite() || !(0.04..=1.0).contains(&layer_height_mm) {
        return Err(MakeyError::InvalidInput(format!(
            "layer_height_mm {layer_height_mm} must be finite and within 0.04..=1.0 mm"
        )));
    }

    let (manifest_path, manifest) = load_manifest(sandbox)?;
    let mut report = EvidenceReport::new("preview", sandbox.root_display(), manifest.revision);
    report
        .input_hashes
        .insert(MANIFEST_FILENAME.to_string(), sha256_file(&manifest_path)?);
    report.tool_versions = probe_external_tools();

    let mesh_rel = manifest
        .artifacts
        .enclosure_3mf
        .as_deref()
        .or(manifest.artifacts.enclosure_stl.as_deref())
        .unwrap_or("");

    let mut mesh_abs: Option<PathBuf> = None;
    let (bbox_mm, vol_cm3, used_mesh) = if !mesh_rel.is_empty() {
        let p = sandbox.resolve_existing(Path::new(mesh_rel))?;
        report
            .input_hashes
            .insert(mesh_rel.to_string(), sha256_file(&p)?);
        let parsed = parse_mesh_file(&p)?;
        mesh_abs = Some(p);
        (
            parsed.stats.size_mm,
            parsed.stats.signed_volume_mm3 / 1000.0,
            mesh_rel.to_string(),
        )
    } else {
        let [w, d, h] = manifest.mechanical.enclosure_outer_mm;
        let t = manifest.mechanical.wall_thickness_mm;
        let outer_vol = w * d * h;
        let inner_vol = (w - 2.0 * t).max(0.0) * (d - 2.0 * t).max(0.0) * (h - 2.0 * t).max(0.0);
        (
            [w, d, h],
            (outer_vol - inner_vol) / 1000.0,
            "parametric_spec_fallback".to_string(),
        )
    };

    let density_g_cm3 = if material.to_ascii_lowercase().contains("petg") {
        1.27
    } else {
        1.24
    };
    let spool_usd_per_kg = 19.99;
    let effective_fill = 0.85;
    let mut filament_grams = (vol_cm3 * density_g_cm3 * effective_fill * 100.0).round() / 100.0;
    let mut layers = (bbox_mm[2] / layer_height_mm.max(0.08)).ceil() as u32;
    let mut minutes = ((filament_grams / 16.0) * 60.0).ceil().max(8.0) as u32;
    let mut wall_loops = 2u32;
    let mut infill_percent = 15u32;
    let mut slicer_warnings = Vec::new();

    let bambu_bin = report
        .tool_versions
        .get("bambu-studio")
        .filter(|t| t.installed)
        .and_then(|t| t.binary_path.as_deref())
        .map(str::to_string);

    let backend = match (bambu_bin, mesh_abs.as_deref()) {
        (Some(bin), Some(mpath)) => {
            match invoke_bambu_slice(&bin, mpath, printer, material, layer_height_mm) {
                Ok(Some(metrics)) => {
                    if let Some(g) = metrics.used_g
                        && g > 0.0
                    {
                        filament_grams = g;
                    } else {
                        report.coverage_limits.push(
                            "bambu-studio CLI returned 0.0g filament mass (inherited filament profile density); retained mesh-derived filament mass alongside real slicer time/wall/infill metrics."
                                .to_string(),
                        );
                    }
                    minutes = metrics.minutes.max(1);
                    if let Some(lyr) = metrics.layers
                        && lyr > 0
                    {
                        layers = lyr;
                    }
                    if let Some(w) = metrics.wall_loops {
                        wall_loops = w;
                    }
                    if let Some(inf) = metrics.infill_percent {
                        infill_percent = inf;
                    }
                    if let Some(warn_msg) = metrics.warning_message {
                        slicer_warnings.push(warn_msg.clone());
                        report.push_diag(Diagnostic {
                            severity: Severity::Info,
                            code: "SLICER_PRINTABILITY_WARNING".to_string(),
                            design_object: used_mesh.clone(),
                            message: warn_msg,
                            evidence: "bambu-studio result.json warning_message".to_string(),
                            remediation:
                                "Review orientation/supports in Bambu Studio before manual SD-card export."
                                    .to_string(),
                        });
                    }
                    "bambu-studio-cli".to_string()
                }
                Ok(None) => {
                    report.coverage_limits.push(
                        "bambu-studio CLI ran without readable slice metrics; fell back to deterministic mesh-derived geometry estimate."
                            .to_string(),
                    );
                    "makey-offline-mesh-estimator".to_string()
                }
                Err(err) => {
                    report.coverage_limits.push(format!(
                        "bambu-studio CLI slice failed ({err}); fell back to deterministic mesh-derived geometry estimate."
                    ));
                    "makey-offline-mesh-estimator".to_string()
                }
            }
        }
        _ => {
            report.coverage_limits.push(
                "bambu-studio not installed; deterministic mesh-derived geometry estimate only (no G-code generation or print dispatch)."
                    .to_string(),
            );
            "makey-offline-mesh-estimator".to_string()
        }
    };

    let filament_cost = ((filament_grams / 1000.0) * spool_usd_per_kg * 100.0).round() / 100.0;

    report
        .assumptions
        .push("Manual SD-card / local review handoff only; print_dispatched=false.".to_string());

    let preview = SlicePreviewReport {
        printer_profile: printer.to_string(),
        material_profile: material.to_string(),
        process_profile: format!("{layer_height_mm:.2}mm Standard @BBL"),
        layer_height_mm,
        wall_loops,
        infill_percent,
        mesh_file: used_mesh,
        bbox_mm,
        part_volume_cm3: (vol_cm3 * 100.0).round() / 100.0,
        estimated_layers: layers,
        estimated_filament_grams: filament_grams,
        estimated_filament_cost_usd: filament_cost,
        estimated_print_minutes: minutes,
        slicer_backend: backend,
        print_dispatched: false,
        slicer_warnings,
    };

    report.data = serde_json::to_value(preview)?;
    Ok(report)
}

fn find_bbl_profiles_dir(bin: &str) -> Option<PathBuf> {
    let bin_path = Path::new(bin);
    let mut candidates = Vec::new();
    if let Some(parent) = bin_path.parent() {
        candidates.push(parent.join("resources").join("profiles").join("BBL"));
        if let Some(gp) = parent.parent() {
            candidates.push(gp.join("Resources").join("profiles").join("BBL"));
        }
    }
    candidates.push(PathBuf::from(
        r"C:\Program Files\Bambu Studio\resources\profiles\BBL",
    ));
    candidates.push(PathBuf::from(
        "/usr/share/BambuStudio/resources/profiles/BBL",
    ));
    candidates.into_iter().find(|p| p.is_dir())
}

fn resolve_bbl_profiles(
    bbl_dir: &Path,
    printer: &str,
    material: &str,
    layer_height_mm: f64,
) -> (Option<String>, Option<String>) {
    let p_low = printer.to_ascii_lowercase();
    let (machine_file, machine_tag) = if p_low.contains("a1 mini") {
        ("Bambu Lab A1 mini 0.4 nozzle.json", "A1M")
    } else if p_low.contains("a1") {
        ("Bambu Lab A1 0.4 nozzle.json", "A1")
    } else if p_low.contains("p1s") {
        ("Bambu Lab P1S 0.4 nozzle.json", "X1C")
    } else {
        ("Bambu Lab X1 Carbon 0.4 nozzle.json", "X1C")
    };

    let proc_preferred = format!("{layer_height_mm:.2}mm Standard @BBL {machine_tag}.json");
    let proc_fallback = format!("0.20mm Standard @BBL {machine_tag}.json");
    let m_path = bbl_dir.join("machine").join(machine_file);
    let p_path = if bbl_dir.join("process").join(&proc_preferred).is_file() {
        bbl_dir.join("process").join(&proc_preferred)
    } else {
        bbl_dir.join("process").join(&proc_fallback)
    };
    let settings = if m_path.is_file() && p_path.is_file() {
        Some(format!("{};{}", m_path.display(), p_path.display()))
    } else {
        None
    };

    let m_low = material.to_ascii_lowercase();
    let fil_candidates: &[&str] = if m_low.contains("petg") {
        &[
            "Bambu PETG Basic @BBL A1M.json",
            "Generic PETG @BBL A1M.json",
            "Bambu PETG Basic @BBL X1C.json",
        ]
    } else if m_low.contains("matte") {
        &[
            "Bambu PLA Matte @BBL A1M.json",
            "Bambu PLA Matte @BBL X1C.json",
        ]
    } else {
        &[
            "Bambu PLA Basic @BBL A1M.json",
            "Bambu PLA Basic @BBL X1C.json",
        ]
    };
    let fil_path = fil_candidates
        .iter()
        .map(|f| bbl_dir.join("filament").join(f))
        .find(|p| p.is_file())
        .map(|p| p.display().to_string());

    (settings, fil_path)
}

fn invoke_bambu_slice(
    bin: &str,
    mesh_path: &Path,
    printer: &str,
    material: &str,
    layer_height_mm: f64,
) -> Result<Option<BambuSliceMetrics>, String> {
    let tmp = ScopedTempDir::new("makey-bambu").map_err(|e| e.to_string())?;
    let abs_mesh = std::fs::canonicalize(mesh_path).unwrap_or_else(|_| mesh_path.to_path_buf());
    let mut cmd = Command::new(bin);
    cmd.current_dir(tmp.path());
    if let Some(bbl_dir) = find_bbl_profiles_dir(bin) {
        let (settings, filament) =
            resolve_bbl_profiles(&bbl_dir, printer, material, layer_height_mm);
        if let Some(s) = settings {
            cmd.arg("--load-settings").arg(s);
        }
        if let Some(f) = filament {
            cmd.arg("--load-filaments").arg(f);
        }
    }
    let out_3mf = tmp.path().join("sliced.3mf");
    let output = cmd
        .arg("--arrange")
        .arg("1")
        .arg("--slice")
        .arg("0")
        .arg("--outputdir")
        .arg(tmp.path())
        .arg("--export-3mf")
        .arg("sliced.3mf")
        .arg(&abs_mesh)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "exit={} stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }

    let result_json_path = tmp.path().join("result.json");
    let mut metrics = if result_json_path.is_file() {
        let txt = std::fs::read_to_string(&result_json_path).map_err(|e| e.to_string())?;
        parse_bambu_result_json(&txt)
    } else {
        None
    };

    if out_3mf.is_file() {
        let file = std::fs::File::open(&out_3mf).map_err(|e| e.to_string())?;
        supplement_slice_metrics(&mut metrics, slice_info_from_archive(file));
    }
    Ok(metrics)
}
fn supplement_slice_metrics(
    metrics: &mut Option<BambuSliceMetrics>,
    info: Option<(f64, u32, u32)>,
) {
    if let Some((g, mins, lyr)) = info {
        if let Some(m) = metrics.as_mut() {
            if g > 0.0 && m.used_g.unwrap_or(0.0) <= 0.0 {
                m.used_g = Some(g);
            }
            if lyr > 0 {
                m.layers = Some(lyr);
            }
            if m.minutes == 0 {
                m.minutes = mins;
            }
        } else {
            *metrics = Some(BambuSliceMetrics {
                used_g: Some(g),
                minutes: mins,
                layers: (lyr > 0).then_some(lyr),
                wall_loops: None,
                infill_percent: None,
                warning_message: None,
            });
        }
    }
}

const MAX_SLICE_INFO: u64 = 4 * 1024 * 1024;

// Supplement result.json only with a complete, unambiguous metadata entry.
fn slice_info_from_archive(reader: impl Read + std::io::Seek) -> Option<(f64, u32, u32)> {
    let mut archive = ZipArchive::new(reader).ok()?;
    let mut info = None;
    for i in 0..archive.len() {
        let file = archive.by_index(i).ok()?;
        if !file
            .name()
            .ok()?
            .eq_ignore_ascii_case("Metadata/slice_info.config")
        {
            continue;
        }
        let size = file.size();
        if info.is_some() || size > MAX_SLICE_INFO {
            return None;
        }
        let mut xml = String::new();
        file.take(MAX_SLICE_INFO + 1)
            .read_to_string(&mut xml)
            .ok()?;
        if xml.len() as u64 != size {
            return None;
        }
        info = Some(parse_bambu_slice_info_xml(&xml)?);
    }
    info
}

/// Parses Bambu Studio CLI's `result.json` output into structured slice metrics.
pub fn parse_bambu_result_json(json_str: &str) -> Option<BambuSliceMetrics> {
    let val: Value = serde_json::from_str(json_str).ok()?;
    let rc = val
        .get("return_code")
        .and_then(|v| v.as_i64())
        .unwrap_or(-1);
    if rc != 0 {
        return None;
    }
    let plate = val.get("sliced_plates")?.as_array()?.first()?;
    let total_sec = plate
        .get("total_predication")
        .or_else(|| plate.get("main_predication"))
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v > 0.0)?;
    let minutes = (total_sec / 60.0).ceil().max(1.0) as u32;

    let used_g = plate
        .get("filaments")
        .and_then(|f| f.as_array())
        .and_then(|arr| arr.first())
        .and_then(|f| f.get("total_used_g").or_else(|| f.get("main_used_g")))
        .and_then(|v| v.as_f64())
        .filter(|g| g.is_finite() && *g > 0.0)
        .map(|g| (g * 100.0).round() / 100.0);

    let wall_loops = val
        .get("wall_loops")
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);
    let infill_percent = val
        .get("sparse_infill_density")
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| v.round() as u32);
    let warning_message = plate
        .get("warning_message")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Some(BambuSliceMetrics {
        used_g,
        minutes,
        layers: None,
        wall_loops,
        infill_percent,
        warning_message,
    })
}

/// Parses Bambu Studio's `Metadata/slice_info.config` XML into `(grams, minutes, layers)`.
pub fn parse_bambu_slice_info_xml(xml: &str) -> Option<(f64, u32, u32)> {
    let mut weight_g: Option<f64> = None;
    let mut prediction_sec: Option<f64> = None;
    let mut layers: u32 = 0;

    for tag in xml.split('<') {
        if tag.starts_with("metadata ") {
            let key = xml_attr(tag, "key");
            let val = xml_attr(tag, "value");
            if let (Some(k), Some(v)) = (key, val) {
                match k {
                    "weight" => {
                        if let Ok(g) = v.parse::<f64>()
                            && g.is_finite()
                            && g > 0.0
                        {
                            weight_g = Some((g * 100.0).round() / 100.0);
                        }
                    }
                    "prediction" => {
                        if let Ok(sec) = v.parse::<f64>()
                            && sec.is_finite()
                            && sec > 0.0
                        {
                            prediction_sec = Some(sec);
                        }
                    }
                    "total_layer_number" | "layer_num" => {
                        if let Ok(l) = v.parse::<u32>() {
                            layers = layers.max(l);
                        }
                    }
                    _ => {}
                }
            }
        } else if tag.starts_with("filament ")
            && weight_g.is_none()
            && let Some(v) = xml_attr(tag, "used_g")
            && let Ok(g) = v.parse::<f64>()
            && g.is_finite()
            && g > 0.0
        {
            weight_g = Some((g * 100.0).round() / 100.0);
        }
    }

    let g = weight_g?;
    let mins = prediction_sec
        .map(|s| (s / 60.0).ceil().max(1.0) as u32)
        .unwrap_or_else(|| ((g / 16.0) * 60.0).ceil().max(1.0) as u32);
    Some((g, mins, layers))
}

fn xml_attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("{key}=\"");
    let idx = tag.find(&pat)?;
    let rest = &tag[idx + pat.len()..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supplement_preserves_reported_values_and_handles_absent_metadata() {
        let mut metrics = None;
        supplement_slice_metrics(&mut metrics, None);
        assert!(metrics.is_none());
        supplement_slice_metrics(&mut metrics, Some((0.0, 0, 0)));
        assert!(metrics.as_ref().unwrap().layers.is_none());
        supplement_slice_metrics(&mut metrics, Some((18.42, 39, 130)));
        supplement_slice_metrics(&mut metrics, Some((6.0, 3, 0)));
        supplement_slice_metrics(&mut metrics, None);
        let m = metrics.unwrap();
        assert_eq!(
            (m.used_g, m.minutes, m.layers),
            (Some(18.42), 39, Some(130))
        );
    }

    #[test]
    fn require_complete_unique_slice_metadata() {
        use std::io::{Cursor, Write};
        use zip::{ZipWriter, write::SimpleFileOptions};
        let read = |entries: &[(&str, &[u8])]| {
            let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
            for &(name, data) in entries {
                archive
                    .start_file(
                        name,
                        SimpleFileOptions::default()
                            .compression_method(zip::CompressionMethod::Stored),
                    )
                    .unwrap();
                archive.write_all(data).unwrap();
            }
            slice_info_from_archive(archive.finish().unwrap())
        };
        let name = "Metadata/slice_info.config";
        let upper = "METADATA/SLICE_INFO.CONFIG";
        let valid=br#"<config><metadata key="prediction" value="2340"/><metadata key="weight" value="18.42"/></config>"#;
        assert_eq!(
            read(&[("other", b""), (upper, valid)]),
            Some((18.42, 39, 0))
        );
        assert_eq!(read(&[(name, valid), (upper, valid)]), None);
        assert_eq!(read(&[(name, b"")]), None);
        assert_eq!(read(&[(name, &[255])]), None);
        let mut padded = valid.to_vec();
        padded.resize(MAX_SLICE_INFO as usize, b' ');
        assert!(read(&[(name, &padded)]).is_some());
        padded.push(b' ');
        assert!(read(&[(name, &padded)]).is_none());
    }

    #[test]
    fn parses_bambu_slice_info_metadata_xml() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<config>
  <plate>
    <metadata key="prediction" value="2340"/>
    <metadata key="weight" value="18.42"/>
    <metadata key="total_layer_number" value="130"/>
    <filament id="1" type="PLA" used_g="18.42" used_m="6.17"/>
  </plate>
</config>"#;
        let parsed = parse_bambu_slice_info_xml(xml).unwrap();
        assert_eq!(parsed, (18.42, 39, 130));
    }

    #[test]
    fn parses_bambu_cli_result_json() {
        let json_txt = r#"{
          "return_code": 0,
          "error_string": "Success.",
          "sparse_infill_density": 20.0,
          "wall_loops": 2,
          "sliced_plates": [{
            "total_predication": 4612.27,
            "filaments": [{"id": 1, "total_used_g": 21.35}],
            "warning_message": "It seems object enclosure.stl has floating cantilever."
          }]
        }"#;
        let m = parse_bambu_result_json(json_txt).unwrap();
        assert_eq!(m.used_g, Some(21.35));
        assert_eq!(m.minutes, 77);
        assert_eq!(m.wall_loops, Some(2));
        assert_eq!(m.infill_percent, Some(20));
        assert!(m.warning_message.unwrap().contains("floating cantilever"));
    }
}

use crate::cad::parse_mesh_file;
use crate::doctor::probe_external_tools;
use crate::error::{MakeyError, MakeyResult};
use crate::ledger::load_manifest;
use crate::sandbox::ProjectSandbox;
use crate::schema::{EvidenceReport, MANIFEST_FILENAME, sha256_file};
use crate::temp::ScopedTempDir;
use serde::Serialize;
use std::io::Read;
use std::path::Path;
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

    let mut mesh_abs: Option<std::path::PathBuf> = None;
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

    let bambu_bin = report
        .tool_versions
        .get("bambu-studio")
        .filter(|t| t.installed)
        .and_then(|t| t.binary_path.as_deref())
        .map(str::to_string);

    let backend = match (bambu_bin, mesh_abs.as_deref()) {
        (Some(bin), Some(mpath)) => match invoke_bambu_slice(&bin, mpath) {
            Ok(Some((g, mins, lyr))) => {
                filament_grams = g;
                minutes = mins.max(1);
                if lyr > 0 {
                    layers = lyr;
                }
                "bambu-studio-cli".to_string()
            }
            Ok(None) => {
                report.coverage_limits.push(
                    "bambu-studio CLI ran without Metadata/slice_info.config output; fell back to deterministic mesh-derived geometry estimate."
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
        },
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
        wall_loops: 2,
        infill_percent: 15,
        mesh_file: used_mesh,
        bbox_mm,
        part_volume_cm3: (vol_cm3 * 100.0).round() / 100.0,
        estimated_layers: layers,
        estimated_filament_grams: filament_grams,
        estimated_filament_cost_usd: filament_cost,
        estimated_print_minutes: minutes,
        slicer_backend: backend,
        print_dispatched: false,
    };

    report.data = serde_json::to_value(preview)?;
    Ok(report)
}

fn invoke_bambu_slice(bin: &str, mesh_path: &Path) -> Result<Option<(f64, u32, u32)>, String> {
    let tmp = ScopedTempDir::new("makey-bambu").map_err(|e| e.to_string())?;
    let out_3mf = tmp.path().join("sliced.3mf");
    let output = Command::new(bin)
        .arg("--outputdir")
        .arg(tmp.path())
        .arg("--slice")
        .arg("0")
        .arg("--export-3mf")
        .arg("sliced.3mf")
        .arg(mesh_path)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() || !out_3mf.exists() {
        return Err(format!(
            "exit={} stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let bytes = std::fs::read(&out_3mf).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let f = archive.by_index(i).map_err(|e| e.to_string())?;
        if f.name().eq_ignore_ascii_case("Metadata/slice_info.config") {
            let mut xml = String::new();
            f.take(4 * 1024 * 1024)
                .read_to_string(&mut xml)
                .map_err(|e| e.to_string())?;
            return Ok(parse_bambu_slice_info_xml(&xml));
        }
    }
    Ok(None)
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
}

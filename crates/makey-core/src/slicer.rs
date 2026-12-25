use crate::cad::parse_mesh_file;
use crate::doctor::probe_external_tools;
use crate::error::MakeyResult;
use crate::ledger::load_manifest;
use crate::sandbox::ProjectSandbox;
use crate::schema::{EvidenceReport, MANIFEST_FILENAME, sha256_file};
use serde::Serialize;
use std::path::Path;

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
pub fn run_preview(
    sandbox: &ProjectSandbox,
    printer: &str,
    material: &str,
    layer_height_mm: f64,
) -> MakeyResult<EvidenceReport> {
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

    let (bbox_mm, vol_cm3, used_mesh) = if !mesh_rel.is_empty() {
        let p = sandbox.resolve_existing(Path::new(mesh_rel))?;
        report
            .input_hashes
            .insert(mesh_rel.to_string(), sha256_file(&p)?);
        let parsed = parse_mesh_file(&p)?;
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
    // Solid shell walls at ~85% effective infill density accounting for seam/travel
    let effective_fill = 0.85;
    let filament_grams = (vol_cm3 * density_g_cm3 * effective_fill * 100.0).round() / 100.0;
    let filament_cost = ((filament_grams / 1000.0) * spool_usd_per_kg * 100.0).round() / 100.0;
    let layers = (bbox_mm[2] / layer_height_mm.max(0.08)).ceil() as u32;
    // Conservative desktop FDM rate (~16 g/hr including travel/first layer/purge)
    let minutes = ((filament_grams / 16.0) * 60.0).ceil().max(8.0) as u32;

    let bambu_installed = report
        .tool_versions
        .get("bambu-studio")
        .map(|t| t.installed)
        .unwrap_or(false);

    let backend = if bambu_installed {
        "bambu-studio-cli-detected".to_string()
    } else {
        report.coverage_limits.push(
            "bambu-studio not installed; deterministic mesh-derived geometry estimate only (no G-code generation or print dispatch).".to_string(),
        );
        "makey-offline-mesh-estimator".to_string()
    };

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

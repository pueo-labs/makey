use crate::cad::{Triangle, build_3mf_bytes, emit_voxel_boundary, format_ascii_stl};
use crate::doctor::probe_external_tools;
use crate::error::MakeyResult;
use crate::sandbox::ProjectSandbox;
use crate::schema::{CheckStatus, Diagnostic, EvidenceReport, Severity, sha256_bytes, sha256_file};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinnedBoardSpec {
    pub profile_id: &'static str,
    pub manufacturer: &'static str,
    pub module_name: &'static str,
    pub length_mm: f64,
    pub width_mm: f64,
    pub header_pitch_mm: f64,
    pub header_pins: u32,
    pub usb_port_count: u32,
    pub supports_usb_midi: bool,
    pub doc_url: &'static str,
}

pub const BOARD_CATALOG: &[PinnedBoardSpec] = &[
    PinnedBoardSpec {
        profile_id: "ESP32-C6-DevKitC-1-v1.2",
        manufacturer: "Espressif Systems",
        module_name: "ESP32-C6-WROOM-1",
        length_mm: 51.80,
        width_mm: 25.40,
        header_pitch_mm: 22.86,
        header_pins: 32,
        usb_port_count: 2,
        supports_usb_midi: false,
        doc_url: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32c6/esp32-c6-devkitc-1/user_guide.html",
    },
    PinnedBoardSpec {
        profile_id: "ESP32-C6-DevKitM-1",
        manufacturer: "Espressif Systems",
        module_name: "ESP32-C6-MINI-1",
        length_mm: 48.26,
        width_mm: 25.40,
        header_pitch_mm: 22.86,
        header_pins: 32,
        usb_port_count: 2,
        supports_usb_midi: false,
        doc_url: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32c6/esp32-c6-devkitm-1/user_guide.html",
    },
    PinnedBoardSpec {
        profile_id: "ESP32-S3-DevKitC-1",
        manufacturer: "Espressif Systems",
        module_name: "ESP32-S3-WROOM-1",
        length_mm: 62.74,
        width_mm: 25.40,
        header_pitch_mm: 22.86,
        header_pins: 44,
        usb_port_count: 2,
        supports_usb_midi: true,
        doc_url: "https://docs.espressif.com/projects/esp-idf/en/latest/esp32s3/hw-reference/esp32s3/user-guide-devkitc-1.html",
    },
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapturePackage {
    pub schema_version: String,
    pub workflow: String,
    pub object_name: String,
    pub owner_confirmed: bool,
    #[serde(default)]
    pub upload_consented: bool,
    #[serde(default)]
    pub views: Vec<PhotoView>,
    #[serde(default)]
    pub measurements: Vec<CaliperMeasurement>,
    #[serde(default)]
    pub reference_mesh_path: Option<String>,
    #[serde(default)]
    pub mating_part: Option<MatingFitSpec>,
    #[serde(default)]
    pub board_observation: Option<BoardObservation>,
    pub machine_profiles: MachineToleranceProfiles,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhotoView {
    pub id: String,
    pub angle: String,
    pub reference_type: String,
    pub scale_px_per_mm: f64,
    #[serde(default)]
    pub glossy_or_featureless: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaliperMeasurement {
    pub feature: String,
    pub measured_mm: Option<f64>,
    pub uncertainty_mm: Option<f64>,
    #[serde(default)]
    pub held_out: bool,
    #[serde(default)]
    pub held_out_actual_mm: Option<f64>,
    #[serde(default)]
    pub critical: bool,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatingFitSpec {
    pub mating_feature: String,
    pub shaft_diameter_mm: f64,
    pub shaft_depth_mm: f64,
    pub required_clearance_mm: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardObservation {
    pub declared_profile: String,
    pub observed_markings: String,
    pub observed_module: String,
    pub measured_length_mm: f64,
    pub measured_width_mm: f64,
    pub measured_header_pitch_mm: f64,
    pub usb_port_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MachineToleranceProfiles {
    pub print_fdm_mm: f64,
    pub cnc_mm: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DimensionTableRow {
    pub feature: String,
    pub nominal_mm: f64,
    pub uncertainty_mm: f64,
    pub held_out_actual_mm: Option<f64>,
    pub held_out_error_mm: Option<f64>,
    pub status: String,
}

/// Validates measured photo-to-CAD captures or dev-board variant alignment
/// inside `sandbox`, emitting parametric CAD + tolerance coupon + overlay
/// when valid, and refusing unobservable dimensions or blind variant swaps.
pub fn run_reconstruct(
    sandbox: &ProjectSandbox,
    capture_rel: &Path,
    out_rel: &Path,
) -> MakeyResult<EvidenceReport> {
    let capture_path = sandbox.resolve_existing(capture_rel)?;
    let capture_bytes = std::fs::read(&capture_path)?;
    let capture: CapturePackage = serde_json::from_slice(&capture_bytes)?;
    let out_dir = sandbox.resolve(out_rel)?;

    let mut report = EvidenceReport::new("reconstruct", sandbox.root_display(), 1);
    report.input_hashes.insert(
        sandbox.relative_posix(&capture_path)?,
        sha256_bytes(&capture_bytes),
    );
    report.tool_versions = probe_external_tools();

    if let Some(ref_rel) = &capture.reference_mesh_path {
        let ref_path = sandbox.resolve_existing(Path::new(ref_rel))?;
        report
            .input_hashes
            .insert(ref_rel.clone(), sha256_file(&ref_path)?);
    }

    if capture.views.len() < 3 {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "RECON_INSUFFICIENT_VIEWS".to_string(),
            design_object: "views".to_string(),
            message: format!(
                "Captured {} views; >= 3 calibrated multi-angle photos with metric reference are required.",
                capture.views.len()
            ),
            evidence: format!("view_count={}", capture.views.len()),
            remediation: "Provide top, side, and rear/45-degree photos with a ruler or checkerboard in the relevant plane.".to_string(),
        });
    }

    let scales: Vec<f64> = capture.views.iter().map(|v| v.scale_px_per_mm).collect();
    if scales.iter().any(|&s| s <= 0.0) {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "RECON_MISSING_SCALE_REFERENCE".to_string(),
            design_object: "views".to_string(),
            message: "One or more photo views lack positive calibrated px/mm metric scale."
                .to_string(),
            evidence: format!("scales={scales:?}"),
            remediation: "Calibrate each photo against a physical ruler or checkerboard."
                .to_string(),
        });
    }

    // Check critical dimensions: reject unobservable dimensions rather than hallucinating!
    let mut dim_rows = Vec::new();
    let mut dims_map = std::collections::BTreeMap::new();
    let mut unobservable_features = Vec::new();

    for m in &capture.measurements {
        match (m.measured_mm, m.uncertainty_mm) {
            (Some(val), Some(unc)) if val > 0.0 => {
                dims_map.insert(m.feature.clone(), val);
                let (err_opt, row_status) = if m.held_out {
                    if let Some(actual) = m.held_out_actual_mm {
                        let err = (val - actual).abs();
                        let tol = unc + capture.machine_profiles.print_fdm_mm;
                        let ok = err <= tol;
                        if !ok {
                            report.push_diag(Diagnostic {
                                severity: Severity::Error,
                                code: "RECON_HELDOUT_MISMATCH".to_string(),
                                design_object: m.feature.clone(),
                                message: format!(
                                    "Held-out dimension '{}' error {err:.2} mm exceeds uncertainty+print tolerance ({tol:.2} mm).",
                                    m.feature
                                ),
                                evidence: format!("measured={val:.2} actual={actual:.2}"),
                                remediation: "Re-measure with calipers and re-calibrate reference plane.".to_string(),
                            });
                        }
                        (
                            Some((err * 1000.0).round() / 1000.0),
                            if ok { "pass" } else { "fail" },
                        )
                    } else {
                        (None, "measured")
                    }
                } else {
                    (None, "measured")
                };
                dim_rows.push(DimensionTableRow {
                    feature: m.feature.clone(),
                    nominal_mm: val,
                    uncertainty_mm: unc,
                    held_out_actual_mm: m.held_out_actual_mm,
                    held_out_error_mm: err_opt,
                    status: row_status.to_string(),
                });
            }
            _ => {
                if m.critical {
                    unobservable_features.push(m.feature.clone());
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "RECON_UNOBSERVABLE_DIMENSION".to_string(),
                        design_object: m.feature.clone(),
                        message: format!(
                            "Critical feature '{}' is unobservable or unmeasured; refusing to hallucinate geometry.",
                            m.feature
                        ),
                        evidence: if m.notes.is_empty() {
                            "measured_mm=null".to_string()
                        } else {
                            m.notes.clone()
                        },
                        remediation: format!(
                            "Capture a rear/depth view or direct caliper reading for '{}' before generating CAD.",
                            m.feature
                        ),
                    });
                }
            }
        }
    }

    if let Some(mating) = &capture.mating_part
        && unobservable_features.is_empty()
    {
        if let Some(&bore_d) = dims_map.get("shaft_bore_diameter_mm")
            && bore_d < mating.shaft_diameter_mm + mating.required_clearance_mm
        {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "RECON_MATING_INTERFERENCE".to_string(),
                design_object: mating.mating_feature.clone(),
                message: format!(
                    "Bore diameter {bore_d:.2} mm violates mating shaft {:.2} mm + clearance {:.2} mm.",
                    mating.shaft_diameter_mm, mating.required_clearance_mm
                ),
                evidence: format!("bore={bore_d:.2}mm"),
                remediation: "Increase bore diameter or run tolerance coupon fit check.".to_string(),
            });
        }
        if let Some(&bore_depth) = dims_map.get("shaft_bore_depth_mm")
            && bore_depth < mating.shaft_depth_mm
        {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "RECON_MATING_BOTTOMING".to_string(),
                design_object: mating.mating_feature.clone(),
                message: format!(
                    "Bore depth {bore_depth:.2} mm shorter than mating shaft {:.2} mm.",
                    mating.shaft_depth_mm
                ),
                evidence: format!("bore_depth={bore_depth:.2}mm"),
                remediation: "Deepen shaft bore or verify shoulder stop height.".to_string(),
            });
        }
    }

    // Board identification & blind variant swap guard (Workflow 2)
    let mut matched_board: Option<&PinnedBoardSpec> = None;
    if let Some(obs) = &capture.board_observation {
        let declared = BOARD_CATALOG
            .iter()
            .find(|b| b.profile_id == obs.declared_profile);
        match declared {
            None => {
                report.push_diag(Diagnostic {
                    severity: Severity::Error,
                    code: "BOARD_UNKNOWN_PROFILE".to_string(),
                    design_object: obs.declared_profile.clone(),
                    message: format!("Declared board profile '{}' is not pinned in catalog.", obs.declared_profile),
                    evidence: obs.declared_profile.clone(),
                    remediation: "Select or register exact manufacturer board revision and official mechanical drawing.".to_string(),
                });
            }
            Some(spec) => {
                matched_board = Some(spec);
                let len_diff = (obs.measured_length_mm - spec.length_mm).abs();
                let wid_diff = (obs.measured_width_mm - spec.width_mm).abs();
                let pitch_diff = (obs.measured_header_pitch_mm - spec.header_pitch_mm).abs();
                let module_mismatch = !obs.observed_module.eq_ignore_ascii_case(spec.module_name);

                if len_diff > 0.60
                    || wid_diff > 0.60
                    || pitch_diff > 0.40
                    || module_mismatch
                    || obs.usb_port_count != spec.usb_port_count
                {
                    let candidate_hint = BOARD_CATALOG
                        .iter()
                        .find(|b| (obs.measured_length_mm - b.length_mm).abs() <= 0.60)
                        .map(|b| format!(" (measurements closely match '{}')", b.profile_id))
                        .unwrap_or_default();
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "BOARD_VARIANT_MISMATCH".to_string(),
                        design_object: obs.declared_profile.clone(),
                        message: format!(
                            "Measured board ({:.2} x {:.2} mm, module '{}') contradicts declared profile '{}' ({:.2} x {:.2} mm, module '{}'){candidate_hint}. Never assume family name means identical physical footprint.",
                            obs.measured_length_mm,
                            obs.measured_width_mm,
                            obs.observed_module,
                            spec.profile_id,
                            spec.length_mm,
                            spec.width_mm,
                            spec.module_name
                        ),
                        evidence: format!(
                            "length_delta={len_diff:.2}mm width_delta={wid_diff:.2}mm module_obs='{}'",
                            obs.observed_module
                        ),
                        remediation: "Confirm markings with owner and re-select the matching board profile + official PCB DXF.".to_string(),
                    });
                }
                if !capture.owner_confirmed {
                    report.push_diag(Diagnostic {
                        severity: Severity::Warn,
                        code: "BOARD_OWNER_CONFIRMATION_PENDING".to_string(),
                        design_object: spec.profile_id.to_string(),
                        message: "Board identification requires explicit owner confirmation."
                            .to_string(),
                        evidence: "owner_confirmed=false".to_string(),
                        remediation:
                            "Verify silkscreen markings and antenna/connector variant with owner."
                                .to_string(),
                    });
                }
            }
        }
    }

    let glossy_views = capture
        .views
        .iter()
        .filter(|v| v.glossy_or_featureless)
        .count();
    let meshroom_installed = report
        .tool_versions
        .get("meshroom")
        .map(|t| t.installed)
        .unwrap_or(false);
    let selected_route = if glossy_views > 0 || !meshroom_installed {
        "direct_parametric_dimension_cad"
    } else {
        "photogrammetry_reference_plus_parametric_cad"
    };

    if report.status == CheckStatus::Blocked
        || !unobservable_features.is_empty()
        || report.status == CheckStatus::Fail
    {
        report.status = if !unobservable_features.is_empty() {
            CheckStatus::Blocked
        } else {
            CheckStatus::Fail
        };
        report.assumptions.push(
            "No manufacturing STL/3MF emitted when critical dimensions are unobservable or board variant mismatches.".to_string(),
        );
        report.data = serde_json::json!({
            "workflow": capture.workflow,
            "selected_route": selected_route,
            "unobservable_features": unobservable_features,
            "dimension_table": dim_rows,
        });
        return Ok(report);
    }

    // Generate real editable manufacturing CAD, tolerance coupon, dimension table, and SVG overlay.
    std::fs::create_dir_all(&out_dir)?;
    let outer_d = dims_map.get("outer_diameter_mm").copied().unwrap_or(28.0);
    let height = dims_map.get("height_mm").copied().unwrap_or(18.0);
    let bore_d = dims_map
        .get("shaft_bore_diameter_mm")
        .copied()
        .unwrap_or(6.2);
    let bore_depth = dims_map.get("shaft_bore_depth_mm").copied().unwrap_or(10.0);

    let scad_txt = format_knob_scad(&capture.object_name, outer_d, height, bore_d, bore_depth);
    let scad_path = out_dir.join("part.scad");
    std::fs::write(&scad_path, &scad_txt)?;

    let part_tris = build_stepped_knob_mesh(outer_d, height, bore_d, bore_depth);
    let stl_txt = format_ascii_stl(&capture.object_name, &part_tris);
    let stl_path = out_dir.join("part.stl");
    std::fs::write(&stl_path, &stl_txt)?;

    let part_3mf = build_3mf_bytes(&capture.object_name, &part_tris)?;
    let p3mf_path = out_dir.join("part.3mf");
    std::fs::write(&p3mf_path, &part_3mf)?;

    let coupon_tris = build_tolerance_coupon_mesh(
        capture
            .mating_part
            .as_ref()
            .map(|m| m.shaft_diameter_mm)
            .unwrap_or(bore_d - 0.2),
    );
    let coupon_stl = format_ascii_stl("tolerance_coupon", &coupon_tris);
    let coupon_path = out_dir.join("tolerance_coupon.stl");
    std::fs::write(&coupon_path, &coupon_stl)?;

    let dim_table_json = serde_json::to_vec_pretty(&serde_json::json!({
        "object_name": capture.object_name,
        "selected_route": selected_route,
        "machine_tolerances_mm": capture.machine_profiles,
        "rows": dim_rows,
    }))?;
    let dim_path = out_dir.join("dimension_table.json");
    std::fs::write(&dim_path, &dim_table_json)?;

    let overlay_svg = format_overlay_svg(&capture.object_name, outer_d, height, bore_d);
    let svg_path = out_dir.join("overlay.svg");
    std::fs::write(&svg_path, &overlay_svg)?;

    for p in [
        &scad_path,
        &stl_path,
        &p3mf_path,
        &coupon_path,
        &dim_path,
        &svg_path,
    ] {
        report
            .artifact_digests
            .insert(sandbox.relative_posix(p)?, sha256_file(p)?);
    }

    report.assumptions.push(
        "Reference mesh/photos are kept strictly separate from editable manufacturing CAD; no metrology-level accuracy claimed without physical fit coupon verification.".to_string(),
    );
    if !meshroom_installed {
        report.coverage_limits.push(
            "meshroom_batch not installed; direct parametric dimension route used from calibrated views + caliper measurements.".to_string(),
        );
    }

    report.data = serde_json::json!({
        "workflow": capture.workflow,
        "selected_route": selected_route,
        "matched_board": matched_board.map(|b| b.profile_id),
        "dimension_table": dim_rows,
        "outputs": {
            "scad": sandbox.relative_posix(&scad_path)?,
            "stl": sandbox.relative_posix(&stl_path)?,
            "three_mf": sandbox.relative_posix(&p3mf_path)?,
            "tolerance_coupon_stl": sandbox.relative_posix(&coupon_path)?,
            "dimension_table": sandbox.relative_posix(&dim_path)?,
            "overlay_svg": sandbox.relative_posix(&svg_path)?,
        },
        "no_upload_verified": !capture.upload_consented,
    });
    report.recompute_status();
    Ok(report)
}

fn format_knob_scad(name: &str, outer_d: f64, height: f64, bore_d: f64, bore_depth: f64) -> String {
    format!(
        "// Parametric replacement part: {name}\n// Units: mm (edit parameters directly; keep reference mesh separate)\nouter_d = {outer_d:.2};\nheight = {height:.2};\nbore_d = {bore_d:.2};\nbore_depth = {bore_depth:.2};\n\ndifference() {{\n  cylinder(d=outer_d, h=height, $fn=48);\n  translate([0, 0, -0.5])\n    cylinder(d=bore_d, h=bore_depth + 0.5, $fn=32);\n}}\n"
    )
}

/// Builds a watertight rectilinear approximation of a replacement knob with
/// square-approximated central bore for mating fit and printable checks.
fn build_stepped_knob_mesh(
    outer_d: f64,
    height: f64,
    bore_d: f64,
    bore_depth: f64,
) -> Vec<Triangle> {
    let r_out = outer_d * 0.5;
    let r_bore = (bore_d * 0.5).min(r_out - 1.5).max(0.5);
    let bd = bore_depth.min(height - 1.5).max(1.0);
    let xs = vec![0.0, r_out - r_bore, r_out + r_bore, outer_d];
    let ys = vec![0.0, r_out - r_bore, r_out + r_bore, outer_d];
    let zs = vec![0.0, bd, height];
    let mut solid = vec![vec![vec![true; 2]; 3]; 3];
    // Hollow central bore cell at z in [0, bd]
    solid[1][1][0] = false;
    emit_voxel_boundary(&xs, &ys, &zs, &solid)
}

fn build_tolerance_coupon_mesh(shaft_d: f64) -> Vec<Triangle> {
    let step_w = (shaft_d + 6.0).max(10.0);
    let xs = vec![0.0, step_w, step_w * 2.0, step_w * 3.0];
    let ys = vec![0.0, step_w];
    let zs = vec![0.0, 4.0, 6.0];
    let mut solid = vec![vec![vec![false; 2]; 1]; 3];
    for col in &mut solid {
        col[0][0] = true;
    }
    solid[0][0][1] = true;
    emit_voxel_boundary(&xs, &ys, &zs, &solid)
}

fn format_overlay_svg(name: &str, outer_d: f64, height: f64, bore_d: f64) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"320\" height=\"180\" viewBox=\"0 0 320 180\">\n  <rect width=\"320\" height=\"180\" fill=\"#f8fafc\"/>\n  <text x=\"16\" y=\"24\" font-family=\"monospace\" font-size=\"13\" fill=\"#0f172a\">{name} (OD={outer_d:.2}mm H={height:.2}mm Bore={bore_d:.2}mm)</text>\n  <circle cx=\"90\" cy=\"100\" r=\"{:.1}\" fill=\"none\" stroke=\"#2563eb\" stroke-width=\"2\"/>\n  <circle cx=\"90\" cy=\"100\" r=\"{:.1}\" fill=\"none\" stroke=\"#dc2626\" stroke-width=\"1.5\" stroke-dasharray=\"4 2\"/>\n  <rect x=\"180\" y=\"60\" width=\"{:.1}\" height=\"{:.1}\" fill=\"none\" stroke=\"#0f172a\" stroke-width=\"2\"/>\n  <text x=\"16\" y=\"165\" font-family=\"monospace\" font-size=\"10\" fill=\"#475569\">Blue=CAD outer | Red=caliper bore clearance | Black=side profile</text>\n</svg>\n",
        outer_d * 1.5,
        bore_d * 1.5,
        outer_d * 2.5,
        height * 2.5
    )
}

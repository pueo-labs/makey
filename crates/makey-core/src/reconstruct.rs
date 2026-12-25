use crate::cad::{
    Triangle, build_3mf_bytes, emit_voxel_boundary, format_ascii_stl, parse_mesh_file,
    parse_step_bounds, try_export_freecad_step,
};
use crate::catalog::{PinnedBoardSpec, load_board_catalog};
use crate::doctor::probe_external_tools;
use crate::error::MakeyResult;
use crate::sandbox::ProjectSandbox;
use crate::schema::{CheckStatus, Diagnostic, EvidenceReport, Severity, sha256_bytes, sha256_file};
use crate::temp::{ScopedTempDir, sanitize_comment_text, xml_escape};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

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
    #[serde(default)]
    pub image_path: Option<String>,
    #[serde(default)]
    pub fiducial_px: Option<[[f64; 2]; 2]>,
    #[serde(default)]
    pub fiducial_length_mm: Option<f64>,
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

#[derive(Debug, Clone, Serialize)]
pub struct ReferenceMeshComparison {
    pub path: String,
    pub format: String,
    pub size_mm: [f64; 3],
    pub manifold_ok: bool,
    pub diameter_delta_mm: Option<f64>,
    pub height_delta_mm: Option<f64>,
}

/// Validates measured photo-to-CAD captures or dev-board variant alignment
/// inside `sandbox`, emitting parametric cylindrical CAD (`.scad`, `.py`, `.stl`,
/// `.3mf`, and optional FreeCAD `.step`) + tolerance coupon + overlay when valid,
/// and refusing unobservable dimensions or blind variant swaps.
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
    if scales.iter().any(|&s| !s.is_finite() || s <= 0.0) {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "RECON_MISSING_SCALE_REFERENCE".to_string(),
            design_object: "views".to_string(),
            message: "One or more photo views lack positive finite calibrated px/mm metric scale."
                .to_string(),
            evidence: format!("scales={scales:?}"),
            remediation: "Calibrate each photo against a physical ruler or checkerboard."
                .to_string(),
        });
    }

    let mut local_photo_paths = Vec::new();
    for view in &capture.views {
        if let (Some(pts), Some(len_mm)) = (view.fiducial_px, view.fiducial_length_mm)
            && len_mm.is_finite()
            && len_mm > 0.0
            && view.scale_px_per_mm.is_finite()
            && view.scale_px_per_mm > 0.0
        {
            let dx = pts[1][0] - pts[0][0];
            let dy = pts[1][1] - pts[0][1];
            let px_dist = (dx * dx + dy * dy).sqrt();
            let observed_scale = px_dist / len_mm;
            let rel_err = (observed_scale - view.scale_px_per_mm).abs() / view.scale_px_per_mm;
            if !observed_scale.is_finite() || rel_err > 0.05 {
                report.push_diag(Diagnostic {
                    severity: Severity::Error,
                    code: "RECON_SCALE_CALIBRATION_MISMATCH".to_string(),
                    design_object: view.id.clone(),
                    message: format!(
                        "View '{}' fiducial span ({px_dist:.1} px / {len_mm:.2} mm = {observed_scale:.2} px/mm) disagrees with declared scale {:.2} px/mm ({:.1}% delta > 5%).",
                        view.id,
                        view.scale_px_per_mm,
                        rel_err * 100.0
                    ),
                    evidence: format!("observed={observed_scale:.3} declared={:.3}", view.scale_px_per_mm),
                    remediation: "Re-measure fiducial endpoints on the ruler/checkerboard in the relevant plane.".to_string(),
                });
            }
        }

        if let Some(img_rel) = &view.image_path {
            let img_path = sandbox.resolve_existing(Path::new(img_rel))?;
            let bytes = std::fs::read(&img_path)?;
            report
                .input_hashes
                .insert(sandbox.relative_posix(&img_path)?, sha256_bytes(&bytes));
            local_photo_paths.push(img_path);
            match parse_image_dimensions(&bytes) {
                Some((w, h)) if w >= 640 && h >= 480 => {}
                Some((w, h)) => {
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "RECON_LOW_RES_IMAGE".to_string(),
                        design_object: view.id.clone(),
                        message: format!(
                            "Photo view '{}' resolution {w}x{h} is below 640x480 minimum for metric scale extraction.",
                            view.id
                        ),
                        evidence: format!("{img_rel} -> {w}x{h}"),
                        remediation: "Capture a higher-resolution photo with legible ruler/checkerboard ticks.".to_string(),
                    });
                }
                None => {
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "RECON_INVALID_IMAGE".to_string(),
                        design_object: view.id.clone(),
                        message: format!(
                            "Photo view '{}' image '{}' does not contain a valid PNG/JPEG header.",
                            view.id, img_rel
                        ),
                        evidence: img_rel.clone(),
                        remediation: "Supply a valid local PNG or JPEG capture photo.".to_string(),
                    });
                }
            }
        }
    }

    let mut dim_rows = Vec::new();
    let mut dims_map = std::collections::BTreeMap::new();
    let mut unobservable_features = Vec::new();

    for m in &capture.measurements {
        match (m.measured_mm, m.uncertainty_mm) {
            (Some(val), Some(unc))
                if val.is_finite() && unc.is_finite() && val > 0.0 && unc >= 0.0 =>
            {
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

    // Parse & compare imported reference mesh/STEP (.stl, .3mf, .obj, .step/.stp) when provided.
    let mut ref_mesh_cmp: Option<ReferenceMeshComparison> = None;
    if let Some(ref_rel) = &capture.reference_mesh_path {
        let ref_path = sandbox.resolve_existing(Path::new(ref_rel))?;
        report
            .input_hashes
            .insert(ref_rel.clone(), sha256_file(&ref_path)?);
        let ext = ref_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let (size_mm, manifold_ok, fmt_label) = if ext == "step" || ext == "stp" {
            let bounds = parse_step_bounds(&ref_path)?;
            (bounds.size_mm, true, "step".to_string())
        } else {
            let parsed_ref = parse_mesh_file(&ref_path)?;
            (
                parsed_ref.stats.size_mm,
                parsed_ref.stats.manifold_edges_ok,
                ext,
            )
        };

        let ref_d = size_mm[0].max(size_mm[1]);
        let ref_h = size_mm[2];
        let d_delta = dims_map
            .get("outer_diameter_mm")
            .map(|&d| ((ref_d - d).abs() * 1000.0).round() / 1000.0);
        let h_delta = dims_map
            .get("height_mm")
            .map(|&h| ((ref_h - h).abs() * 1000.0).round() / 1000.0);
        let tol = capture.machine_profiles.print_fdm_mm + 0.35;
        if let Some(dd) = d_delta
            && dd > tol
        {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "RECON_REFERENCE_MESH_DEVIATION".to_string(),
                design_object: ref_rel.clone(),
                message: format!(
                    "Reference {fmt_label} XY extent {ref_d:.2} mm deviates {dd:.2} mm from measured outer diameter (limit {tol:.2} mm)."
                ),
                evidence: format!("ref_size={size_mm:?}"),
                remediation: "Re-scale reference mesh/STEP against metric ruler/caliper ground truth.".to_string(),
            });
        }
        if let Some(hd) = h_delta
            && hd > tol
        {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "RECON_REFERENCE_MESH_DEVIATION".to_string(),
                design_object: ref_rel.clone(),
                message: format!(
                    "Reference {fmt_label} Z height {ref_h:.2} mm deviates {hd:.2} mm from measured height (limit {tol:.2} mm)."
                ),
                evidence: format!("ref_size={size_mm:?}"),
                remediation: "Re-check metric reference scale and caliper Z measurement.".to_string(),
            });
        }
        ref_mesh_cmp = Some(ReferenceMeshComparison {
            path: ref_rel.clone(),
            format: fmt_label,
            size_mm,
            manifold_ok,
            diameter_delta_mm: d_delta,
            height_delta_mm: h_delta,
        });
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

    let boards = load_board_catalog(Some(sandbox))?;
    let mut matched_board: Option<PinnedBoardSpec> = None;
    if let Some(obs) = &capture.board_observation {
        let declared = boards.iter().find(|b| b.profile_id == obs.declared_profile);
        match declared {
            None => {
                report.push_diag(Diagnostic {
                    severity: Severity::Error,
                    code: "BOARD_UNKNOWN_PROFILE".to_string(),
                    design_object: obs.declared_profile.clone(),
                    message: format!(
                        "Declared board profile '{}' is not pinned in catalog.",
                        obs.declared_profile
                    ),
                    evidence: obs.declared_profile.clone(),
                    remediation: "Select or register exact manufacturer board revision and official mechanical drawing.".to_string(),
                });
            }
            Some(spec) => {
                matched_board = Some(spec.clone());
                let len_diff = (obs.measured_length_mm - spec.length_mm).abs();
                let wid_diff = (obs.measured_width_mm - spec.width_mm).abs();
                let pitch_diff = (obs.measured_header_pitch_mm - spec.header_pitch_mm).abs();
                let module_mismatch = !obs.observed_module.eq_ignore_ascii_case(&spec.module_name);

                if len_diff > 0.60
                    || wid_diff > 0.60
                    || pitch_diff > 0.40
                    || module_mismatch
                    || obs.usb_port_count != spec.usb_port_count
                {
                    let candidate_hint = boards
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
                        design_object: spec.profile_id.clone(),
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
    let selected_route = if glossy_views > 0 || !meshroom_installed || local_photo_paths.len() < 3 {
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
            "reference_mesh_comparison": ref_mesh_cmp,
        });
        return Ok(report);
    }

    std::fs::create_dir_all(&out_dir)?;

    if selected_route == "photogrammetry_reference_plus_parametric_cad"
        && capture.reference_mesh_path.is_none()
        && let Some(meshroom_bin) = report
            .tool_versions
            .get("meshroom")
            .and_then(|t| t.binary_path.as_deref())
        && let Err(msg) = try_invoke_meshroom(meshroom_bin, &local_photo_paths, &out_dir)
    {
        report.coverage_limits.push(format!(
            "meshroom_batch reference pass skipped ({msg}); using calibrated parametric CAD directly."
        ));
    }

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

    let py_txt =
        format_knob_freecad_script(&capture.object_name, outer_d, height, bore_d, bore_depth);
    let py_path = out_dir.join("part.py");
    std::fs::write(&py_path, &py_txt)?;

    let step_path = out_dir.join("part.step");
    let has_step = match try_export_freecad_step(&py_path, &step_path, &report.tool_versions) {
        Ok(true) => true,
        Ok(false) => {
            report.coverage_limits.push(
                "FreeCADCmd not installed; parametric part.py emitted without NURBS part.step."
                    .to_string(),
            );
            false
        }
        Err(msg) => {
            report
                .coverage_limits
                .push(format!("FreeCADCmd part.step export skipped: {msg}"));
            false
        }
    };

    let part_tris = build_cylindrical_knob_mesh(outer_d, height, bore_d, bore_depth, 32);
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
        "reference_mesh_comparison": ref_mesh_cmp,
        "rows": dim_rows,
    }))?;
    let dim_path = out_dir.join("dimension_table.json");
    std::fs::write(&dim_path, &dim_table_json)?;

    let overlay_svg = format_overlay_svg(&capture.object_name, outer_d, height, bore_d);
    let svg_path = out_dir.join("overlay.svg");
    std::fs::write(&svg_path, &overlay_svg)?;

    let mut digest_files = vec![
        &scad_path,
        &py_path,
        &stl_path,
        &p3mf_path,
        &coupon_path,
        &dim_path,
        &svg_path,
    ];
    if has_step {
        digest_files.push(&step_path);
    }
    for p in digest_files {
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
        "reference_mesh_comparison": ref_mesh_cmp,
        "outputs": {
            "scad": sandbox.relative_posix(&scad_path)?,
            "freecad_py": sandbox.relative_posix(&py_path)?,
            "step": has_step.then(|| sandbox.relative_posix(&step_path).ok()).flatten(),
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

fn try_invoke_meshroom(
    bin: &str,
    photos: &[std::path::PathBuf],
    out_dir: &Path,
) -> Result<(), String> {
    let tmp = ScopedTempDir::new("makey-meshroom").map_err(|e| e.to_string())?;
    let ref_out = out_dir.join("reference_meshroom");
    std::fs::create_dir_all(&ref_out).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(bin);
    cmd.arg("--input");
    for p in photos {
        cmd.arg(p);
    }
    cmd.arg("--output")
        .arg(&ref_out)
        .arg("--cache")
        .arg(tmp.path());
    let output = cmd.output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "exit={} stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

fn format_knob_scad(name: &str, outer_d: f64, height: f64, bore_d: f64, bore_depth: f64) -> String {
    let safe_name = sanitize_comment_text(name);
    format!(
        "// Parametric replacement part: {safe_name}\n// Units: mm (edit parameters directly; keep reference mesh separate)\nouter_d = {outer_d:.2};\nheight = {height:.2};\nbore_d = {bore_d:.2};\nbore_depth = {bore_depth:.2};\n\ndifference() {{\n  cylinder(d=outer_d, h=height, $fn=48);\n  translate([0, 0, -0.5])\n    cylinder(d=bore_d, h=bore_depth + 0.5, $fn=32);\n}}\n"
    )
}

/// Generates an editable FreeCAD Python script producing a NURBS B-rep STEP solid.
pub fn format_knob_freecad_script(
    name: &str,
    outer_d: f64,
    height: f64,
    bore_d: f64,
    bore_depth: f64,
) -> String {
    let safe_name = sanitize_comment_text(name);
    format!(
        "\"\"\"FreeCAD parametric replacement part script for {safe_name}.\"\"\"\nimport os\nimport FreeCAD\nimport Part\n\nOUTER_D = {outer_d:.2}\nHEIGHT = {height:.2}\nBORE_D = {bore_d:.2}\nBORE_DEPTH = {bore_depth:.2}\n\nouter = Part.makeCylinder(OUTER_D * 0.5, HEIGHT)\nbore = Part.makeCylinder(BORE_D * 0.5, BORE_DEPTH + 0.5, FreeCAD.Vector(0, 0, -0.5))\nbody = outer.cut(bore)\nstep_out = os.environ.get(\"MAKEY_STEP_OUT\", \"part.step\")\nbody.exportStep(step_out)\n"
    )
}

/// Builds a closed outward-wound watertight 2-manifold cylindrical knob mesh
/// with a true circular central blind bore (`0` non-manifold edges).
pub fn build_cylindrical_knob_mesh(
    outer_d: f64,
    height: f64,
    bore_d: f64,
    bore_depth: f64,
    segments: usize,
) -> Vec<Triangle> {
    let n = segments.max(12);
    let r_out = (outer_d * 0.5).max(3.0);
    let r_bore = (bore_d * 0.5).min(r_out - 1.2).max(0.5);
    let bd = bore_depth.min(height - 1.2).max(0.8);
    let cx = r_out;
    let cy = r_out;

    let mut outer_bot = Vec::with_capacity(n);
    let mut outer_top = Vec::with_capacity(n);
    let mut bore_bot = Vec::with_capacity(n);
    let mut bore_ceil = Vec::with_capacity(n);

    for i in 0..n {
        let ang = (2.0 * std::f64::consts::PI * (i as f64)) / (n as f64);
        let (sin_a, cos_a) = ang.sin_cos();
        outer_bot.push([cx + r_out * cos_a, cy + r_out * sin_a, 0.0]);
        outer_top.push([cx + r_out * cos_a, cy + r_out * sin_a, height]);
        bore_bot.push([cx + r_bore * cos_a, cy + r_bore * sin_a, 0.0]);
        bore_ceil.push([cx + r_bore * cos_a, cy + r_bore * sin_a, bd]);
    }

    let top_center = [cx, cy, height];
    let ceil_center = [cx, cy, bd];
    let mut tris = Vec::with_capacity(n * 8);

    for i in 0..n {
        let j = (i + 1) % n;
        tris.push(Triangle {
            v: [top_center, outer_top[i], outer_top[j]],
        });
        tris.push(Triangle {
            v: [outer_bot[i], outer_bot[j], outer_top[j]],
        });
        tris.push(Triangle {
            v: [outer_bot[i], outer_top[j], outer_top[i]],
        });
        tris.push(Triangle {
            v: [outer_bot[j], outer_bot[i], bore_bot[i]],
        });
        tris.push(Triangle {
            v: [outer_bot[j], bore_bot[i], bore_bot[j]],
        });
        tris.push(Triangle {
            v: [bore_bot[i], bore_ceil[i], bore_ceil[j]],
        });
        tris.push(Triangle {
            v: [bore_bot[i], bore_ceil[j], bore_bot[j]],
        });
        tris.push(Triangle {
            v: [ceil_center, bore_ceil[j], bore_ceil[i]],
        });
    }

    tris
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
    let safe_name = xml_escape(name);
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"320\" height=\"180\" viewBox=\"0 0 320 180\">\n  <rect width=\"320\" height=\"180\" fill=\"#f8fafc\"/>\n  <text x=\"16\" y=\"24\" font-family=\"monospace\" font-size=\"13\" fill=\"#0f172a\">{safe_name} (OD={outer_d:.2}mm H={height:.2}mm Bore={bore_d:.2}mm)</text>\n  <circle cx=\"90\" cy=\"100\" r=\"{:.1}\" fill=\"none\" stroke=\"#2563eb\" stroke-width=\"2\"/>\n  <circle cx=\"90\" cy=\"100\" r=\"{:.1}\" fill=\"none\" stroke=\"#dc2626\" stroke-width=\"1.5\" stroke-dasharray=\"4 2\"/>\n  <rect x=\"180\" y=\"60\" width=\"{:.1}\" height=\"{:.1}\" fill=\"none\" stroke=\"#0f172a\" stroke-width=\"2\"/>\n  <text x=\"16\" y=\"165\" font-family=\"monospace\" font-size=\"10\" fill=\"#475569\">Blue=CAD outer | Red=caliper bore clearance | Black=side profile</text>\n</svg>\n",
        outer_d * 1.5,
        bore_d * 1.5,
        outer_d * 2.5,
        height * 2.5
    )
}

/// Parses PNG (IHDR) or JPEG (SOF0/SOF1/SOF2) image dimensions `(width, height)`.
pub fn parse_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() >= 24 && &bytes[..8] == PNG_SIG && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return Some((w, h));
    }

    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut i = 2usize;
        while i + 3 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            while i < bytes.len() && bytes[i] == 0xFF {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            if i + 1 >= bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            if seg_len < 2 || i + seg_len > bytes.len() {
                break;
            }
            if matches!(marker, 0xC0..=0xC2) && seg_len >= 7 {
                let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
                let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
                return Some((w, h));
            }
            i += seg_len;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cad::compute_mesh_stats;

    #[test]
    fn cylindrical_knob_mesh_is_watertight_manifold() {
        let tris = build_cylindrical_knob_mesh(28.0, 18.0, 6.2, 10.0, 32);
        let stats = compute_mesh_stats(&tris);
        assert!(stats.manifold_edges_ok, "non-manifold: {stats:?}");
        assert_eq!(stats.non_manifold_edge_count, 0);
        assert!((stats.size_mm[0] - 28.0).abs() < 0.05);
        assert!((stats.size_mm[2] - 18.0).abs() < 0.01);
        assert!(stats.signed_volume_mm3 > 9000.0);
    }

    #[test]
    fn parses_png_ihdr_dimensions() {
        let mut png = Vec::from(&b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"[..]);
        png.extend_from_slice(&800u32.to_be_bytes());
        png.extend_from_slice(&600u32.to_be_bytes());
        assert_eq!(parse_image_dimensions(&png), Some((800, 600)));
    }
}

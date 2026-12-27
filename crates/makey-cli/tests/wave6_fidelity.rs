use makey_core::bundle::{BundleManifest, format_vendor_boms, run_export};
use makey_core::cad::{
    build_3mf_bytes, compute_mesh_stats, format_ascii_stl, generate_enclosure_triangles,
};
use makey_core::catalog::run_catalog;
use makey_core::check::run_check;
use makey_core::estimate::run_estimate;
use makey_core::init::{ProjectTemplate, init_project};
use makey_core::reconstruct::{build_cylindrical_knob_mesh, run_reconstruct};
use makey_core::sandbox::ProjectSandbox;
use makey_core::schema::{CheckStatus, MechanicalSpec, ProjectManifest};
use makey_core::temp::ScopedTempDir;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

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
fn rotated_footprint_layer_vias_tjunction_zone_and_keepout_fidelity() {
    let tmp = ScopedTempDir::new("makey_wave6_eda").unwrap();
    let ws = tmp.path().join("ws");
    copy_dir_all(
        &repo_root().join("fixtures/fleet-lantern/custom-carrier"),
        &ws,
    );

    // Clear stale bundle manifest so we isolate EDA checks
    let _ = std::fs::remove_dir_all(ws.join("bundle"));
    let mpath = ws.join("makey.project.json");
    let mut manifest: ProjectManifest =
        serde_json::from_slice(&std::fs::read(&mpath).unwrap()).unwrap();
    manifest.exports = None;
    manifest.artifacts.bundle_dir = None;
    std::fs::write(&mpath, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();

    // 1) Rotate R1 by 90 deg around (16.5, 10.0) and adjust pad local offsets:
    // Pad 1 local (0, -1.5) -> rotated +90 deg in Y-down: (16.5 + 1.5, 10.0) = (18.0, 10.0)
    // Wait: dx = 0*cos(90) - (-1.5)*sin(90) = +1.5; dy = 0*sin(90) + (-1.5)*cos(90) = 0 -> (18.0, 10.0)
    // Actually keep Pad 1 at (15.0, 10.0) -> local (0, 1.5): dx = -(1.5)*1 = -1.5 => 15.0
    // Pad 2 at (18.0, 10.0) -> local (0, -1.5): dx = -(-1.5)*1 = +1.5 => 18.0
    // Plus put GND trace on B.Cu connected by vias and a B.Cu zone + T-junction!
    let rotated_pcb = r#"(kicad_pcb (version 20240108) (generator "makey-test")
  (net 0 "")
  (net 1 "VBUS_5V")
  (net 2 "GND")
  (net 3 "LED_DIN")
  (net 4 "LED_DIN_R")
  (net 5 "BTN_ACK")

  (footprint "Espressif:ESP32-C6-DevKitC-1" (layer "F.Cu") (at 5.0 5.0)
    (property "Reference" "U1")
    (pad "1" thru_hole rect (at 0.0 0.0) (size 1.6 1.6) (net 1 "VBUS_5V"))
    (pad "3" thru_hole circle (at 0.0 15.0) (size 1.6 1.6) (net 2 "GND"))
    (pad "10" thru_hole circle (at 0.0 5.0) (size 1.6 1.6) (net 3 "LED_DIN"))
    (pad "11" thru_hole circle (at 0.0 10.0) (size 1.6 1.6) (net 5 "BTN_ACK"))
  )

  (footprint "Capacitor_SMD:C_0805_2012Metric" (layer "F.Cu") (at 15.0 12.5)
    (property "Reference" "C1")
    (pad "1" smd roundrect (at 0.0 -7.5) (size 1.2 1.4) (net 1 "VBUS_5V"))
    (pad "2" smd roundrect (at 0.0 7.5) (size 1.2 1.4) (net 2 "GND"))
  )

  (footprint "Resistor_SMD:R_0805_2012Metric" (layer "F.Cu") (at 16.5 10.0 90)
    (property "Reference" "R1")
    (pad "1" smd roundrect (at 0.0 1.5) (size 1.2 1.4) (net 3 "LED_DIN"))
    (pad "2" smd roundrect (at 0.0 -1.5) (size 1.2 1.4) (net 4 "LED_DIN_R"))
  )

  (footprint "LED_SMD:LED_WS2812B_PLCC4_5.0x5.0mm_P3.2mm" (layer "F.Cu") (at 25.0 12.5)
    (property "Reference" "D1")
    (pad "1" smd roundrect (at 0.0 -7.5) (size 1.5 1.5) (net 1 "VBUS_5V"))
    (pad "3" smd roundrect (at 0.0 7.5) (size 1.5 1.5) (net 2 "GND"))
    (pad "4" smd roundrect (at 0.0 -2.5) (size 1.5 1.5) (net 4 "LED_DIN_R"))
  )

  (footprint "Button_Switch_SMD:SW_SPST_B3U-1000P" (layer "F.Cu") (at 35.0 17.5)
    (property "Reference" "SW1")
    (pad "1" smd roundrect (at 0.0 -2.5) (size 1.2 1.2) (net 5 "BTN_ACK"))
    (pad "2" smd roundrect (at 0.0 2.5) (size 1.2 1.2) (net 2 "GND"))
  )

  ; T-junction: single continuous VBUS_5V segment from (5,5) to (25,5) passing right through C1.1 at (15,5)
  (segment (start 5.0 5.0) (end 25.0 5.0) (width 0.5) (layer "F.Cu") (net 1))

  ; GND via stitching from F.Cu SMD pads into a B.Cu ground zone!
  (via (at 15.0 20.0) (layers "F.Cu" "B.Cu") (net 2))
  (via (at 25.0 20.0) (layers "F.Cu" "B.Cu") (net 2))
  (via (at 35.0 20.0) (layers "F.Cu" "B.Cu") (net 2))
  (zone (net 2) (layer "B.Cu")
    (filled_polygon (pts (xy 4.0 19.0) (xy 36.0 19.0) (xy 36.0 21.0) (xy 4.0 21.0)))
  )

  (segment (start 5.0 10.0) (end 15.0 10.0) (width 0.3) (layer "F.Cu") (net 3))
  (segment (start 18.0 10.0) (end 25.0 10.0) (width 0.3) (layer "F.Cu") (net 4))
  (segment (start 5.0 15.0) (end 35.0 15.0) (width 0.3) (layer "F.Cu") (net 5))
)"#;
    let pcb_path = ws.join("eda/fleet_lantern.kicad_pcb");
    std::fs::write(&pcb_path, rotated_pcb).unwrap();

    let sb = ProjectSandbox::new(&ws).unwrap();
    let ok_rep = run_check(&sb).unwrap();
    assert_eq!(ok_rep.status, CheckStatus::Pass, "{:?}", ok_rep.diagnostics);

    // 2) Removing vias breaks SMD F.Cu <-> B.Cu zone continuity!
    let no_vias = rotated_pcb
        .lines()
        .filter(|l| !l.trim_start().starts_with("(via "))
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&pcb_path, &no_vias).unwrap();
    let layer_fail = run_check(&sb).unwrap();
    assert_eq!(layer_fail.status, CheckStatus::Fail);
    assert!(
        layer_fail
            .diagnostics
            .iter()
            .any(|d| d.code == "EDA_OPEN_CONNECTION")
    );

    // 3) Segment crossing straight through RF antenna keepout [45, 2, 56, 23.4] with both endpoints outside!
    let crossing = format!(
        "{}\n  (segment (start 40.0 12.0) (end 60.0 12.0) (width 0.3) (layer \"F.Cu\") (net 1))\n)",
        rotated_pcb.trim_end().trim_end_matches(')')
    );
    std::fs::write(&pcb_path, crossing).unwrap();
    let ko_fail = run_check(&sb).unwrap();
    assert_eq!(ko_fail.status, CheckStatus::Fail);
    assert!(
        ko_fail
            .diagnostics
            .iter()
            .any(|d| d.code == "EDA_ANTENNA_KEEPOUT_COPPER")
    );
}

#[test]
fn top_face_mesh_obstruction_and_board_capability_guard() {
    let tmp = ScopedTempDir::new("makey_wave6_cad_cap").unwrap();
    let ws = tmp.path().join("ws");
    copy_dir_all(
        &repo_root().join("fixtures/benchmarks/tier2-desk-console"),
        &ws,
    );

    // 1) Replace enclosure STL/3MF with a solid-top mesh lacking the top_z_max OLED_WINDOW cutout!
    let mpath = ws.join("makey.project.json");
    let mut manifest: ProjectManifest =
        serde_json::from_slice(&std::fs::read(&mpath).unwrap()).unwrap();
    let mut no_top_cutout_spec: MechanicalSpec = manifest.mechanical.clone();
    no_top_cutout_spec
        .connector_cutouts
        .retain(|c| c.face != "top_z_max");
    no_top_cutout_spec.button_openings.clear();
    let tris = generate_enclosure_triangles(&no_top_cutout_spec);
    // A valid first mesh must not mask a blocked second one.
    let sb = ProjectSandbox::new(&ws).unwrap();
    assert_eq!(run_check(&sb).unwrap().status, CheckStatus::Pass);
    std::fs::write(
        ws.join("cad/enclosure.3mf"),
        build_3mf_bytes("obstructed", &tris).unwrap(),
    )
    .unwrap();
    let stale = run_check(&sb).unwrap();
    assert_eq!(stale.status, CheckStatus::Fail);
    for code in ["CAD_PORT_OBSTRUCTED", "CAD_BUTTON_OBSTRUCTED"] {
        let hits: Vec<_> = stale
            .diagnostics
            .iter()
            .filter(|d| d.code == code)
            .collect();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].evidence.contains("cad/enclosure.3mf"));
    }
    assert_eq!(
        run_export(&sb, Path::new("bundle")).unwrap().status,
        CheckStatus::Fail
    );

    std::fs::write(
        ws.join("cad/enclosure.stl"),
        format_ascii_stl("obstructed", &tris),
    )
    .unwrap();
    let rep = run_check(&sb).unwrap();
    assert_eq!(rep.status, CheckStatus::Fail);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "CAD_PORT_OBSTRUCTED" && d.design_object == "OLED_WINDOW"),
        "expected top_z_max ray-cast obstruction on OLED_WINDOW, got {:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "CAD_BUTTON_OBSTRUCTED" && d.design_object == "EC11_SHAFT"),
        "expected button ray-cast obstruction on EC11_SHAFT, got {:?}",
        rep.diagnostics
    );

    for code in ["CAD_PORT_OBSTRUCTED", "CAD_BUTTON_OBSTRUCTED"] {
        let paths: Vec<_> = rep
            .diagnostics
            .iter()
            .filter(|d| d.code == code)
            .map(|d| d.evidence.as_str())
            .collect();
        assert_eq!(paths.len(), 2);
        assert!(paths.iter().any(|p| p.contains("cad/enclosure.stl")));
        assert!(paths.iter().any(|p| p.contains("cad/enclosure.3mf")));
    }

    // 2) Verify C6 + usb_midi triggers BOARD_CAPABILITY_MISMATCH
    let ws2 = tmp.path().join("ws_c6");
    copy_dir_all(
        &repo_root().join("fixtures/fleet-lantern/baseline-no-pcb"),
        &ws2,
    );
    let m2 = ws2.join("makey.project.json");
    manifest = serde_json::from_slice(&std::fs::read(&m2).unwrap()).unwrap();
    manifest.firmware.usb_interface = "usb_midi_device".to_string();
    std::fs::write(&m2, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();

    let sb2 = ProjectSandbox::new(&ws2).unwrap();
    let rep2 = run_check(&sb2).unwrap();
    assert_eq!(rep2.status, CheckStatus::Fail);
    assert!(
        rep2.diagnostics
            .iter()
            .any(|d| d.code == "BOARD_CAPABILITY_MISMATCH")
    );
}

#[test]
fn vendor_csvs_are_exported_in_zip_and_tampered_bom_is_caught() {
    let tmp = ScopedTempDir::new("makey_wave6_bundle").unwrap();
    let ws = tmp.path().join("ws");
    copy_dir_all(
        &repo_root().join("fixtures/fleet-lantern/custom-carrier"),
        &ws,
    );

    let sb = ProjectSandbox::new(&ws).unwrap();
    let exp = run_export(&sb, Path::new("out")).unwrap();
    assert_eq!(exp.status, CheckStatus::Pass, "{:?}", exp.diagnostics);

    let bm_path = ws.join(exp.data["bundle_manifest_path"].as_str().unwrap());
    let bm: BundleManifest = serde_json::from_slice(&std::fs::read(&bm_path).unwrap()).unwrap();
    for expected_entry in [
        "fab/vendors/jlcpcb/bom.csv",
        "fab/vendors/jlcpcb/cpl.csv",
        "fab/vendors/pcbway/bom.csv",
        "fab/vendors/pcbway/cpl.csv",
    ] {
        assert!(
            bm.bundle_files.contains_key(expected_entry),
            "missing vendor bundle entry {expected_entry}"
        );
    }

    let manifest: ProjectManifest =
        serde_json::from_slice(&std::fs::read(ws.join("makey.project.json")).unwrap()).unwrap();
    let (jlc_bom, pw_bom) = format_vendor_boms(&manifest);
    assert!(jlc_bom.starts_with("Comment,Designator,Footprint,LCSC Part #"));
    assert!(pw_bom.starts_with("Designator,Quantity,Manufacturer,Part Number"));

    // Tamper BOM MPN and ensure strict CSV verification catches it
    let bom_p = ws.join("fab/bom.csv");
    let bom_orig = std::fs::read_to_string(&bom_p).unwrap();
    std::fs::write(&bom_p, bom_orig.replace("WS2812B-B/W", "FAKE-MPN-999")).unwrap();
    let chk = run_check(&sb).unwrap();
    assert_eq!(chk.status, CheckStatus::Fail);
    assert!(
        chk.diagnostics
            .iter()
            .any(|d| d.code == "BUNDLE_BOM_MISMATCH")
    );
}

#[test]
fn reconstruct_cylindrical_mesh_reference_deviation_and_lowres_image() {
    let tmp = ScopedTempDir::new("makey_wave9_recon").unwrap();
    let ws = tmp.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();

    // Matching cylindrical STL reference mesh (28mm x 18mm) + 800x600 PNG
    let tris = build_cylindrical_knob_mesh(28.0, 18.0, 6.2, 10.0, 24);
    let stats = compute_mesh_stats(&tris);
    assert!(stats.manifold_edges_ok);
    std::fs::write(ws.join("ref.stl"), format_ascii_stl("ref", &tris)).unwrap();

    let mut png_ok = Vec::from(&b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"[..]);
    png_ok.extend_from_slice(&800u32.to_be_bytes());
    png_ok.extend_from_slice(&600u32.to_be_bytes());
    std::fs::write(ws.join("top.png"), &png_ok).unwrap();

    let mut cap: serde_json::Value = serde_json::from_slice(
        &std::fs::read(repo_root().join("fixtures/reconstruct/desk-knob-valid/capture.json"))
            .unwrap(),
    )
    .unwrap();
    cap["reference_mesh_path"] = serde_json::json!("ref.stl");
    cap["views"][0]["image_path"] = serde_json::json!("top.png");
    std::fs::write(
        ws.join("capture.json"),
        serde_json::to_vec_pretty(&cap).unwrap(),
    )
    .unwrap();

    let sb = ProjectSandbox::new(&ws).unwrap();
    let ok = run_reconstruct(&sb, Path::new("capture.json"), Path::new("out")).unwrap();
    assert_eq!(ok.status, CheckStatus::Pass, "{:?}", ok.diagnostics);
    assert!(ok.data["reference_mesh_comparison"]["manifold_ok"] == true);

    // Mismatched reference mesh + low-res 320x240 PNG must fail
    let bad_tris = build_cylindrical_knob_mesh(35.0, 18.0, 6.2, 10.0, 24);
    std::fs::write(ws.join("ref.stl"), format_ascii_stl("bad", &bad_tris)).unwrap();
    let mut png_low = Vec::from(&b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"[..]);
    png_low.extend_from_slice(&320u32.to_be_bytes());
    png_low.extend_from_slice(&240u32.to_be_bytes());
    std::fs::write(ws.join("top.png"), &png_low).unwrap();

    let bad = run_reconstruct(&sb, Path::new("capture.json"), Path::new("out2")).unwrap();
    assert_eq!(bad.status, CheckStatus::Fail);
    assert!(
        bad.diagnostics
            .iter()
            .any(|d| d.code == "RECON_REFERENCE_MESH_DEVIATION")
    );
    assert!(
        bad.diagnostics
            .iter()
            .any(|d| d.code == "RECON_LOW_RES_IMAGE")
    );
}

#[test]
fn catalog_and_tier2_init_template_work() {
    let tmp = ScopedTempDir::new("makey_wave6_cat").unwrap();
    let ws = tmp.path().join("t2");
    init_project(&ws, ProjectTemplate::Tier2DeskConsole, "Desk Test").unwrap();
    let sb = ProjectSandbox::new(&ws).unwrap();
    let cat = run_catalog(&sb).unwrap();
    assert_eq!(cat.status, CheckStatus::Pass);
    assert!(cat.data["board_count"].as_u64().unwrap() >= 5);

    let chk = run_check(&sb).unwrap();
    assert_eq!(chk.status, CheckStatus::Pass, "{:?}", chk.diagnostics);
}

fn write_box_obj(path: &Path, w: f64, d: f64, h: f64) {
    let obj = format!(
        "\
# Closed box {w}x{d}x{h} mm
v 0.0 0.0 0.0
v {w} 0.0 0.0
v {w} {d} 0.0
v 0.0 {d} 0.0
v 0.0 0.0 {h}
v {w} 0.0 {h}
v {w} {d} {h}
v 0.0 {d} {h}
f 1 3 2
f 1 4 3
f 5 6 7
f 5 7 8
f 1 2 6
f 1 6 5
f 2 3 7
f 2 7 6
f 3 4 8
f 3 8 7
f 4 1 5
f 4 5 8
"
    );
    std::fs::write(path, obj).unwrap();
}

#[test]
fn reconstruct_obj_step_fiducial_calibration_and_part_py() {
    let tmp = ScopedTempDir::new("makey_v030_recon").unwrap();
    let ws = tmp.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();

    // 1) Matching Wavefront OBJ reference mesh + matching fiducial_px calibration -> Pass + part.py
    write_box_obj(&ws.join("ref.obj"), 28.0, 28.0, 18.0);
    let mut cap: serde_json::Value = serde_json::from_slice(
        &std::fs::read(repo_root().join("fixtures/reconstruct/desk-knob-valid/capture.json"))
            .unwrap(),
    )
    .unwrap();
    cap["reference_mesh_path"] = serde_json::json!("ref.obj");
    cap["views"][0]["fiducial_px"] = serde_json::json!([[0.0, 0.0], [124.0, 0.0]]);
    cap["views"][0]["fiducial_length_mm"] = serde_json::json!(10.0);
    std::fs::write(
        ws.join("capture.json"),
        serde_json::to_vec_pretty(&cap).unwrap(),
    )
    .unwrap();

    let sb = ProjectSandbox::new(&ws).unwrap();
    let obj_ok = run_reconstruct(&sb, Path::new("capture.json"), Path::new("out_obj")).unwrap();
    assert_eq!(obj_ok.status, CheckStatus::Pass, "{:?}", obj_ok.diagnostics);
    assert_eq!(obj_ok.data["reference_mesh_comparison"]["format"], "obj");
    assert_eq!(
        obj_ok.data["reference_mesh_comparison"]["manifold_ok"],
        true
    );
    assert_eq!(obj_ok.data["outputs"]["freecad_py"], "out_obj/part.py");
    let py_txt = std::fs::read_to_string(ws.join("out_obj/part.py")).unwrap();
    assert!(
        py_txt.contains("body.exportStep"),
        "expected FreeCAD body.exportStep call in part.py, got:\n{py_txt}"
    );

    // 2) Mismatched OBJ + mismatched fiducial scale -> both diagnostics fire
    write_box_obj(&ws.join("ref.obj"), 36.0, 36.0, 18.0);
    cap["views"][0]["fiducial_length_mm"] = serde_json::json!(20.0);
    std::fs::write(
        ws.join("capture.json"),
        serde_json::to_vec_pretty(&cap).unwrap(),
    )
    .unwrap();
    let obj_bad = run_reconstruct(&sb, Path::new("capture.json"), Path::new("out_bad")).unwrap();
    assert_eq!(obj_bad.status, CheckStatus::Fail);
    assert!(
        obj_bad
            .diagnostics
            .iter()
            .any(|d| d.code == "RECON_REFERENCE_MESH_DEVIATION")
    );
    assert!(
        obj_bad
            .diagnostics
            .iter()
            .any(|d| d.code == "RECON_SCALE_CALIBRATION_MISMATCH")
    );

    // 3) Matching & mismatched ISO-10303-21 STEP reference models
    cap["views"][0]["fiducial_length_mm"] = serde_json::json!(10.0);
    cap["reference_mesh_path"] = serde_json::json!("ref.step");
    std::fs::write(
        ws.join("capture.json"),
        serde_json::to_vec_pretty(&cap).unwrap(),
    )
    .unwrap();
    std::fs::write(
        ws.join("ref.step"),
        "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n#1=CARTESIAN_POINT('',(0.0,0.0,0.0));\n#2=CARTESIAN_POINT('',(28.0,28.0,18.0));\nENDSEC;\nEND-ISO-10303-21;\n",
    )
    .unwrap();
    let step_ok = run_reconstruct(&sb, Path::new("capture.json"), Path::new("out_step")).unwrap();
    assert_eq!(
        step_ok.status,
        CheckStatus::Pass,
        "{:?}",
        step_ok.diagnostics
    );
    assert_eq!(step_ok.data["reference_mesh_comparison"]["format"], "step");

    std::fs::write(
        ws.join("ref.step"),
        "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n#1=CARTESIAN_POINT('',(0.0,0.0,0.0));\n#2=CARTESIAN_POINT('',(40.0,40.0,18.0));\nENDSEC;\nEND-ISO-10303-21;\n",
    )
    .unwrap();
    let step_bad =
        run_reconstruct(&sb, Path::new("capture.json"), Path::new("out_step_bad")).unwrap();
    assert_eq!(step_bad.status, CheckStatus::Fail);
    assert!(
        step_bad
            .diagnostics
            .iter()
            .any(|d| d.code == "RECON_REFERENCE_MESH_DEVIATION")
    );
}

#[test]
fn estimate_emits_dated_parts_availability_matrix() {
    let tmp = ScopedTempDir::new("makey_v030_est").unwrap();
    let ws = tmp.path().join("ws");
    copy_dir_all(
        &repo_root().join("fixtures/fleet-lantern/custom-carrier"),
        &ws,
    );

    let mpath = ws.join("makey.project.json");
    let mut manifest: ProjectManifest =
        serde_json::from_slice(&std::fs::read(&mpath).unwrap()).unwrap();
    manifest.parts[0].distributor = Some("DigiKey".to_string());
    manifest.parts[0].availability_status = Some("in_stock_snapshot".to_string());
    manifest.parts[0].availability_checked_date = Some("2026-12-25".to_string());
    std::fs::write(&mpath, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();

    let sb = ProjectSandbox::new(&ws).unwrap();
    let est = run_estimate(&sb, 5).unwrap();
    assert_eq!(est.status, CheckStatus::Pass, "{:?}", est.diagnostics);
    assert_eq!(est.data["price_date"], "2026-12-25");
    let avail = est.data["parts_availability"]
        .as_array()
        .expect("parts_availability array");
    assert_eq!(avail.len(), manifest.parts.len());
    assert_eq!(avail[0]["distributor"], "DigiKey");
    assert_eq!(avail[0]["availability_status"], "in_stock_snapshot");
    assert_eq!(avail[0]["availability_checked_date"], "2026-12-25");
    assert!(
        avail
            .iter()
            .skip(1)
            .all(|row| row["availability_checked_date"].as_str().is_some())
    );
}

#[test]
fn unusable_shells_and_unsupported_faces_stop_before_writing_cad() {
    let tmp = ScopedTempDir::new("makey_invalid_enclosure").unwrap();
    let ws = tmp.path().join("candidate");
    copy_dir_all(
        &repo_root().join("fixtures/benchmarks/tier2-desk-console"),
        &ws,
    );
    let sandbox = ProjectSandbox::new(&ws).unwrap();
    let path = ws.join("makey.project.json");
    let original: ProjectManifest = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let snapshot = || {
        [
            "enclosure.scad",
            "enclosure.py",
            "enclosure.stl",
            "enclosure.3mf",
        ]
        .map(|file| std::fs::read(ws.join("cad").join(file)).unwrap())
    };
    let before = snapshot();

    let mut thick = original.clone();
    thick.mechanical.wall_thickness_mm = 20.0;
    let mut face = original.clone();
    face.mechanical.connector_cutouts[0].face = "unknown".to_string();
    let mut plug = original.clone();
    plug.mechanical.connector_cutouts[0].required_plug_clearance_mm[0] = 0.0;
    let mut button = original.clone();
    button.mechanical.button_openings[0].diameter_mm = -1.0;
    for (code, manifest) in [
        ("CAD_INVALID_DIMENSION", thick),
        ("CAD_INVALID_DIMENSION", plug),
        ("CAD_INVALID_DIMENSION", button),
        ("CAD_UNSUPPORTED_FACE", face),
    ] {
        std::fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        let report = run_check(&sandbox).unwrap();
        assert_eq!(report.status, CheckStatus::Fail);
        assert_eq!(
            report.diagnostics.iter().filter(|d| d.code == code).count(),
            1
        );
        assert!(generate_enclosure_triangles(&manifest.mechanical).is_empty());
        assert!(makey_core::cad::sync_enclosure_report(&sandbox).is_err());
        assert_eq!(snapshot(), before);
    }

    // Manifest-only candidates still get the geometry check without mesh evidence.
    let mut manifest = original;
    manifest.artifacts.enclosure_stl = None;
    manifest.artifacts.enclosure_3mf = None;
    manifest.mechanical.connector_cutouts[0].cutout_size_mm = [0.5, 0.5];
    std::fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let report = run_check(&sandbox).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == "CAD_PORT_OBSTRUCTED")
    );
}

#[test]
fn shifted_openings_fail_even_when_all_sample_rays_are_clear() {
    let tmp = ScopedTempDir::new("shifted_openings").unwrap();
    let ws = tmp.path().join("ws");
    copy_dir_all(
        &repo_root().join("fixtures/benchmarks/tier2-desk-console"),
        &ws,
    );
    let sb = ProjectSandbox::new(&ws).unwrap();
    let manifest: ProjectManifest =
        serde_json::from_slice(&std::fs::read(ws.join("makey.project.json")).unwrap()).unwrap();
    let mut shifted = manifest.mechanical;
    // Shift only the exported openings. The OLED edge intrudes by 0.2 mm.
    let window = shifted
        .connector_cutouts
        .iter_mut()
        .find(|c| c.name == "OLED_WINDOW")
        .unwrap();
    window.cutout_center_mm[0] += 1.2;
    shifted.button_openings[0].center_mm[0] += 0.5;
    let tris = generate_enclosure_triangles(&shifted);
    std::fs::write(
        ws.join("cad/enclosure.3mf"),
        build_3mf_bytes("shifted", &tris).unwrap(),
    )
    .unwrap();
    let report = run_check(&sb).unwrap();
    let hits: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d.code.as_str(),
                "CAD_PORT_OBSTRUCTED" | "CAD_BUTTON_OBSTRUCTED"
            )
        })
        .collect();
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(
        hits.iter()
            .all(|d| d.evidence.contains("cad/enclosure.3mf"))
    );
    for name in ["OLED_WINDOW", "EC11_SHAFT"] {
        assert!(hits.iter().any(|d| d.design_object == name));
    }
}

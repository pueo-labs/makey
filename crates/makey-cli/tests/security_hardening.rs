use makey_core::bundle::run_export;
use makey_core::cad::{
    build_3mf_bytes, format_ascii_stl, format_freecad_script, format_openscad_enclosure,
    parse_stl_bytes,
};
use makey_core::check::run_check;
use makey_core::ledger::{apply_patch, preview_diff};
use makey_core::mcp::serve_stdio;
use makey_core::sandbox::ProjectSandbox;
use makey_core::schema::{CheckStatus, MechanicalSpec, ProjectManifest};
use makey_core::sexpr::parse_sexpr_document;
use makey_core::temp::ScopedTempDir;
use serde_json::{Value, json};
use std::io::Cursor;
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
fn rejects_project_id_path_traversal_in_export_diff_and_apply() {
    let tmp = ScopedTempDir::new("makey_sec_projid").unwrap();
    let ws = tmp.path().join("ws");
    copy_dir_all(
        &repo_root().join("fixtures/fleet-lantern/custom-carrier"),
        &ws,
    );
    let sb = ProjectSandbox::new(&ws).unwrap();

    // Diff & apply refuse unsafe project_id patch
    let bad_patch = json!({ "project_id": "../../outside" });
    let err_diff = preview_diff(&sb, &bad_patch).unwrap_err();
    assert_eq!(err_diff.code(), "INVALID_INPUT");

    let err_apply = apply_patch(&sb, 1, &bad_patch).unwrap_err();
    assert_eq!(err_apply.code(), "INVALID_INPUT");

    // Direct manifest edit with traversal project_id is also blocked on export
    let mpath = ws.join("makey.project.json");
    let mut manifest: ProjectManifest =
        serde_json::from_slice(&std::fs::read(&mpath).unwrap()).unwrap();
    manifest.project_id = "../../pwn".to_string();
    std::fs::write(&mpath, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();

    let err_exp = run_export(&sb, Path::new("bundle")).unwrap_err();
    assert_eq!(err_exp.code(), "INVALID_INPUT");
}

#[test]
fn rejects_gerber_dir_traversal_and_symlink_escape() {
    let tmp = ScopedTempDir::new("makey_sec_gerber").unwrap();
    let ws = tmp.path().join("ws");
    copy_dir_all(
        &repo_root().join("fixtures/fleet-lantern/custom-carrier"),
        &ws,
    );

    let mpath = ws.join("makey.project.json");
    let mut manifest: ProjectManifest =
        serde_json::from_slice(&std::fs::read(&mpath).unwrap()).unwrap();
    manifest.artifacts.gerber_dir = Some("../outside_gerbers".to_string());
    std::fs::write(&mpath, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
    let outside = tmp.path().join("outside_gerbers");
    std::fs::create_dir_all(&outside).unwrap();

    let sb = ProjectSandbox::new(&ws).unwrap();
    let err = run_check(&sb).unwrap_err();
    assert_eq!(err.code(), "SCOPE_VIOLATION");

    #[cfg(unix)]
    {
        let ws2 = tmp.path().join("ws_sym");
        copy_dir_all(
            &repo_root().join("fixtures/fleet-lantern/custom-carrier"),
            &ws2,
        );
        let secret = tmp.path().join("secret.gtl");
        std::fs::write(&secret, "SECRET").unwrap();
        std::os::unix::fs::symlink(&secret, ws2.join("fab/gerbers/escape.gtl")).unwrap();
        let sb2 = ProjectSandbox::new(&ws2).unwrap();
        let err_sym = run_check(&sb2).unwrap_err();
        assert_eq!(err_sym.code(), "SCOPE_VIOLATION");
    }
}

#[test]
fn rejects_deeply_nested_sexpr_and_oversized_binary_stl() {
    let deep = format!("{}{}", "(".repeat(400), ")".repeat(400));
    let err = parse_sexpr_document(&deep).unwrap_err();
    assert_eq!(err.code(), "PARSE_ERROR");

    let mut fake_stl = vec![0u8; 84];
    fake_stl[80..84].copy_from_slice(&u32::MAX.to_le_bytes());
    let stl_err = parse_stl_bytes(&fake_stl).unwrap_err();
    assert_eq!(stl_err.code(), "PARSE_ERROR");
}

#[test]
fn sanitizes_generated_cad_scripts_stl_and_3mf_against_injection() {
    let spec = MechanicalSpec {
        board_bbox_mm: [50.0, 25.0, 12.0],
        enclosure_outer_mm: [62.0, 36.0, 26.0],
        wall_thickness_mm: 2.4,
        clearance_margin_mm: 0.4,
        connector_cutouts: vec![],
        button_openings: vec![],
        mounting_bosses: vec![],
        antenna_keepout: None,
        print_tolerance_mm: 0.25,
        cnc_tolerance_mm: 0.05,
    };
    let hostile = "Box\n\"\"\"\nimport os; os.system('id')\n\"\"\"<tag>&'";

    let py = format_freecad_script(hostile, &spec);
    let first_line = py.lines().next().unwrap();
    assert!(first_line.starts_with("\"\"\"FreeCAD parametric enclosure script for "));
    assert!(first_line.ends_with(".\"\"\""));
    let inner_docstring = &first_line[3..first_line.len() - 3];
    assert!(!inner_docstring.contains('"'));
    assert!(py.lines().skip(1).all(|l| !l.contains("os.system")));

    let scad = format_openscad_enclosure(hostile, &spec);
    let scad_first = scad.lines().next().unwrap();
    assert!(scad_first.starts_with("// Parametric enclosure for "));
    assert!(scad.lines().skip(1).all(|l| !l.contains("os.system")));

    let stl = format_ascii_stl(hostile, &[]);
    let stl_first = stl.lines().next().unwrap();
    assert!(stl_first.starts_with("solid "));
    assert!(!stl.contains('\''));
    assert!(!stl.contains('"'));

    let bytes_3mf = build_3mf_bytes(hostile, &[]).unwrap();
    assert!(!bytes_3mf.is_empty());
}

#[test]
fn rejects_negative_and_zero_numeric_bypass_in_eda_and_cad() {
    let tmp = ScopedTempDir::new("makey_sec_bounds").unwrap();
    let ws = tmp.path().join("ws");
    copy_dir_all(
        &repo_root().join("fixtures/fleet-lantern/baseline-no-pcb"),
        &ws,
    );

    let mpath = ws.join("makey.project.json");
    let mut manifest: ProjectManifest =
        serde_json::from_slice(&std::fs::read(&mpath).unwrap()).unwrap();
    manifest.parts[0].max_current_ma = -500.0;
    manifest.parts[0].unit_cost_usd = -10.0;
    manifest.mechanical.wall_thickness_mm = -1.0;
    std::fs::write(&mpath, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();

    let sb = ProjectSandbox::new(&ws).unwrap();
    let rep = run_check(&sb).unwrap();
    assert_eq!(rep.status, CheckStatus::Fail);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "EDA_INVALID_NUMERIC_BOUND")
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "CAD_INVALID_DIMENSION")
    );
}

#[test]
fn mcp_rejects_oversized_line_and_invalid_tool_numeric_bounds() {
    let tmp = ScopedTempDir::new("makey_sec_mcp").unwrap();
    let ws = tmp.path().join("ws");
    copy_dir_all(
        &repo_root().join("fixtures/fleet-lantern/baseline-no-pcb"),
        &ws,
    );
    let sb = ProjectSandbox::new(&ws).unwrap();

    // 4.5 MiB line followed by valid ping
    let huge = "a".repeat(4 * 1024 * 1024 + 512);
    let input = format!(
        "{huge}\n{}\n{}\n{}\n",
        json!({"jsonrpc":"2.0","id":1,"method":"ping","params":{}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"makey_preview","arguments":{"layer_height_mm":-0.5}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"makey_estimate","arguments":{"quantity":0}}})
    );
    let mut out = Vec::new();
    serve_stdio(&sb, Cursor::new(input.into_bytes()), &mut out).unwrap();

    let out_str = String::from_utf8(out).unwrap();
    let lines: Vec<Value> = out_str
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["error"]["code"], -32600);
    assert_eq!(lines[1]["id"], 1);
    assert!(lines[1]["result"].is_object());
    assert_eq!(lines[2]["result"]["isError"], true);
    assert_eq!(
        lines[2]["result"]["structuredContent"]["code"],
        "INVALID_INPUT"
    );
    assert_eq!(lines[3]["result"]["isError"], true);
    assert_eq!(
        lines[3]["result"]["structuredContent"]["code"],
        "INVALID_INPUT"
    );
}

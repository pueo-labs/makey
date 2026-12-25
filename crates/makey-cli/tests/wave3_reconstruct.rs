use makey_core::cad::parse_mesh_file;
use makey_core::reconstruct::run_reconstruct;
use makey_core::sandbox::ProjectSandbox;
use makey_core::schema::CheckStatus;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn valid_knob_reconstruction_emits_watertight_cad_coupon_table_and_overlay() {
    let fixture = repo_root().join("fixtures/reconstruct/desk-knob-valid");
    let ws = std::env::temp_dir().join("makey_recon_knob_valid");
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::copy(fixture.join("capture.json"), ws.join("capture.json")).unwrap();

    let sb = ProjectSandbox::new(&ws).unwrap();
    let rep = run_reconstruct(&sb, Path::new("capture.json"), Path::new("out")).unwrap();
    assert_eq!(rep.status, CheckStatus::Pass, "{:?}", rep.diagnostics);

    let stl = parse_mesh_file(&ws.join("out/part.stl")).unwrap();
    assert!(stl.stats.manifold_edges_ok);
    assert!(ws.join("out/part.3mf").exists());
    assert!(ws.join("out/part.scad").exists());
    assert!(ws.join("out/tolerance_coupon.stl").exists());
    assert!(ws.join("out/dimension_table.json").exists());
    assert!(ws.join("out/overlay.svg").exists());

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn unobservable_dimension_is_rejected_without_hallucinating_cad() {
    let fixture = repo_root().join("fixtures/reconstruct/desk-knob-unobservable");
    let ws = std::env::temp_dir().join("makey_recon_unobs");
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::copy(fixture.join("capture.json"), ws.join("capture.json")).unwrap();

    let sb = ProjectSandbox::new(&ws).unwrap();
    let rep = run_reconstruct(&sb, Path::new("capture.json"), Path::new("out")).unwrap();
    assert_eq!(rep.status, CheckStatus::Blocked);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.code == "RECON_UNOBSERVABLE_DIMENSION")
    );
    assert!(!ws.join("out/part.stl").exists());

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn board_catalog_passes_devkitc1_and_catches_blind_variant_swap() {
    let root = repo_root();
    let ws_ok = std::env::temp_dir().join("makey_recon_board_ok");
    let _ = std::fs::remove_dir_all(&ws_ok);
    std::fs::create_dir_all(&ws_ok).unwrap();
    std::fs::copy(
        root.join("fixtures/reconstruct/esp32c6-valid-devkitc1/capture.json"),
        ws_ok.join("capture.json"),
    )
    .unwrap();
    let sb_ok = ProjectSandbox::new(&ws_ok).unwrap();
    let rep_ok = run_reconstruct(&sb_ok, Path::new("capture.json"), Path::new("out")).unwrap();
    assert_eq!(rep_ok.status, CheckStatus::Pass, "{:?}", rep_ok.diagnostics);
    let _ = std::fs::remove_dir_all(&ws_ok);

    let ws_swap = std::env::temp_dir().join("makey_recon_board_swap");
    let _ = std::fs::remove_dir_all(&ws_swap);
    std::fs::create_dir_all(&ws_swap).unwrap();
    std::fs::copy(
        root.join("fixtures/reconstruct/esp32c6-blind-variant-swap/capture.json"),
        ws_swap.join("capture.json"),
    )
    .unwrap();
    let sb_swap = ProjectSandbox::new(&ws_swap).unwrap();
    let rep_swap = run_reconstruct(&sb_swap, Path::new("capture.json"), Path::new("out")).unwrap();
    assert_eq!(rep_swap.status, CheckStatus::Fail);
    assert!(
        rep_swap
            .diagnostics
            .iter()
            .any(|d| d.code == "BOARD_VARIANT_MISMATCH")
    );
    let _ = std::fs::remove_dir_all(&ws_swap);
}

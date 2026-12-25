use makey_core::bundle::run_export;
use makey_core::check::run_check;
use makey_core::estimate::run_estimate;
use makey_core::plan::run_plan;
use makey_core::sandbox::ProjectSandbox;
use makey_core::schema::{CheckStatus, sha256_file};
use makey_core::slicer::run_preview;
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
fn positive_fleet_lantern_fixtures_pass_all_checks() {
    let root = repo_root();
    for rel in [
        "fixtures/fleet-lantern/baseline-no-pcb",
        "fixtures/fleet-lantern/custom-carrier",
    ] {
        let sb = ProjectSandbox::new(&root.join(rel)).unwrap();
        let plan = run_plan(&sb).unwrap();
        assert_eq!(plan.status, CheckStatus::Pass, "plan failed for {rel}");

        let check = run_check(&sb).unwrap();
        assert_eq!(
            check.status,
            CheckStatus::Pass,
            "check failed for {rel}: {:?}",
            check.diagnostics
        );

        let est = run_estimate(&sb, 5).unwrap();
        assert_eq!(est.status, CheckStatus::Pass);
        assert_eq!(est.data["is_live_quote"], false);

        let preview = run_preview(&sb, "Bambu Lab A1 mini", "Bambu PLA Matte", 0.20).unwrap();
        assert_eq!(preview.status, CheckStatus::Pass);
        assert_eq!(preview.data["print_dispatched"], false);
        assert!(preview.data["estimated_filament_grams"].as_f64().unwrap() > 5.0);
    }
}

#[test]
fn negative_fleet_lantern_controls_catch_injected_faults() {
    let root = repo_root();
    let cases = [
        (
            "fixtures/fleet-lantern/negatives/open-connection",
            "EDA_OPEN_CONNECTION",
        ),
        (
            "fixtures/fleet-lantern/negatives/footprint-mismatch",
            "EDA_FOOTPRINT_MISMATCH",
        ),
        (
            "fixtures/fleet-lantern/negatives/obstructed-port",
            "CAD_PORT_OBSTRUCTED",
        ),
        (
            "fixtures/fleet-lantern/negatives/stale-export",
            "BUNDLE_STALE_EXPORT",
        ),
    ];

    for (rel, expected_code) in cases {
        let sb = ProjectSandbox::new(&root.join(rel)).unwrap();
        let report = run_check(&sb).unwrap();
        assert_eq!(
            report.status,
            CheckStatus::Fail,
            "expected Fail for negative fixture {rel}"
        );
        assert!(
            report.diagnostics.iter().any(|d| d.code == expected_code),
            "expected diagnostic {expected_code} for {rel}, got {:?}",
            report.diagnostics
        );
    }
}

#[test]
fn deterministic_export_matches_sha256_across_fresh_workspaces() {
    let src = repo_root().join("fixtures/fleet-lantern/custom-carrier");
    let ws1 = std::env::temp_dir().join("makey_det_test_1");
    let ws2 = std::env::temp_dir().join("makey_det_test_2");
    let _ = std::fs::remove_dir_all(&ws1);
    let _ = std::fs::remove_dir_all(&ws2);
    copy_dir_all(&src, &ws1);
    copy_dir_all(&src, &ws2);

    let sb1 = ProjectSandbox::new(&ws1).unwrap();
    let sb2 = ProjectSandbox::new(&ws2).unwrap();
    let r1 = run_export(&sb1, Path::new("out_1")).unwrap();
    let r2 = run_export(&sb2, Path::new("out_2")).unwrap();

    assert_eq!(r1.status, CheckStatus::Pass);
    assert_eq!(r2.status, CheckStatus::Pass);
    let z1 = r1.data["zip_sha256"].as_str().unwrap();
    let z2 = r2.data["zip_sha256"].as_str().unwrap();
    assert_eq!(
        z1, z2,
        "ZIP SHA-256 digests must be identical across workspaces"
    );

    let zip_path1 = ws1.join(r1.data["zip_path"].as_str().unwrap());
    let zip_path2 = ws2.join(r2.data["zip_path"].as_str().unwrap());
    assert_eq!(
        sha256_file(&zip_path1).unwrap(),
        sha256_file(&zip_path2).unwrap()
    );

    let _ = std::fs::remove_dir_all(&ws1);
    let _ = std::fs::remove_dir_all(&ws2);
}

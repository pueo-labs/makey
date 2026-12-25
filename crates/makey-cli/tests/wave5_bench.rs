use makey_core::bench::run_benchmark_suite;
use makey_core::sandbox::ProjectSandbox;
use makey_core::schema::CheckStatus;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn frozen_two_tier_benchmark_passes_all_gates_at_zero_cost() {
    let sb = ProjectSandbox::new(&repo_root()).unwrap();
    let report = run_benchmark_suite(
        &sb,
        "makey-deterministic-cli",
        "human-authored-deterministic-baseline",
        None,
    )
    .unwrap();
    assert_eq!(report.status, CheckStatus::Pass, "{:?}", report.diagnostics);
    assert_eq!(report.data["inference_cost_usd"], 0.0);
    assert_eq!(report.data["positive_pass_rate"], "5/5");
    assert_eq!(report.data["defect_catch_rate"], "8/8");
    assert_eq!(report.data["passed_gates"], 13);
    assert_eq!(report.data["total_gates"], 13);
}

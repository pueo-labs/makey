use makey_core::cad::{Triangle, generate_enclosure_triangles};
use makey_core::inspect_card::{
    DimensionProvenance, PanelRect, project_mesh_isometric, render_exploded_schematic_svg,
    xml_escape,
};
use makey_core::reconstruct::build_cylindrical_knob_mesh;
use makey_core::schema::ProjectManifest;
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
fn isometric_projector_fits_panel_is_deterministic_and_culls_backfaces() {
    let tris = build_cylindrical_knob_mesh(28.10, 18.05, 6.25, 10.20, 32);
    let panel = PanelRect {
        x: 100.0,
        y: 50.0,
        width: 300.0,
        height: 220.0,
    };
    let proj1 = project_mesh_isometric(&tris, panel, 10.0).expect("iso 1");
    let proj2 = project_mesh_isometric(&tris, panel, 10.0).expect("iso 2");
    assert_eq!(proj1.svg_markup, proj2.svg_markup);
    assert_eq!(proj1.total_triangles, 256);
    assert!(proj1.visible_triangles > 0 && proj1.visible_triangles < proj1.total_triangles);
    assert!(panel.contains_bounds(proj1.bounds, 0.05));
    assert!(!proj1.svg_markup.contains("NaN"));
}

#[test]
fn isometric_projector_rejects_empty_and_non_finite_meshes() {
    let panel = PanelRect {
        x: 0.0,
        y: 0.0,
        width: 200.0,
        height: 200.0,
    };
    assert!(project_mesh_isometric(&[], panel, 10.0).is_err());
    let bad = vec![Triangle {
        v: [[f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    }];
    assert!(project_mesh_isometric(&bad, panel, 10.0).is_err());
    let tiny_panel = PanelRect {
        x: 0.0,
        y: 0.0,
        width: 10.0,
        height: 10.0,
    };
    let knob = build_cylindrical_knob_mesh(20.0, 10.0, 5.0, 6.0, 32);
    assert!(project_mesh_isometric(&knob, tiny_panel, 10.0).is_err());
}

#[test]
fn enclosure_isometric_and_exploded_schematic_fit_panels_from_real_manifest() {
    let manifest_bytes = std::fs::read(
        repo_root().join("fixtures/benchmarks/tier2-desk-console/makey.project.json"),
    )
    .expect("read manifest");
    let manifest: ProjectManifest = serde_json::from_slice(&manifest_bytes).expect("parse");
    let tris = generate_enclosure_triangles(&manifest.mechanical);
    let iso_panel = PanelRect {
        x: 40.0,
        y: 400.0,
        width: 420.0,
        height: 210.0,
    };
    let exp_panel = PanelRect {
        x: 490.0,
        y: 400.0,
        width: 420.0,
        height: 210.0,
    };
    let iso = project_mesh_isometric(&tris, iso_panel, 12.0).expect("enclosure iso");
    assert!(iso.visible_triangles > 20 && iso.visible_triangles < iso.total_triangles);
    assert!(iso_panel.contains_bounds(iso.bounds, 0.05));

    let exp = render_exploded_schematic_svg(&manifest.mechanical, exp_panel, 12.0)
        .expect("exploded schematic");
    assert!(exp_panel.contains_bounds(exp.bounds, 0.05));
    assert!(!exp.svg_markup.contains("NaN"));
    assert_eq!(DimensionProvenance::Measured.label(), "Measured");
    assert_eq!(DimensionProvenance::Inferred.label(), "Inferred");
    assert_eq!(DimensionProvenance::Unknown.label(), "Unknown");
    assert_eq!(xml_escape("<a&b>"), "&lt;a&amp;b&gt;");
}

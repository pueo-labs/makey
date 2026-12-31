use makey_core::cad::{Triangle, generate_enclosure_triangles};
use makey_core::inspect_card::{
    CardDigest, CardDocument, CardKeyValue, CardTable, DEFAULT_OVERHANG_THRESHOLD_DEG,
    DimensionProvenance, PanelRect, compute_mesh_inspection_metrics,
    measure_enclosure_walls_from_stl, project_mesh_isometric, render_exploded_schematic_svg,
    render_html_card, render_markdown_card, xml_escape,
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

fn solid_box_triangles(x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64) -> Vec<Triangle> {
    let p000 = [x0, y0, z0];
    let p100 = [x1, y0, z0];
    let p110 = [x1, y1, z0];
    let p010 = [x0, y1, z0];
    let p001 = [x0, y0, z1];
    let p101 = [x1, y0, z1];
    let p111 = [x1, y1, z1];
    let p011 = [x0, y1, z1];
    vec![
        // Bottom (-Z)
        Triangle {
            v: [p000, p010, p110],
        },
        Triangle {
            v: [p000, p110, p100],
        },
        // Top (+Z)
        Triangle {
            v: [p001, p101, p111],
        },
        Triangle {
            v: [p001, p111, p011],
        },
        // Front (-Y)
        Triangle {
            v: [p000, p100, p101],
        },
        Triangle {
            v: [p000, p101, p001],
        },
        // Back (+Y)
        Triangle {
            v: [p010, p011, p111],
        },
        Triangle {
            v: [p010, p111, p110],
        },
        // Left (-X)
        Triangle {
            v: [p000, p001, p011],
        },
        Triangle {
            v: [p000, p011, p010],
        },
        // Right (+X)
        Triangle {
            v: [p100, p110, p111],
        },
        Triangle {
            v: [p100, p111, p101],
        },
    ]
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

#[test]
fn mesh_inspection_metrics_compute_exact_volume_area_overhangs_and_unknown_mass() {
    // 10 x 10 x 10 mm solid cube resting on z = 0: zero elevated overhangs.
    let cube = solid_box_triangles(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let m = compute_mesh_inspection_metrics(&cube, DEFAULT_OVERHANG_THRESHOLD_DEG)
        .expect("cube metrics");
    assert!(m.manifold_edges_ok);
    assert_eq!(m.bbox_size_mm, [10.0, 10.0, 10.0]);
    assert!((m.signed_volume_mm3 - 1000.0).abs() < 1e-6);
    assert!((m.signed_volume_cm3 - 1.0).abs() < 1e-6);
    assert!((m.surface_area_mm2 - 600.0).abs() < 1e-6);
    assert_eq!(m.overhang.elevated_downward_triangles, 0);
    assert_eq!(m.overhang.overhang_triangle_count, 0);
    assert_eq!(m.overhang.max_overhang_angle_deg, 0.0);
    assert_eq!(m.mass.grams, None);
    assert_eq!(m.mass.provenance, DimensionProvenance::Unknown);

    // Add a 60-degree downward overhang triangle and a 30-degree downward triangle above z = 0.
    // With v0=(0,0,z), v1=(0,dy,z+dz), v2=(2,0,z), e1 x e2 = (0, 2*dz, -2*dy), so nz = -dy/sqrt(dy^2+dz^2).
    let dy60 = 3.0_f64.sqrt();
    let dz30 = 3.0_f64.sqrt();
    let mut sloped_down = cube;
    sloped_down.push(Triangle {
        v: [[0.0, 0.0, 5.0], [0.0, dy60, 6.0], [2.0, 0.0, 5.0]],
    });
    sloped_down.push(Triangle {
        v: [[0.0, 0.0, 2.0], [0.0, 1.0, 2.0 + dz30], [2.0, 0.0, 2.0]],
    });
    let sm = compute_mesh_inspection_metrics(&sloped_down, 45.0).expect("sloped metrics");
    assert_eq!(sm.overhang.elevated_downward_triangles, 2);
    assert_eq!(sm.overhang.overhang_triangle_count, 1);
    assert!((sm.overhang.max_overhang_angle_deg - 60.0).abs() < 0.05);
    assert!(sm.overhang.overhang_area_mm2 > 1.9 && sm.overhang.overhang_area_mm2 < 2.1);

    // Reject empty, non-finite, and invalid overhang thresholds.
    assert!(compute_mesh_inspection_metrics(&[], 45.0).is_err());
    assert!(compute_mesh_inspection_metrics(&sloped_down, -1.0).is_err());
    assert!(compute_mesh_inspection_metrics(&sloped_down, 90.0).is_err());
    assert!(compute_mesh_inspection_metrics(&sloped_down, f64::NAN).is_err());
}

#[test]
fn enclosure_wall_measurement_verifies_hollow_shell_and_marks_solid_block_unknown() {
    let manifest_bytes = std::fs::read(
        repo_root().join("fixtures/benchmarks/tier2-desk-console/makey.project.json"),
    )
    .expect("read manifest");
    let manifest: ProjectManifest = serde_json::from_slice(&manifest_bytes).expect("parse");
    let tris = generate_enclosure_triangles(&manifest.mechanical);
    let walls = measure_enclosure_walls_from_stl(&tris, manifest.mechanical.wall_thickness_mm);
    assert_eq!(walls.provenance, DimensionProvenance::Measured);
    assert!((walls.measured_x_min_wall_mm.unwrap() - 2.4).abs() < 1e-3);
    assert!((walls.measured_x_max_wall_mm.unwrap() - 2.4).abs() < 1e-3);
    assert!((walls.measured_y_min_wall_mm.unwrap() - 2.4).abs() < 1e-3);
    assert!((walls.measured_y_max_wall_mm.unwrap() - 2.4).abs() < 1e-3);
    assert!((walls.measured_z_min_wall_mm.unwrap() - 2.4).abs() < 1e-3);
    assert!((walls.measured_z_max_wall_mm.unwrap() - 2.4).abs() < 1e-3);
    assert!(walls.max_wall_deviation_mm.unwrap() < 1e-3);

    // Solid block has no interior cavity walls; must report Unknown without inventing walls.
    let solid = solid_box_triangles(0.0, 0.0, 0.0, 20.0, 20.0, 20.0);
    let solid_walls = measure_enclosure_walls_from_stl(&solid, 2.0);
    assert_eq!(solid_walls.provenance, DimensionProvenance::Unknown);
    assert_eq!(solid_walls.min_measured_wall_mm, None);
    assert_eq!(solid_walls.max_wall_deviation_mm, None);
}

#[test]
fn markdown_and_html_card_formatters_escape_untrusted_text_and_reject_non_svg_injection() {
    let doc = CardDocument {
        title: "Test <script>alert(1)</script> & Card".to_string(),
        subtitle: "Pipe | test".to_string(),
        status_banner: "VERIFIER FAILED - DO NOT FABRICATE".to_string(),
        is_failure: true,
        summary_items: vec![CardKeyValue {
            label: "Mass | Note".to_string(),
            value: "Unknown <material>\nline2".to_string(),
            provenance: DimensionProvenance::Unknown,
        }],
        tables: vec![CardTable {
            title: "Features".to_string(),
            headers: vec!["Name".to_string(), "Value".to_string()],
            rows: vec![vec!["A|B".to_string(), "1.0 < 2.0".to_string()]],
        }],
        diagnostics: vec!["[CAD_PORT_OBSTRUCTED] bad <cutout>".to_string()],
        unknown_claims: vec!["Physical fit unknown".to_string()],
        digests: vec![CardDigest {
            label: "STL".to_string(),
            path: "cad/enclosure.stl".to_string(),
            sha256: "deadbeef".to_string(),
        }],
    };

    let md = render_markdown_card(&doc);
    assert!(md.contains("Mass \\| Note"));
    assert!(md.contains("Unknown <material> line2"));
    assert!(md.contains("A\\|B"));
    assert!(md.contains("`deadbeef`"));

    // Non-SVG string must not be injected raw into HTML output.
    let html = render_html_card(&doc, "<script>evil()</script>");
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!html.contains("<script>"));
    assert!(!html.contains("evil()"));
    assert!(html.contains("banner fail"));
    assert!(html.contains("<code>deadbeef</code>"));
}

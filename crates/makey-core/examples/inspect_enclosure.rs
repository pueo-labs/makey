//! Read-only inspection card for a verified Makey enclosure export.
//! No CAD executables, geometry changes, or physical fit claims.
use makey_core::{
    cad::{MeshStats, Triangle, compute_mesh_stats, parse_mesh_file, parse_stl_bytes},
    inspect_card::{
        DimensionProvenance, PanelRect, project_mesh_isometric, render_exploded_schematic_svg,
        xml_escape,
    },
    sandbox::ProjectSandbox,
    schema::{
        CheckStatus, EvidenceReport, MANIFEST_FILENAME, ProjectManifest, SCHEMA_VERSION, Severity,
        sha256_bytes,
    },
};
use serde::Serialize;
use std::{collections::BTreeMap, error::Error, fmt::Write, path::Path};

type Fallible<T> = Result<T, Box<dyn Error>>;
type Pt2 = [f64; 2];
type Seg2 = [Pt2; 2];
type EdgeKey = ([i64; 2], [i64; 2]);
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
const VIEW_WIDTH: f64 = 960.0;
const PANEL_INNER_W: f64 = 248.0;
const PANEL_INNER_H: f64 = 188.0;
const PANEL_CENTERS_X: [f64; 3] = [180.0, 480.0, 780.0];
const PANEL_CENTER_Y: f64 = 210.0;
const ISO_PANEL: PanelRect = PanelRect {
    x: 44.0,
    y: 416.0,
    width: 420.0,
    height: 212.0,
};
const EXPLODED_PANEL: PanelRect = PanelRect {
    x: 496.0,
    y: 416.0,
    width: 420.0,
    height: 212.0,
};

#[derive(Debug, Clone, Copy, Default)]
struct RenderOptions {
    isometric: bool,
    show_diagnostics: bool,
}

#[derive(Debug, Clone, Serialize)]
struct ApertureCardFinding {
    name: String,
    face: String,
    cutout: String,
    required_clearance: String,
    provenance: DimensionProvenance,
    finding: String,
    failed: bool,
}

#[derive(Debug, Clone, Serialize)]
struct EnclosureCardSummary {
    project_id: String,
    project_revision: u64,
    report_status: CheckStatus,
    isometric_included: bool,
    svg_bytes: usize,
    uniform_scale_px_per_mm: f64,
    stl_triangles: usize,
    isometric_visible_triangles: Option<usize>,
    isometric_fits_panel: Option<bool>,
    exploded_fits_panel: Option<bool>,
    manifest_sha256: String,
    stl_sha256: String,
    threemf_sha256: Option<String>,
    apertures: Vec<ApertureCardFinding>,
    cad_diagnostic_codes: Vec<String>,
    unknown_properties: Vec<String>,
}

fn main() -> Fallible<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return Err(
            "Usage: inspect_enclosure [--json] [--isometric] [--show-diagnostics] <project-dir>"
                .into(),
        );
    }
    let mut json_mode = false;
    let mut opts = RenderOptions::default();
    let mut root: Option<String> = None;
    for arg in args {
        match arg.as_str() {
            "--json" => json_mode = true,
            "--isometric" => opts.isometric = true,
            "--show-diagnostics" => opts.show_diagnostics = true,
            flag if flag.starts_with('-') => {
                return Err(format!("Unknown flag '{flag}'").into());
            }
            path => {
                if root.is_some() {
                    return Err("Supply only one verified project directory".into());
                }
                root = Some(path.to_string());
            }
        }
    }
    let root_str = root.ok_or("Supply a verified project directory containing report.json")?;
    let (svg, summary) = render_with_summary(Path::new(&root_str), opts)?;
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&summary)?);
    } else {
        println!("{svg}");
    }
    Ok(())
}

fn read_bounded(sandbox: &ProjectSandbox, rel: &str) -> Fallible<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(sandbox.resolve_existing(Path::new(rel))?)?;
    if !file.metadata()?.is_file() {
        return Err(format!("Expected a regular file for '{rel}'").into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("File '{rel}' exceeds 4 MiB inspection limit").into());
    }
    Ok(bytes)
}

#[cfg(test)]
fn render(root: &Path) -> Fallible<String> {
    Ok(render_with_summary(root, RenderOptions::default())?.0)
}

fn render_with_summary(
    root: &Path,
    opts: RenderOptions,
) -> Fallible<(String, EnclosureCardSummary)> {
    let sandbox = ProjectSandbox::new(root)?;
    let report: EvidenceReport = serde_json::from_slice(&read_bounded(&sandbox, "report.json")?)?;
    let manifest_bytes = read_bounded(&sandbox, MANIFEST_FILENAME)?;
    let manifest: ProjectManifest = serde_json::from_slice(&manifest_bytes)?;
    let stl_rel = manifest
        .artifacts
        .enclosure_stl
        .as_deref()
        .ok_or("Manifest has no enclosure_stl artifact")?;
    let stl_bytes = read_bounded(&sandbox, stl_rel)?;
    let mf_info = match manifest.artifacts.enclosure_3mf.as_deref() {
        Some(rel) => {
            let bytes = read_bounded(&sandbox, rel)?;
            let parsed = parse_mesh_file(&sandbox.resolve_existing(Path::new(rel))?)?;
            Some((rel, bytes, parsed.stats))
        }
        None => None,
    };
    inspect_with_options(
        &report,
        &manifest,
        &manifest_bytes,
        stl_rel,
        &stl_bytes,
        mf_info,
        opts,
    )
}

fn aperture_failure_code(report: &EvidenceReport, name: &str) -> Option<String> {
    report
        .diagnostics
        .iter()
        .find(|d| {
            d.severity == Severity::Error
                && d.code.starts_with("CAD_")
                && (d.message.contains(name) || d.design_object.contains(name))
        })
        .map(|d| d.code.clone())
}

fn inspect_with_options(
    report: &EvidenceReport,
    manifest: &ProjectManifest,
    manifest_bytes: &[u8],
    stl_rel: &str,
    stl_bytes: &[u8],
    mf_info: Option<(&str, Vec<u8>, MeshStats)>,
    opts: RenderOptions,
) -> Fallible<(String, EnclosureCardSummary)> {
    let manifest_sha = sha256_bytes(manifest_bytes);
    let stl_sha = sha256_bytes(stl_bytes);
    let has_cad_error = report
        .diagnostics
        .iter()
        .any(|d| d.severity == Severity::Error || d.code.starts_with("CAD_"));
    let status_allowed = if opts.show_diagnostics {
        matches!(report.status, CheckStatus::Pass | CheckStatus::Fail)
    } else {
        report.status == CheckStatus::Pass && !has_cad_error
    };
    if report.command != "check"
        || report.schema_version != SCHEMA_VERSION
        || !status_allowed
        || report.project_revision != manifest.revision
        || report.data["project_id"] != manifest.project_id
        || report.input_hashes.get(MANIFEST_FILENAME) != Some(&manifest_sha)
        || report.input_hashes.get(stl_rel) != Some(&stl_sha)
    {
        return Err(
            "Need a passing check report with matching project metadata and SHA-256 input digests"
                .into(),
        );
    }

    let mut digest_rows = vec![
        (
            "Manifest",
            MANIFEST_FILENAME.to_string(),
            manifest_sha.clone(),
        ),
        ("STL     ", stl_rel.to_string(), stl_sha.clone()),
    ];

    let spec = &manifest.mechanical;
    let [ow, od, oh] = spec.enclosure_outer_mm;
    let wall = spec.wall_thickness_mm;
    if ![ow, od, oh, wall].iter().all(|v| v.is_finite() && *v > 0.0)
        || ow <= 2.0 * wall + 0.4
        || od <= 2.0 * wall + 0.4
        || oh <= 2.0 * wall + 0.4
    {
        return Err("Unsupported enclosure dimensions".into());
    }

    let stl_tris = parse_stl_bytes(stl_bytes)?;
    let stl_stats = compute_mesh_stats(&stl_tris);
    if !stl_stats.manifold_edges_ok || stl_stats.signed_volume_mm3 <= 0.0 {
        return Err("STL mesh is not watertight manifold".into());
    }
    let report_stats: MeshStats = serde_json::from_value(report.data["mesh_stats"].clone())?;
    if report_stats.triangle_count != stl_stats.triangle_count
        || report_stats.manifold_edges_ok != stl_stats.manifold_edges_ok
        || (0..3).any(|a| (report_stats.size_mm[a] - stl_stats.size_mm[a]).abs() > 1e-3)
        || (0..3).any(|a| (stl_stats.size_mm[a] - spec.enclosure_outer_mm[a]).abs() > 0.5)
    {
        return Err("Parsed STL stats disagree with report or manifest".into());
    }

    let mut mf_summary = String::from("none");
    let mut threemf_sha = None;
    if let Some((mf_rel, mf_bytes, mf_stats)) = mf_info {
        let mf_sha = sha256_bytes(&mf_bytes);
        if report.input_hashes.get(mf_rel) != Some(&mf_sha) {
            return Err("3MF digest does not match check report".into());
        }
        if !mf_stats.manifold_edges_ok
            || mf_stats.signed_volume_mm3 <= 0.0
            || (0..3).any(|a| (mf_stats.size_mm[a] - spec.enclosure_outer_mm[a]).abs() > 0.5)
        {
            return Err("Parsed 3MF mesh disagrees with manifest or is non-manifold".into());
        }
        mf_summary = format!(
            "{:.2} x {:.2} x {:.2} mm ({} tris)",
            mf_stats.size_mm[0], mf_stats.size_mm[1], mf_stats.size_mm[2], mf_stats.triangle_count
        );
        threemf_sha = Some(mf_sha.clone());
        digest_rows.push(("3MF     ", mf_rel.to_string(), mf_sha));
    }

    let [min_x, min_y, min_z] = stl_stats.min_mm;
    let [max_x, max_y, max_z] = stl_stats.max_mm;
    let w = max_x - min_x;
    let d = max_y - min_y;
    let h = max_z - min_z;
    let scale = (PANEL_INNER_W / w.max(d)).min(PANEL_INNER_H / d.max(h));
    if !scale.is_finite() || scale <= 0.0 || scale * wall < 1.5 {
        return Err("Wall thickness unresolved at card scale".into());
    }

    let top_tris = collect_face_tris(&stl_tris, 2, max_z, |v| [v[0], v[1]]);
    let top_edges = boundary_edges(&top_tris);
    if top_tris.is_empty() || top_edges.is_empty() {
        return Err("Unable to extract top face geometry from STL".into());
    }
    let map_top = |x: f64, y: f64| -> [f64; 2] {
        [
            PANEL_CENTERS_X[0] + (x - min_x - w * 0.5) * scale,
            PANEL_CENTER_Y - (y - min_y - d * 0.5) * scale,
        ]
    };

    let front_tris = collect_face_tris(&stl_tris, 0, min_x, |v| [v[1], v[2]]);
    let front_edges = boundary_edges(&front_tris);
    if front_tris.is_empty() || front_edges.is_empty() {
        return Err("Unable to extract front face geometry from STL".into());
    }
    let map_front = |y: f64, z: f64| -> [f64; 2] {
        [
            PANEL_CENTERS_X[1] + (y - min_y - d * 0.5) * scale,
            PANEL_CENTER_Y - (z - min_z - h * 0.5) * scale,
        ]
    };

    let mid_y = 0.5 * (min_y + max_y);
    let section_segs = slice_mesh_at_y(&stl_tris, mid_y);
    if section_segs.is_empty() {
        return Err("Unable to extract midplane section from STL".into());
    }
    let map_section = |x: f64, z: f64| -> [f64; 2] {
        [
            PANEL_CENTERS_X[2] + (x - min_x - w * 0.5) * scale,
            PANEL_CENTER_Y - (z - min_z - h * 0.5) * scale,
        ]
    };

    let top_fill_path = format_tri_fill_path(&top_tris, map_top)?;
    let top_edge_path = format_segment_path(&top_edges, map_top)?;
    let front_fill_path = format_tri_fill_path(&front_tris, map_front)?;
    let front_edge_path = format_segment_path(&front_edges, map_front)?;
    let section_path = format_segment_path(&section_segs, map_section)?;

    let sec_line_l = map_top(min_x - 3.0, mid_y);
    let sec_line_r = map_top(max_x + 3.0, mid_y);

    let is_failed = report.status == CheckStatus::Fail || has_cad_error;
    let cad_diags: Vec<String> = report
        .diagnostics
        .iter()
        .filter(|d| d.code.starts_with("CAD_") || d.severity == Severity::Error)
        .map(|d| d.code.clone())
        .collect();

    let mut overlay_svg = String::new();
    let mut aperture_rows: Vec<ApertureCardFinding> = Vec::new();
    for c in &spec.connector_cutouts {
        let [rw, rh] = c.required_plug_clearance_mm;
        let fail_code = aperture_failure_code(report, &c.name);
        let (stroke, dash, width) = if fail_code.is_some() {
            ("#b42318", "6 2", "1.8")
        } else {
            ("#1e6b52", "4 3", "1.2")
        };
        let draw_rect = |out: &mut String, p0: [f64; 2], p1: [f64; 2]| -> Fallible<()> {
            let rx = p0[0].min(p1[0]);
            let ry = p0[1].min(p1[1]);
            let rwidth = (p1[0] - p0[0]).abs();
            let rheight = (p1[1] - p0[1]).abs();
            writeln!(
                out,
                r##"<rect x="{rx:.3}" y="{ry:.3}" width="{rwidth:.3}" height="{rheight:.3}" fill="none" stroke="{stroke}" stroke-width="{width}" stroke-dasharray="{dash}"/>"##
            )?;
            if fail_code.is_some() {
                writeln!(
                    out,
                    r##"<path d="M{rx:.3} {ry:.3}L{x2:.3} {y2:.3}M{x2:.3} {ry:.3}L{rx:.3} {y2:.3}" stroke="#b42318" stroke-width="1.2"/>"##,
                    x2 = rx + rwidth,
                    y2 = ry + rheight,
                )?;
            }
            Ok(())
        };
        if c.face == "top_z_max" {
            let p0 = map_top(
                c.port_center_mm[0] - rw * 0.5,
                c.port_center_mm[1] + rh * 0.5,
            );
            let p1 = map_top(
                c.port_center_mm[0] + rw * 0.5,
                c.port_center_mm[1] - rh * 0.5,
            );
            draw_rect(&mut overlay_svg, p0, p1)?;
        } else if c.face == "front_x_min" {
            let p0 = map_front(
                c.port_center_mm[1] - rw * 0.5,
                c.port_center_mm[2] + rh * 0.5,
            );
            let p1 = map_front(
                c.port_center_mm[1] + rw * 0.5,
                c.port_center_mm[2] - rh * 0.5,
            );
            draw_rect(&mut overlay_svg, p0, p1)?;
        }
        let slack_w = (c.cutout_size_mm[0] - c.required_plug_clearance_mm[0]) * 0.5;
        let slack_h = (c.cutout_size_mm[1] - c.required_plug_clearance_mm[1]) * 0.5;
        let (finding_text, failed) = match fail_code {
            Some(code) => (format!("FAIL ({code})"), true),
            None => ("Clear (verifier pass)".to_string(), false),
        };
        aperture_rows.push(ApertureCardFinding {
            name: c.name.clone(),
            face: c.face.clone(),
            cutout: format!("{:.2} x {:.2}", c.cutout_size_mm[0], c.cutout_size_mm[1]),
            required_clearance: format!(
                "{:.2} x {:.2} (slack {:.2}/{:.2})",
                c.required_plug_clearance_mm[0], c.required_plug_clearance_mm[1], slack_w, slack_h
            ),
            provenance: DimensionProvenance::Measured,
            finding: finding_text,
            failed,
        });
    }
    for b in &spec.button_openings {
        let ctr = map_top(b.center_mm[0], b.center_mm[1]);
        let r_in = b.diameter_mm * 0.5 * (std::f64::consts::PI / 32.0).cos() * scale;
        let fail_code = aperture_failure_code(report, &b.name);
        let (stroke, dash, width) = if fail_code.is_some() {
            ("#b42318", "6 2", "1.8")
        } else {
            ("#1e6b52", "4 3", "1.2")
        };
        writeln!(
            overlay_svg,
            r##"<circle cx="{:.3}" cy="{:.3}" r="{:.3}" fill="none" stroke="{stroke}" stroke-width="{width}" stroke-dasharray="{dash}"/>"##,
            ctr[0], ctr[1], r_in
        )?;
        let in_d = b.diameter_mm * (std::f64::consts::PI / 32.0).cos();
        let (finding_text, failed) = match fail_code {
            Some(code) => (format!("FAIL ({code})"), true),
            None => ("Clear (verifier pass)".to_string(), false),
        };
        aperture_rows.push(ApertureCardFinding {
            name: b.name.clone(),
            face: "top_z_max (round)".to_string(),
            cutout: format!("D={:.2}", b.diameter_mm),
            required_clearance: format!("32-gon inradius D={in_d:.3}"),
            provenance: DimensionProvenance::Inferred,
            finding: finding_text,
            failed,
        });
    }

    let iso_block = if opts.isometric {
        let iso = project_mesh_isometric(&stl_tris, ISO_PANEL, 12.0)?;
        let exp = render_exploded_schematic_svg(spec, EXPLODED_PANEL, 14.0)?;
        Some((iso, exp))
    } else {
        None
    };

    let bar_mm = 10.0_f64.powf((110.0 / scale).log10().floor());
    let bar_px = bar_mm * scale;

    let extra_row_h = if opts.isometric { 268usize } else { 0usize };
    let section_title_y = 408 + extra_row_h;
    let table_header_y = 438 + extra_row_h;
    let first_row_y = 466 + extra_row_h;
    let row_step = 26usize;
    let rows_end_y = first_row_y + aperture_rows.len().max(1) * row_step;
    let footer_rule_y = rows_end_y + 12;
    let disclaimer_y = footer_rule_y + 28;
    let first_digest_y = disclaimer_y + 32;
    let total_height = first_digest_y + digest_rows.len() * 24 + 24;

    let safe_name = xml_escape(&manifest.name);
    let safe_id = xml_escape(&manifest.project_id);
    let header_status = if is_failed {
        "VERIFIER FAILED - DO NOT FABRICATE | Physical fit unknown"
    } else {
        "Physical fit unknown"
    };
    let header_color = if is_failed { "#8b1a10" } else { "#183246" };
    let findings_heading = if is_failed {
        "Verifier aperture clearance diagnostics (report.json status=fail)"
    } else {
        "Verified aperture clearance findings (from report.json, status=pass)"
    };
    let legend_tail = if is_failed {
        "dashed green = pass  /  crossed red = verifier FAIL"
    } else {
        "dashed green = required clearance"
    };

    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {vw} {vh}" width="{vw}" height="{vh}" preserveAspectRatio="xMidYMid meet" font-family="sans-serif" fill="#183246" font-size="14" role="img" aria-labelledby="title desc">
<title id="title">{safe_name} | Enclosure STL inspection</title>
<desc id="desc">Orthographic top, front, and midplane section views from verified enclosure STL at uniform scale, with connector clearance findings and SHA-256 digests. Physical fit unknown.</desc>
<rect width="{vw}" height="{vh}" fill="#f8fafb"/>
<text x="36" y="40" font-size="22" font-weight="bold">{safe_name} / Enclosure inspection</text>
<text x="924" y="38" text-anchor="end" font-weight="bold" fill="{header_color}">{header_status}</text>
<text x="36" y="60" font-size="13" fill="#466375">Project: {safe_id}  |  Rev {rev}  |  Outer {ow:.2} x {od:.2} x {oh:.2} mm  |  Wall {wall:.2} mm  |  STL {tris} tris (manifold)  |  3MF {mf_summary}</text>
<path d="M36 72H924 M330 84V330 M630 84V330 M36 338H924" stroke="#acbec6"/>
<text x="180" y="96" text-anchor="middle" font-weight="bold">01  Top face (XY, Z={max_z:.1})</text>
<text x="480" y="96" text-anchor="middle" font-weight="bold">02  Front face (YZ, X={min_x:.1})</text>
<text x="780" y="96" text-anchor="middle" font-weight="bold">03  Section A-A (XZ, Y={mid_y:.1})</text>
<g id="view-top">
<path d="{top_fill_path}" fill="#d2e8e8" stroke="none"/>
<path d="{top_edge_path}" fill="none" stroke="#183246" stroke-width="1.5"/>
</g>
<g id="view-front">
<path d="{front_fill_path}" fill="#d2e8e8" stroke="none"/>
<path d="{front_edge_path}" fill="none" stroke="#183246" stroke-width="1.5"/>
</g>
<g id="view-section">
<path d="{section_path}" fill="none" stroke="#183246" stroke-width="1.8"/>
</g>
<path d="M{slx:.3} {sly:.3}L{srx:.3} {sry:.3}" stroke="#306775" stroke-width="1.2" stroke-dasharray="7 4"/>
<text x="{slx:.3}" y="{sly_lbl:.3}" font-size="12" fill="#306775">A</text>
<text x="{srx:.3}" y="{sry_lbl:.3}" text-anchor="end" font-size="12" fill="#306775">A</text>
<g id="clearance-overlays">
{overlay_svg}</g>
<path stroke="#183246" stroke-width="2" d="M36 354v10m0 -5h{bar_px:.3}v-5m0 5v5"/>
<text x="164" y="364">{bar_mm:.3} mm  /  uniform scale ({scale:.3} px/mm) across all three views  /  {legend_tail}</text>
<path d="M36 382H924" stroke="#acbec6"/>
"##,
        vw = VIEW_WIDTH as usize,
        vh = total_height,
        rev = manifest.revision,
        tris = stl_stats.triangle_count,
        slx = sec_line_l[0],
        sly = sec_line_l[1],
        srx = sec_line_r[0],
        sry = sec_line_r[1],
        sly_lbl = sec_line_l[1] - 5.0,
        sry_lbl = sec_line_r[1] - 5.0,
    );

    if let Some((ref iso, ref exp)) = iso_block {
        writeln!(
            svg,
            r##"<path d="M480 390V642 M36 650H924" stroke="#acbec6"/>
<text x="254" y="406" text-anchor="middle" font-weight="bold">04  Isometric preview (actual STL, {} visible tris)</text>
<text x="706" y="406" text-anchor="middle" font-weight="bold">05  Exploded schematic (manifest geometry only)</text>
<g id="view-isometric">
{}</g>
<g id="view-exploded">
{}</g>
<text x="254" y="640" text-anchor="middle" font-size="12" fill="#466375">Neutral shaded STL shape reference (uncalibrated)</text>
<text x="706" y="640" text-anchor="middle" font-size="12" fill="#466375">Schematic stack from manifest bounds; fasteners and assembly fit unknown</text>"##,
            iso.visible_triangles, iso.svg_markup, exp.svg_markup
        )?;
    }

    writeln!(
        svg,
        r##"<text x="36" y="{section_title_y}" font-size="15" font-weight="bold">{findings_heading}</text>
<text x="36" y="{table_header_y}" font-weight="bold">Aperture</text><text x="176" y="{table_header_y}" font-weight="bold">Face</text><text x="320" y="{table_header_y}" font-weight="bold">Cutout (mm)</text><text x="450" y="{table_header_y}" font-weight="bold">Required clearance (mm)</text><text x="678" y="{table_header_y}" font-weight="bold">Source</text><text x="760" y="{table_header_y}" font-weight="bold">Report finding</text>"##
    )?;

    for (i, row) in aperture_rows.iter().enumerate() {
        let y = first_row_y + i * row_step;
        let fill_attr = if row.failed {
            r##" fill="#8b1a10" font-weight="bold""##
        } else {
            ""
        };
        writeln!(
            svg,
            r#"<g transform="translate(0 {y})"><text x="36">{}</text><text x="176">{}</text><text x="320">{}</text><text x="450">{}</text><text x="678">{}</text><text x="760"{fill_attr}>{}</text></g>"#,
            xml_escape(&row.name),
            xml_escape(&row.face),
            xml_escape(&row.cutout),
            xml_escape(&row.required_clearance),
            row.provenance.label(),
            xml_escape(&row.finding)
        )?;
    }

    writeln!(
        svg,
        r##"<path d="M36 {footer_rule_y}H924" stroke="#acbec6"/>
<text x="36" y="{disclaimer_y}">Physical fit unknown. Verifier-bound STL/3MF wall clearance only; Unknown: printed fit, cable bend, fasteners, bench QA.</text>"##
    )?;

    for (i, (label, rel, hash)) in digest_rows.iter().enumerate() {
        let y = first_digest_y + i * 24;
        writeln!(
            svg,
            r#"<text x="36" y="{y}" font-family="monospace" font-size="12">{label} SHA-256  {hash}  ({})</text>"#,
            xml_escape(rel)
        )?;
    }
    svg.push_str("</svg>");

    let summary = EnclosureCardSummary {
        project_id: manifest.project_id.clone(),
        project_revision: manifest.revision,
        report_status: report.status,
        isometric_included: opts.isometric,
        svg_bytes: svg.len(),
        uniform_scale_px_per_mm: scale,
        stl_triangles: stl_stats.triangle_count,
        isometric_visible_triangles: iso_block.as_ref().map(|(i, _)| i.visible_triangles),
        isometric_fits_panel: iso_block
            .as_ref()
            .map(|(i, _)| ISO_PANEL.contains_bounds(i.bounds, 0.05)),
        exploded_fits_panel: iso_block
            .as_ref()
            .map(|(_, e)| EXPLODED_PANEL.contains_bounds(e.bounds, 0.05)),
        manifest_sha256: manifest_sha,
        stl_sha256: stl_sha,
        threemf_sha256: threemf_sha,
        apertures: aperture_rows,
        cad_diagnostic_codes: cad_diags,
        unknown_properties: vec![
            "physical_fit".into(),
            "print_tolerance".into(),
            "cable_bend_radius".into(),
            "fastener_assembly".into(),
        ],
    };
    Ok((svg, summary))
}

fn collect_face_tris(
    tris: &[Triangle],
    axis: usize,
    plane: f64,
    project: impl Fn([f64; 3]) -> [f64; 2],
) -> Vec<[[f64; 2]; 3]> {
    let mut out = Vec::new();
    for tri in tris {
        if tri.v.iter().all(|v| (v[axis] - plane).abs() < 1e-3) {
            out.push([project(tri.v[0]), project(tri.v[1]), project(tri.v[2])]);
        }
    }
    out
}

fn quantize_2d(p: [f64; 2]) -> [i64; 2] {
    [
        (p[0] * 10_000.0).round() as i64,
        (p[1] * 10_000.0).round() as i64,
    ]
}

fn boundary_edges(tris: &[[Pt2; 3]]) -> Vec<Seg2> {
    let mut counts: BTreeMap<EdgeKey, (usize, Seg2)> = BTreeMap::new();
    for tri in tris {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            let qa = quantize_2d(a);
            let qb = quantize_2d(b);
            if qa == qb {
                continue;
            }
            let (key, seg) = if qa <= qb {
                ((qa, qb), [a, b])
            } else {
                ((qb, qa), [b, a])
            };
            counts
                .entry(key)
                .and_modify(|e| e.0 += 1)
                .or_insert((1, seg));
        }
    }
    counts
        .into_values()
        .filter(|(c, _)| *c % 2 == 1)
        .map(|(_, seg)| seg)
        .collect()
}

fn slice_mesh_at_y(tris: &[Triangle], y_cut: f64) -> Vec<Seg2> {
    let mut segs: BTreeMap<EdgeKey, Seg2> = BTreeMap::new();
    for tri in tris {
        let mut pts = Vec::with_capacity(2);
        for (a, b) in [
            (tri.v[0], tri.v[1]),
            (tri.v[1], tri.v[2]),
            (tri.v[2], tri.v[0]),
        ] {
            let a_le = a[1] <= y_cut;
            let b_le = b[1] <= y_cut;
            if a_le != b_le {
                let t = (y_cut - a[1]) / (b[1] - a[1]);
                let x = a[0] + t * (b[0] - a[0]);
                let z = a[2] + t * (b[2] - a[2]);
                pts.push([x, z]);
            }
        }
        if pts.len() == 2 {
            let qa = quantize_2d(pts[0]);
            let qb = quantize_2d(pts[1]);
            if qa != qb {
                let (key, seg) = if qa <= qb {
                    ((qa, qb), [pts[0], pts[1]])
                } else {
                    ((qb, qa), [pts[1], pts[0]])
                };
                segs.entry(key).or_insert(seg);
            }
        }
    }
    segs.into_values().collect()
}

fn format_tri_fill_path(
    tris: &[[[f64; 2]; 3]],
    map: impl Fn(f64, f64) -> [f64; 2],
) -> Fallible<String> {
    let mut out = String::new();
    for tri in tris {
        let p0 = map(tri[0][0], tri[0][1]);
        let p1 = map(tri[1][0], tri[1][1]);
        let p2 = map(tri[2][0], tri[2][1]);
        write!(
            out,
            "M{:.3} {:.3}L{:.3} {:.3}L{:.3} {:.3}Z",
            p0[0], p0[1], p1[0], p1[1], p2[0], p2[1]
        )?;
    }
    Ok(out)
}

fn format_segment_path(
    segs: &[[[f64; 2]; 2]],
    map: impl Fn(f64, f64) -> [f64; 2],
) -> Fallible<String> {
    let mut out = String::new();
    for seg in segs {
        let p0 = map(seg[0][0], seg[0][1]);
        let p1 = map(seg[1][0], seg[1][1]);
        write!(out, "M{:.3} {:.3}L{:.3} {:.3}", p0[0], p0[1], p1[0], p1[1])?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use makey_core::{
        cad::{build_3mf_bytes, generate_enclosure_triangles},
        check::run_check,
        temp::ScopedTempDir,
    };
    use std::{fs, path::PathBuf};

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf()
    }

    fn copy_dir_all(src: &Path, dst: &Path) {
        fs::create_dir_all(dst).unwrap();
        for entry in fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            let ty = entry.file_type().unwrap();
            if ty.is_dir() {
                copy_dir_all(&entry.path(), &dst.join(entry.file_name()));
            } else {
                fs::copy(entry.path(), dst.join(entry.file_name())).unwrap();
            }
        }
    }

    fn extract_group_path_d<'a>(svg: &'a str, group_id: &str) -> &'a str {
        let marker = format!(r#"<g id="{group_id}">"#);
        let idx = svg.find(&marker).expect("group id missing");
        let tail = &svg[idx..];
        let end = tail.find("</g>").expect("group close missing");
        &tail[..end]
    }

    fn group_bounds(group_xml: &str) -> [f64; 4] {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for part in group_xml.split(r#" d=""#).skip(1) {
            let d = &part[..part.find('"').unwrap()];
            let bytes = d.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                while i < bytes.len() && !matches!(bytes[i], b'M' | b'L') {
                    i += 1;
                }
                if i >= bytes.len() {
                    break;
                }
                i += 1;
                let mut coords = [0.0; 2];
                for slot in &mut coords {
                    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    let start = i;
                    if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
                        i += 1;
                    }
                    while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                        i += 1;
                    }
                    *slot = d[start..i].parse::<f64>().unwrap();
                }
                min_x = min_x.min(coords[0]);
                max_x = max_x.max(coords[0]);
                min_y = min_y.min(coords[1]);
                max_y = max_y.max(coords[1]);
            }
        }
        [min_x, min_y, max_x, max_y]
    }

    #[test]
    fn tier2_desk_console_round_trip_and_determinism() -> Fallible<()> {
        let dir = ScopedTempDir::new("inspect-enclosure-tier2")?;
        let ws = dir.path().join("ws");
        copy_dir_all(
            &repo_root().join("fixtures/benchmarks/tier2-desk-console"),
            &ws,
        );
        let report = run_check(&ProjectSandbox::new(&ws)?)?;
        assert_eq!(report.status, CheckStatus::Pass, "{:?}", report.diagnostics);
        fs::write(ws.join("report.json"), serde_json::to_vec(&report)?)?;

        let svg = render(&ws)?;
        assert_eq!(svg, render(&ws)?);
        assert!(!svg.contains("NaN"));
        assert!(svg.contains("Physical fit unknown"));
        assert!(svg.contains("01  Top face"));
        assert!(svg.contains("02  Front face"));
        assert!(svg.contains("03  Section A-A"));
        assert!(svg.contains("USB_C_OTG"));
        assert!(svg.contains("OLED_WINDOW"));
        assert!(svg.contains("EC11_SHAFT"));
        assert_eq!(svg.matches("Clear (verifier pass)").count(), 3);

        for rel in [MANIFEST_FILENAME, "cad/enclosure.stl", "cad/enclosure.3mf"] {
            let bytes = fs::read(ws.join(rel))?;
            assert!(svg.contains(&sha256_bytes(&bytes)));
        }

        let top_b = group_bounds(extract_group_path_d(&svg, "view-top"));
        let front_b = group_bounds(extract_group_path_d(&svg, "view-front"));
        let sec_b = group_bounds(extract_group_path_d(&svg, "view-section"));
        assert!(top_b[0] >= 36.0 && top_b[2] <= 330.0 && top_b[1] >= 104.0 && top_b[3] <= 330.0);
        assert!(
            front_b[0] >= 330.0
                && front_b[2] <= 630.0
                && front_b[1] >= 104.0
                && front_b[3] <= 330.0
        );
        assert!(sec_b[0] >= 630.0 && sec_b[2] <= 924.0 && sec_b[1] >= 104.0 && sec_b[3] <= 330.0);

        assert!(((top_b[2] - top_b[0]) - (sec_b[2] - sec_b[0])).abs() < 0.05);
        assert!(((top_b[3] - top_b[1]) - (front_b[2] - front_b[0])).abs() < 0.05);
        assert!(((front_b[3] - front_b[1]) - (sec_b[3] - sec_b[1])).abs() < 0.05);

        // Verify opt-in --isometric renders both isometric STL preview and exploded schematic inside panels.
        let iso_opts = RenderOptions {
            isometric: true,
            show_diagnostics: false,
        };
        let (iso_svg, summary) = render_with_summary(&ws, iso_opts)?;
        assert_eq!(iso_svg, render_with_summary(&ws, iso_opts)?.0);
        assert!(iso_svg.contains("04  Isometric preview"));
        assert!(iso_svg.contains("05  Exploded schematic"));
        assert_eq!(summary.isometric_fits_panel, Some(true));
        assert_eq!(summary.exploded_fits_panel, Some(true));
        assert!(summary.isometric_visible_triangles.unwrap_or(0) > 20);
        let iso_b = group_bounds(extract_group_path_d(&iso_svg, "view-isometric"));
        let exp_b = group_bounds(extract_group_path_d(&iso_svg, "view-exploded"));
        assert!(ISO_PANEL.contains_bounds(iso_b, 0.05));
        assert!(EXPLODED_PANEL.contains_bounds(exp_b, 0.05));
        Ok(())
    }

    #[test]
    fn fleet_lantern_custom_carrier_round_trip() -> Fallible<()> {
        let dir = ScopedTempDir::new("inspect-enclosure-lantern")?;
        let ws = dir.path().join("ws");
        copy_dir_all(
            &repo_root().join("fixtures/fleet-lantern/custom-carrier"),
            &ws,
        );
        let report = run_check(&ProjectSandbox::new(&ws)?)?;
        assert_eq!(report.status, CheckStatus::Pass, "{:?}", report.diagnostics);
        fs::write(ws.join("report.json"), serde_json::to_vec(&report)?)?;

        let svg = render(&ws)?;
        assert_eq!(svg, render(&ws)?);
        assert!(svg.contains("Physical fit unknown"));
        assert!(svg.contains("USB_C_UART"));
        assert!(svg.contains("ACK_BUTTON"));
        Ok(())
    }

    #[test]
    fn obstructed_port_diagnostic_card_flags_failure_and_refuses_stale_digests() -> Fallible<()> {
        let dir = ScopedTempDir::new("inspect-enclosure-diag")?;
        let ws = dir.path().join("ws");
        copy_dir_all(
            &repo_root().join("fixtures/fleet-lantern/negatives/obstructed-port"),
            &ws,
        );
        let report = run_check(&ProjectSandbox::new(&ws)?)?;
        assert_eq!(report.status, CheckStatus::Fail);
        fs::write(ws.join("report.json"), serde_json::to_vec(&report)?)?;

        // Default strict render refuses failed reports.
        assert!(render(&ws).is_err());

        // Opt-in --show-diagnostics renders explicit failure card with non-color-only FAIL markers.
        let diag_opts = RenderOptions {
            isometric: true,
            show_diagnostics: true,
        };
        let (diag_svg, summary) = render_with_summary(&ws, diag_opts)?;
        assert!(diag_svg.contains("VERIFIER FAILED - DO NOT FABRICATE"));
        assert!(diag_svg.contains("FAIL (CAD_PORT_OBSTRUCTED)"));
        assert_eq!(summary.report_status, CheckStatus::Fail);
        assert!(
            summary
                .apertures
                .iter()
                .any(|a| a.name == "USB_C_UART" && a.failed)
        );
        assert!(
            summary
                .apertures
                .iter()
                .any(|a| a.name == "ACK_BUTTON" && !a.failed)
        );

        // Even --show-diagnostics refuses stale STL digest.
        let orig_stl = fs::read(ws.join("cad/enclosure.stl"))?;
        fs::write(ws.join("cad/enclosure.stl"), b"stale")?;
        assert!(render_with_summary(&ws, diag_opts).is_err());
        fs::write(ws.join("cad/enclosure.stl"), orig_stl)?;
        Ok(())
    }

    #[test]
    fn reject_stale_failed_and_mismatched_evidence() -> Fallible<()> {
        let dir = ScopedTempDir::new("inspect-enclosure-neg")?;
        let ws = dir.path().join("ws");
        copy_dir_all(
            &repo_root().join("fixtures/benchmarks/tier2-desk-console"),
            &ws,
        );
        let report = run_check(&ProjectSandbox::new(&ws)?)?;
        let report_bytes = serde_json::to_vec(&report)?;
        fs::write(ws.join("report.json"), &report_bytes)?;
        assert!(render(&ws).is_ok());

        for rel in [MANIFEST_FILENAME, "cad/enclosure.stl", "cad/enclosure.3mf"] {
            let p = ws.join(rel);
            let orig = fs::read(&p)?;
            fs::write(&p, b"stale")?;
            assert!(render(&ws).is_err(), "stale {rel} must fail");
            fs::write(&p, orig)?;
        }

        let manifest: ProjectManifest =
            serde_json::from_slice(&fs::read(ws.join(MANIFEST_FILENAME))?)?;
        let mut shifted = manifest.mechanical.clone();
        shifted.connector_cutouts[1].cutout_center_mm[0] += 1.2;
        let bad_tris = generate_enclosure_triangles(&shifted);
        let orig_3mf = fs::read(ws.join("cad/enclosure.3mf"))?;
        fs::write(
            ws.join("cad/enclosure.3mf"),
            build_3mf_bytes("shifted", &bad_tris)?,
        )?;
        let fail_report = run_check(&ProjectSandbox::new(&ws)?)?;
        assert_eq!(fail_report.status, CheckStatus::Fail);
        fs::write(ws.join("report.json"), serde_json::to_vec(&fail_report)?)?;
        assert!(render(&ws).is_err(), "failed report must be refused");
        // In --show-diagnostics mode, shifted OLED_WINDOW is flagged as failed.
        let (diag_svg, diag_summary) = render_with_summary(
            &ws,
            RenderOptions {
                isometric: false,
                show_diagnostics: true,
            },
        )?;
        assert!(diag_svg.contains("VERIFIER FAILED - DO NOT FABRICATE"));
        assert!(
            diag_summary
                .apertures
                .iter()
                .any(|a| a.name == "OLED_WINDOW" && a.failed)
        );
        fs::write(ws.join("cad/enclosure.3mf"), orig_3mf)?;

        for mutate in [
            |r: &mut EvidenceReport| r.status = CheckStatus::Warn,
            |r: &mut EvidenceReport| r.status = CheckStatus::Blocked,
            |r: &mut EvidenceReport| r.command = "reconstruct".to_string(),
            |r: &mut EvidenceReport| r.project_revision += 1,
            |r: &mut EvidenceReport| r.data["project_id"] = serde_json::json!("other-project"),
            |r: &mut EvidenceReport| {
                r.data["mesh_stats"]["triangle_count"] = serde_json::json!(9999)
            },
        ] {
            let mut bad = report.clone();
            mutate(&mut bad);
            fs::write(ws.join("report.json"), serde_json::to_vec(&bad)?)?;
            assert!(render(&ws).is_err());
        }

        fs::write(ws.join("report.json"), &report_bytes)?;
        let orig_stl = fs::read(ws.join("cad/enclosure.stl"))?;
        fs::write(
            ws.join("cad/enclosure.stl"),
            vec![b' '; (MAX_FILE_BYTES + 1) as usize],
        )?;
        assert!(render(&ws).is_err());
        fs::write(ws.join("cad/enclosure.stl"), orig_stl)?;
        Ok(())
    }
}

//! Read-only inspection card for a verified Makey enclosure export.
//! No CAD executables, geometry changes, or physical fit claims.
use makey_core::{
    cad::{MeshStats, Triangle, compute_mesh_stats, parse_mesh_file, parse_stl_bytes},
    sandbox::ProjectSandbox,
    schema::{
        CheckStatus, EvidenceReport, MANIFEST_FILENAME, ProjectManifest, SCHEMA_VERSION, Severity,
        sha256_bytes,
    },
};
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

fn main() -> Fallible<()> {
    let root = std::env::args_os()
        .nth(1)
        .ok_or("Supply a verified project directory containing report.json")?;
    println!("{}", render(Path::new(&root))?);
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

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn render(root: &Path) -> Fallible<String> {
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
    inspect(
        &report,
        &manifest,
        &manifest_bytes,
        stl_rel,
        &stl_bytes,
        mf_info,
    )
}

fn inspect(
    report: &EvidenceReport,
    manifest: &ProjectManifest,
    manifest_bytes: &[u8],
    stl_rel: &str,
    stl_bytes: &[u8],
    mf_info: Option<(&str, Vec<u8>, MeshStats)>,
) -> Fallible<String> {
    let manifest_sha = sha256_bytes(manifest_bytes);
    let stl_sha = sha256_bytes(stl_bytes);
    let has_cad_error = report
        .diagnostics
        .iter()
        .any(|d| d.severity == Severity::Error || d.code.starts_with("CAD_"));
    if report.command != "check"
        || report.schema_version != SCHEMA_VERSION
        || report.status != CheckStatus::Pass
        || has_cad_error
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
        ("Manifest", MANIFEST_FILENAME.to_string(), manifest_sha),
        ("STL     ", stl_rel.to_string(), stl_sha),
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

    // 01: Top face (XY at Z = max_z) directly from STL triangles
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

    // 02: Front face (YZ at X = min_x) directly from STL triangles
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

    // 03: Midplane section A-A (XZ sliced at Y = mid_y) directly from STL triangles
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

    // Section A-A guide line drawn across Top view at Y = mid_y
    let sec_line_l = map_top(min_x - 3.0, mid_y);
    let sec_line_r = map_top(max_x + 3.0, mid_y);

    // Clearance corridor overlays derived from manifest spec
    let mut overlay_svg = String::new();
    for c in &spec.connector_cutouts {
        let [rw, rh] = c.required_plug_clearance_mm;
        if c.face == "top_z_max" {
            let p0 = map_top(
                c.port_center_mm[0] - rw * 0.5,
                c.port_center_mm[1] + rh * 0.5,
            );
            let p1 = map_top(
                c.port_center_mm[0] + rw * 0.5,
                c.port_center_mm[1] - rh * 0.5,
            );
            writeln!(
                overlay_svg,
                r##"<rect x="{:.3}" y="{:.3}" width="{:.3}" height="{:.3}" fill="none" stroke="#1e6b52" stroke-width="1.2" stroke-dasharray="4 3"/>"##,
                p0[0].min(p1[0]),
                p0[1].min(p1[1]),
                (p1[0] - p0[0]).abs(),
                (p1[1] - p0[1]).abs(),
            )?;
        } else if c.face == "front_x_min" {
            let p0 = map_front(
                c.port_center_mm[1] - rw * 0.5,
                c.port_center_mm[2] + rh * 0.5,
            );
            let p1 = map_front(
                c.port_center_mm[1] + rw * 0.5,
                c.port_center_mm[2] - rh * 0.5,
            );
            writeln!(
                overlay_svg,
                r##"<rect x="{:.3}" y="{:.3}" width="{:.3}" height="{:.3}" fill="none" stroke="#1e6b52" stroke-width="1.2" stroke-dasharray="4 3"/>"##,
                p0[0].min(p1[0]),
                p0[1].min(p1[1]),
                (p1[0] - p0[0]).abs(),
                (p1[1] - p0[1]).abs(),
            )?;
        }
    }
    for b in &spec.button_openings {
        let ctr = map_top(b.center_mm[0], b.center_mm[1]);
        let r_in = b.diameter_mm * 0.5 * (std::f64::consts::PI / 32.0).cos() * scale;
        writeln!(
            overlay_svg,
            r##"<circle cx="{:.3}" cy="{:.3}" r="{:.3}" fill="none" stroke="#1e6b52" stroke-width="1.2" stroke-dasharray="4 3"/>"##,
            ctr[0], ctr[1], r_in
        )?;
    }

    let bar_mm = 10.0_f64.powf((110.0 / scale).log10().floor());
    let bar_px = bar_mm * scale;

    // Build clearance finding rows from manifest + verified report
    let mut rows: Vec<(String, String, String, String, String)> = Vec::new();
    for c in &spec.connector_cutouts {
        let slack_w = (c.cutout_size_mm[0] - c.required_plug_clearance_mm[0]) * 0.5;
        let slack_h = (c.cutout_size_mm[1] - c.required_plug_clearance_mm[1]) * 0.5;
        rows.push((
            c.name.clone(),
            c.face.clone(),
            format!("{:.2} x {:.2}", c.cutout_size_mm[0], c.cutout_size_mm[1]),
            format!(
                "{:.2} x {:.2} (slack {:.2}/{:.2})",
                c.required_plug_clearance_mm[0], c.required_plug_clearance_mm[1], slack_w, slack_h
            ),
            "Clear (verifier pass)".to_string(),
        ));
    }
    for b in &spec.button_openings {
        let in_d = b.diameter_mm * (std::f64::consts::PI / 32.0).cos();
        rows.push((
            b.name.clone(),
            "top_z_max (round)".to_string(),
            format!("D={:.2}", b.diameter_mm),
            format!("32-gon inradius D={in_d:.3}"),
            "Clear (verifier pass)".to_string(),
        ));
    }

    let table_header_y = 438usize;
    let first_row_y = 466usize;
    let row_step = 26usize;
    let rows_end_y = first_row_y + rows.len().max(1) * row_step;
    let footer_rule_y = rows_end_y + 12;
    let disclaimer_y = footer_rule_y + 28;
    let first_digest_y = disclaimer_y + 32;
    let total_height = first_digest_y + digest_rows.len() * 24 + 24;

    let safe_name = xml_escape(&manifest.name);
    let safe_id = xml_escape(&manifest.project_id);
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {vw} {vh}" width="{vw}" height="{vh}" preserveAspectRatio="xMidYMid meet" font-family="sans-serif" fill="#183246" font-size="14" role="img" aria-labelledby="title desc">
<title id="title">{safe_name} | Enclosure STL inspection</title>
<desc id="desc">Orthographic top, front, and midplane section views from verified enclosure STL at uniform scale, with connector clearance findings and SHA-256 digests. Physical fit unknown.</desc>
<rect width="{vw}" height="{vh}" fill="#f8fafb"/>
<text x="36" y="40" font-size="22" font-weight="bold">{safe_name} / Enclosure inspection</text>
<text x="924" y="38" text-anchor="end" font-weight="bold">Physical fit unknown</text>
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
<text x="164" y="364">{bar_mm:.3} mm  /  uniform scale ({scale:.3} px/mm) across all three views  /  dashed green = required clearance</text>
<path d="M36 382H924" stroke="#acbec6"/>
<text x="36" y="408" font-size="15" font-weight="bold">Verified aperture clearance findings (from report.json, status=pass)</text>
<text x="36" y="{table_header_y}" font-weight="bold">Aperture</text><text x="190" y="{table_header_y}" font-weight="bold">Face</text><text x="355" y="{table_header_y}" font-weight="bold">Cutout (mm)</text><text x="505" y="{table_header_y}" font-weight="bold">Required clearance (mm)</text><text x="765" y="{table_header_y}" font-weight="bold">Report finding</text>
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

    for (i, (name, face, cutout_s, req_s, status)) in rows.iter().enumerate() {
        let y = first_row_y + i * row_step;
        writeln!(
            svg,
            r#"<g transform="translate(0 {y})"><text x="36">{}</text><text x="190">{}</text><text x="355">{}</text><text x="505">{}</text><text x="765">{}</text></g>"#,
            xml_escape(name),
            xml_escape(face),
            xml_escape(cutout_s),
            xml_escape(req_s),
            xml_escape(status)
        )?;
    }

    writeln!(
        svg,
        r##"<path d="M36 {footer_rule_y}H924" stroke="#acbec6"/>
<text x="36" y="{disclaimer_y}">Physical fit unknown. Verifier-bound STL/3MF wall clearance only; no printed fit, cable bend, or bench QA claimed.</text>"##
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
    Ok(svg)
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
        assert_eq!(
            svg,
            render(&ws)?,
            "enclosure card must be byte-deterministic"
        );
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
            assert!(
                svg.contains(&sha256_bytes(&bytes)),
                "missing SHA-256 for {rel}"
            );
        }

        // Verify all three orthographic views fit their panels at uniform scale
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

        // Top width == Section width (both X = 88 mm), Top height == Front width (both Y = 54 mm),
        // Front height == Section height (both Z = 32 mm).
        assert!(((top_b[2] - top_b[0]) - (sec_b[2] - sec_b[0])).abs() < 0.05);
        assert!(((top_b[3] - top_b[1]) - (front_b[2] - front_b[0])).abs() < 0.05);
        assert!(((front_b[3] - front_b[1]) - (sec_b[3] - sec_b[1])).abs() < 0.05);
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

        // 1) Stale manifest, STL, or 3MF must be refused
        for rel in [MANIFEST_FILENAME, "cad/enclosure.stl", "cad/enclosure.3mf"] {
            let p = ws.join(rel);
            let orig = fs::read(&p)?;
            fs::write(&p, b"stale")?;
            assert!(render(&ws).is_err(), "stale {rel} must fail");
            fs::write(&p, orig)?;
        }

        // 2) Failed report from an obstructed enclosure mesh must be refused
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
        fs::write(ws.join("cad/enclosure.3mf"), orig_3mf)?;

        // 3) Mismatched metadata, status, command, or mesh_stats must be refused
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

        // 4) Oversized file exceeds 4 MiB cap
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

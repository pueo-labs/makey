use crate::error::{MakeyError, MakeyResult};
use crate::sandbox::ProjectSandbox;
use crate::schema::{
    ButtonOpening, ConnectorCutout, Diagnostic, EvidenceReport, MechanicalSpec, ProjectManifest,
    Severity, ToolStatus, sha256_file,
};
use crate::temp::{sanitize_comment_text, xml_escape};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::Path;
use std::process::Command;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

const MAX_3MF_MODEL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_MESH_TRIANGLES: usize = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Triangle {
    pub v: [[f64; 3]; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeshStats {
    pub triangle_count: usize,
    pub min_mm: [f64; 3],
    pub max_mm: [f64; 3],
    pub size_mm: [f64; 3],
    pub signed_volume_mm3: f64,
    pub surface_area_mm2: f64,
    pub manifold_edges_ok: bool,
    pub non_manifold_edge_count: usize,
}

#[derive(Debug, Clone)]
pub struct ParsedMesh {
    pub triangles: Vec<Triangle>,
    pub stats: MeshStats,
}

fn valid_shell_dimensions(spec: &MechanicalSpec) -> bool {
    let t = spec.wall_thickness_mm;
    // Match the clamp bounds used by the connector and button generators.
    t.is_finite()
        && t > 0.0
        && spec
            .enclosure_outer_mm
            .iter()
            .all(|size| size.is_finite() && t + 0.2 < size - t - 0.2)
        && spec.connector_cutouts.iter().all(|c| {
            c.cutout_size_mm
                .iter()
                .chain(&c.required_plug_clearance_mm)
                .all(|value| value.is_finite() && *value > 0.0)
        })
        && spec
            .button_openings
            .iter()
            .all(|b| b.diameter_mm.is_finite() && b.diameter_mm > 0.0)
}

fn supported_face(face: &str) -> bool {
    matches!(
        face,
        "front_x_min" | "back_x_max" | "left_y_min" | "right_y_max" | "top_z_max"
    )
}

/// Generates watertight manifold enclosure triangles from `MechanicalSpec`.
/// Outer shell is `[0..W] x [0..D] x [0..H]` with wall thickness `t`, internal
/// cavity `[t..W-t] x [t..D-t] x [t..H-t]`, and real through-wall openings
/// punched for every `ConnectorCutout` and `ButtonOpening`.
/// Returns no triangles for invalid shell or aperture dimensions or unsupported faces.
pub fn generate_enclosure_triangles(spec: &MechanicalSpec) -> Vec<Triangle> {
    if !valid_shell_dimensions(spec)
        || spec
            .connector_cutouts
            .iter()
            .any(|c| !supported_face(&c.face))
    {
        return Vec::new();
    }
    let [w, d, h] = spec.enclosure_outer_mm;
    let t = spec.wall_thickness_mm;

    let mut xs = vec![0.0, t, (w - t).max(t + 0.5), w];
    let mut ys = vec![0.0, t, (d - t).max(t + 0.5), d];
    let mut zs = vec![0.0, t, (h - t).max(t + 0.5), h];

    let mut cutouts_boxes: Vec<[f64; 6]> = Vec::new();
    for c in &spec.connector_cutouts {
        let [cx, cy, cz] = c.cutout_center_mm;
        let [cw, ch] = c.cutout_size_mm;
        let bbox = match c.face.as_str() {
            "front_x_min" => [
                0.0,
                t,
                (cy - cw * 0.5).clamp(t + 0.2, d - t - 0.2),
                (cy + cw * 0.5).clamp(t + 0.2, d - t - 0.2),
                (cz - ch * 0.5).clamp(t + 0.2, h - t - 0.2),
                (cz + ch * 0.5).clamp(t + 0.2, h - t - 0.2),
            ],
            "back_x_max" => [
                w - t,
                w,
                (cy - cw * 0.5).clamp(t + 0.2, d - t - 0.2),
                (cy + cw * 0.5).clamp(t + 0.2, d - t - 0.2),
                (cz - ch * 0.5).clamp(t + 0.2, h - t - 0.2),
                (cz + ch * 0.5).clamp(t + 0.2, h - t - 0.2),
            ],
            "left_y_min" => [
                (cx - cw * 0.5).clamp(t + 0.2, w - t - 0.2),
                (cx + cw * 0.5).clamp(t + 0.2, w - t - 0.2),
                0.0,
                t,
                (cz - ch * 0.5).clamp(t + 0.2, h - t - 0.2),
                (cz + ch * 0.5).clamp(t + 0.2, h - t - 0.2),
            ],
            "right_y_max" => [
                (cx - cw * 0.5).clamp(t + 0.2, w - t - 0.2),
                (cx + cw * 0.5).clamp(t + 0.2, w - t - 0.2),
                d - t,
                d,
                (cz - ch * 0.5).clamp(t + 0.2, h - t - 0.2),
                (cz + ch * 0.5).clamp(t + 0.2, h - t - 0.2),
            ],
            "top_z_max" => [
                (cx - cw * 0.5).clamp(t + 0.2, w - t - 0.2),
                (cx + cw * 0.5).clamp(t + 0.2, w - t - 0.2),
                (cy - ch * 0.5).clamp(t + 0.2, d - t - 0.2),
                (cy + ch * 0.5).clamp(t + 0.2, d - t - 0.2),
                h - t,
                h,
            ],
            _ => continue,
        };
        if bbox[1] > bbox[0] + 0.1 && bbox[3] > bbox[2] + 0.1 && bbox[5] > bbox[4] + 0.1 {
            xs.extend_from_slice(&[bbox[0], bbox[1]]);
            ys.extend_from_slice(&[bbox[2], bbox[3]]);
            zs.extend_from_slice(&[bbox[4], bbox[5]]);
            cutouts_boxes.push(bbox);
        }
    }

    for btn in &spec.button_openings {
        let half = (btn.diameter_mm * 0.5).max(0.5);
        let bbox = [
            (btn.center_mm[0] - half).clamp(t + 0.2, w - t - 0.2),
            (btn.center_mm[0] + half).clamp(t + 0.2, w - t - 0.2),
            (btn.center_mm[1] - half).clamp(t + 0.2, d - t - 0.2),
            (btn.center_mm[1] + half).clamp(t + 0.2, d - t - 0.2),
            h - t,
            h,
        ];
        if bbox[1] > bbox[0] + 0.1 && bbox[3] > bbox[2] + 0.1 {
            xs.extend_from_slice(&[bbox[0], bbox[1]]);
            ys.extend_from_slice(&[bbox[2], bbox[3]]);
            zs.extend_from_slice(&[bbox[4], bbox[5]]);
            cutouts_boxes.push(bbox);
        }
    }

    dedup_sorted(&mut xs);
    dedup_sorted(&mut ys);
    dedup_sorted(&mut zs);

    let nx = xs.len().saturating_sub(1);
    let ny = ys.len().saturating_sub(1);
    let nz = zs.len().saturating_sub(1);
    let mut solid = vec![vec![vec![false; nz]; ny]; nx];

    for ix in 0..nx {
        let mx = 0.5 * (xs[ix] + xs[ix + 1]);
        for iy in 0..ny {
            let my = 0.5 * (ys[iy] + ys[iy + 1]);
            for iz in 0..nz {
                let mz = 0.5 * (zs[iz] + zs[iz + 1]);
                let in_cavity =
                    mx > t && mx < (w - t) && my > t && my < (d - t) && mz > t && mz < (h - t);
                let in_cutout = cutouts_boxes.iter().any(|b| {
                    mx > b[0] && mx < b[1] && my > b[2] && my < b[3] && mz > b[4] && mz < b[5]
                });
                solid[ix][iy][iz] = !in_cavity && !in_cutout;
            }
        }
    }

    emit_voxel_boundary(&xs, &ys, &zs, &solid)
}

/// Generates a printable split two-piece enclosure (`base_tray`, `stepped_lid`)
/// as two independent watertight manifold meshes derived from `MechanicalSpec`.
pub fn generate_two_piece_enclosure_triangles(
    spec: &MechanicalSpec,
) -> (Vec<Triangle>, Vec<Triangle>) {
    let [w, d, h] = spec.enclosure_outer_mm;
    let t = spec.wall_thickness_mm;
    let split_z = (h - t - 2.0).max(t + 4.0).min(h - t - 0.5);

    let xs_b = vec![0.0, t, (w - t).max(t + 0.5), w];
    let ys_b = vec![0.0, t, (d - t).max(t + 0.5), d];
    let zs_b = vec![0.0, t, split_z];
    let mut solid_b = vec![vec![vec![true; 2]; 3]; 3];
    solid_b[1][1][1] = false;
    let base_tris = emit_voxel_boundary(&xs_b, &ys_b, &zs_b, &solid_b);

    let lip_inset = t + 0.2;
    let lip_thick = (t * 0.6).max(1.0);
    let inner_lip_w = (w - 2.0 * (lip_inset + lip_thick)).max(2.0);
    let mut xs_l = vec![
        0.0,
        lip_inset,
        lip_inset + lip_thick,
        (lip_inset + lip_thick + inner_lip_w).min(w - lip_inset),
        w - lip_inset,
        w,
    ];
    let inner_lip_d = (d - 2.0 * (lip_inset + lip_thick)).max(2.0);
    let mut ys_l = vec![
        0.0,
        lip_inset,
        lip_inset + lip_thick,
        (lip_inset + lip_thick + inner_lip_d).min(d - lip_inset),
        d - lip_inset,
        d,
    ];
    let lid_h = (h - split_z).max(t + 1.0);
    let zs_l = vec![0.0, lid_h - t, lid_h];
    dedup_sorted(&mut xs_l);
    dedup_sorted(&mut ys_l);
    let nx = xs_l.len().saturating_sub(1);
    let ny = ys_l.len().saturating_sub(1);
    let mut solid_l = vec![vec![vec![false; 2]; ny]; nx];
    for ix in 0..nx {
        let mx = 0.5 * (xs_l[ix] + xs_l[ix + 1]);
        for iy in 0..ny {
            let my = 0.5 * (ys_l[iy] + ys_l[iy + 1]);
            solid_l[ix][iy][1] = true;
            let in_lip_ring = mx > lip_inset
                && mx < (w - lip_inset)
                && my > lip_inset
                && my < (d - lip_inset)
                && !(mx > (lip_inset + lip_thick)
                    && mx < (w - lip_inset - lip_thick)
                    && my > (lip_inset + lip_thick)
                    && my < (d - lip_inset - lip_thick));
            solid_l[ix][iy][0] = in_lip_ring;
        }
    }
    let lid_tris = emit_voxel_boundary(&xs_l, &ys_l, &zs_l, &solid_l);

    (base_tris, lid_tris)
}

pub fn emit_voxel_boundary(
    xs: &[f64],
    ys: &[f64],
    zs: &[f64],
    solid: &[Vec<Vec<bool>>],
) -> Vec<Triangle> {
    let nx = solid.len();
    let ny = solid[0].len();
    let nz = solid[0][0].len();
    let mut tris = Vec::new();

    for ix in 0..nx {
        let (x0, x1) = (xs[ix], xs[ix + 1]);
        for iy in 0..ny {
            let (y0, y1) = (ys[iy], ys[iy + 1]);
            for iz in 0..nz {
                if !solid[ix][iy][iz] {
                    continue;
                }
                let (z0, z1) = (zs[iz], zs[iz + 1]);

                if ix == 0 || !solid[ix - 1][iy][iz] {
                    push_quad(
                        &mut tris,
                        [x0, y0, z0],
                        [x0, y0, z1],
                        [x0, y1, z1],
                        [x0, y1, z0],
                    );
                }
                if ix + 1 == nx || !solid[ix + 1][iy][iz] {
                    push_quad(
                        &mut tris,
                        [x1, y0, z0],
                        [x1, y1, z0],
                        [x1, y1, z1],
                        [x1, y0, z1],
                    );
                }
                if iy == 0 || !solid[ix][iy - 1][iz] {
                    push_quad(
                        &mut tris,
                        [x0, y0, z0],
                        [x1, y0, z0],
                        [x1, y0, z1],
                        [x0, y0, z1],
                    );
                }
                if iy + 1 == ny || !solid[ix][iy + 1][iz] {
                    push_quad(
                        &mut tris,
                        [x0, y1, z0],
                        [x0, y1, z1],
                        [x1, y1, z1],
                        [x1, y1, z0],
                    );
                }
                if iz == 0 || !solid[ix][iy][iz - 1] {
                    push_quad(
                        &mut tris,
                        [x0, y0, z0],
                        [x0, y1, z0],
                        [x1, y1, z0],
                        [x1, y0, z0],
                    );
                }
                if iz + 1 == nz || !solid[ix][iy][iz + 1] {
                    push_quad(
                        &mut tris,
                        [x0, y0, z1],
                        [x1, y0, z1],
                        [x1, y1, z1],
                        [x0, y1, z1],
                    );
                }
            }
        }
    }
    tris
}

fn push_quad(tris: &mut Vec<Triangle>, a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) {
    tris.push(Triangle { v: [a, b, c] });
    tris.push(Triangle { v: [a, c, d] });
}

fn dedup_sorted(vals: &mut Vec<f64>) {
    vals.sort_by(|a, b| a.total_cmp(b));
    let mut clean: Vec<f64> = Vec::with_capacity(vals.len());
    for v in vals.drain(..) {
        if clean.last().map(|p| (v - p).abs() > 1e-4).unwrap_or(true) {
            clean.push((v * 10_000.0).round() / 10_000.0);
        }
    }
    *vals = clean;
}

/// Formats triangles as deterministic ASCII STL with LF line endings.
pub fn format_ascii_stl(name: &str, tris: &[Triangle]) -> String {
    use std::fmt::Write;
    let safe_name = sanitize_comment_text(name).replace(' ', "_");
    let mut out = format!("solid {safe_name}\n");
    for t in tris {
        let n = tri_normal(t);
        let _ = writeln!(out, "  facet normal {:.6} {:.6} {:.6}", n[0], n[1], n[2]);
        out.push_str("    outer loop\n");
        for v in &t.v {
            let _ = writeln!(out, "      vertex {:.4} {:.4} {:.4}", v[0], v[1], v[2]);
        }
        out.push_str("    endloop\n  endfacet\n");
    }
    let _ = writeln!(out, "endsolid {safe_name}");
    out
}

/// Packs triangles into a deterministic OPC-compliant `.3mf` archive.
pub fn build_3mf_bytes(name: &str, tris: &[Triangle]) -> MakeyResult<Vec<u8>> {
    use std::fmt::Write;
    let mut verts: Vec<[f64; 3]> = Vec::new();
    let mut vert_map: HashMap<[i64; 3], usize> = HashMap::new();
    let mut tri_idx: Vec<[usize; 3]> = Vec::with_capacity(tris.len());

    for t in tris {
        let mut idx = [0usize; 3];
        for (i, v) in t.v.iter().enumerate() {
            let q = [
                (v[0] * 10_000.0).round() as i64,
                (v[1] * 10_000.0).round() as i64,
                (v[2] * 10_000.0).round() as i64,
            ];
            let id = *vert_map.entry(q).or_insert_with(|| {
                let id = verts.len();
                verts.push(*v);
                id
            });
            idx[i] = id;
        }
        tri_idx.push(idx);
    }

    let mut model_xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n  <metadata name=\"Title\">",
    );
    model_xml.push_str(&xml_escape(name));
    model_xml.push_str("</metadata>\n  <resources>\n    <object id=\"1\" type=\"model\">\n      <mesh>\n        <vertices>\n");
    for v in &verts {
        let _ = writeln!(
            model_xml,
            "          <vertex x=\"{:.4}\" y=\"{:.4}\" z=\"{:.4}\" />",
            v[0], v[1], v[2]
        );
    }
    model_xml.push_str("        </vertices>\n        <triangles>\n");
    for t in &tri_idx {
        let _ = writeln!(
            model_xml,
            "          <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\" />",
            t[0], t[1], t[2]
        );
    }
    model_xml.push_str("        </triangles>\n      </mesh>\n    </object>\n  </resources>\n  <build>\n    <item objectid=\"1\" />\n  </build>\n</model>\n");

    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\n  <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\" />\n  <Default Extension=\"model\" ContentType=\"application/vnd.ms-package.3dmanufacturing-3dmodel+xml\" />\n</Types>\n";
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n  <Relationship Target=\"/3D/3dmodel.model\" Id=\"rel0\" Type=\"http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel\" />\n</Relationships>\n";

    let mut buf = std::io::Cursor::new(Vec::new());
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(
            DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0)
                .map_err(|e| MakeyError::InvalidInput(format!("zip date error: {e:?}")))?,
        )
        .unix_permissions(0o644);
    {
        let mut zw = ZipWriter::new(&mut buf);
        zw.start_file("3D/3dmodel.model", opts)
            .map_err(|e| MakeyError::ParseError(format!("3mf zip error: {e}")))?;
        zw.write_all(model_xml.as_bytes())?;
        zw.start_file("[Content_Types].xml", opts)
            .map_err(|e| MakeyError::ParseError(format!("3mf zip error: {e}")))?;
        zw.write_all(content_types.as_bytes())?;
        zw.start_file("_rels/.rels", opts)
            .map_err(|e| MakeyError::ParseError(format!("3mf zip error: {e}")))?;
        zw.write_all(rels.as_bytes())?;
        zw.finish()
            .map_err(|e| MakeyError::ParseError(format!("3mf finish error: {e}")))?;
    }
    Ok(buf.into_inner())
}

/// Generates synchronized CAD files and returns an `EvidenceReport` with digests.
pub fn sync_enclosure_report(sandbox: &ProjectSandbox) -> MakeyResult<EvidenceReport> {
    let (_, manifest) = crate::ledger::load_manifest(sandbox)?;
    sync_enclosure_artifacts(sandbox, &manifest)?;
    let mut report = EvidenceReport::new("sync-cad", sandbox.root_display(), manifest.revision);
    report.tool_versions = crate::doctor::probe_external_tools();
    for rel in [
        &manifest.artifacts.enclosure_scad,
        &manifest.artifacts.enclosure_freecad,
        &manifest.artifacts.enclosure_stl,
        &manifest.artifacts.enclosure_3mf,
    ]
    .into_iter()
    .flatten()
    {
        let p = sandbox.resolve_existing(Path::new(rel))?;
        report
            .artifact_digests
            .insert(rel.clone(), sha256_file(&p)?);
    }
    Ok(report)
}

/// Generates and writes synchronized `.scad`, `.py`, `.stl`, and `.3mf` enclosure
/// files for a project manifest inside `sandbox`.
pub fn sync_enclosure_artifacts(
    sandbox: &ProjectSandbox,
    manifest: &ProjectManifest,
) -> MakeyResult<()> {
    let tris = generate_enclosure_triangles(&manifest.mechanical);
    if tris.is_empty() {
        return Err(MakeyError::InvalidInput(
            "Cannot generate enclosure. Check wall clearance, opening dimensions and connector faces.".to_string(),
        ));
    }

    if let Some(rel) = &manifest.artifacts.enclosure_scad {
        let p = sandbox.resolve(Path::new(rel))?;
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(
            &p,
            format_openscad_enclosure(&manifest.name, &manifest.mechanical),
        )?;
    }
    if let Some(rel) = &manifest.artifacts.enclosure_freecad {
        let p = sandbox.resolve(Path::new(rel))?;
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(
            &p,
            format_freecad_script(&manifest.name, &manifest.mechanical),
        )?;
    }
    if let Some(rel) = &manifest.artifacts.enclosure_stl {
        let p = sandbox.resolve(Path::new(rel))?;
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&p, format_ascii_stl(&manifest.project_id, &tris))?;
    }
    if let Some(rel) = &manifest.artifacts.enclosure_3mf {
        let p = sandbox.resolve(Path::new(rel))?;
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&p, build_3mf_bytes(&manifest.project_id, &tris)?)?;
    }
    Ok(())
}

/// Generates editable OpenSCAD parametric enclosure source matching `MechanicalSpec`.
pub fn format_openscad_enclosure(project_name: &str, spec: &MechanicalSpec) -> String {
    use std::fmt::Write;
    let safe_name = sanitize_comment_text(project_name);
    let [w, d, h] = spec.enclosure_outer_mm;
    let t = spec.wall_thickness_mm;
    let split_z = (h - t - 2.0).max(t + 4.0).min(h - t - 0.5);
    let mut s = format!(
        "// Parametric enclosure for {safe_name}\n// Generated from makey.project.json; preserve user edits via diff/apply.\npart = \"assembly\"; // \"assembly\" | \"base\" | \"lid\"\nouter_w = {w:.2};\nouter_d = {d:.2};\nouter_h = {h:.2};\nwall = {t:.2};\nsplit_z = {split_z:.2};\n\nmodule enclosure_shell() {{\n  difference() {{\n    cube([outer_w, outer_d, outer_h]);\n    translate([wall, wall, wall])\n      cube([outer_w - 2*wall, outer_d - 2*wall, outer_h - 2*wall]);\n"
    );
    for c in &spec.connector_cutouts {
        let [cx, cy, cz] = c.cutout_center_mm;
        let [cw, ch] = c.cutout_size_mm;
        let cname = sanitize_comment_text(&c.name);
        let cface = sanitize_comment_text(&c.face);
        let _ = writeln!(s, "    // Cutout: {cname} ({cface})");
        match c.face.as_str() {
            "front_x_min" => {
                let _ = writeln!(
                    s,
                    "    translate([-0.5, {:.2}, {:.2}]) cube([wall + 1.0, {:.2}, {:.2}]);",
                    cy - cw * 0.5,
                    cz - ch * 0.5,
                    cw,
                    ch
                );
            }
            "back_x_max" => {
                let _ = writeln!(
                    s,
                    "    translate([outer_w - wall - 0.5, {:.2}, {:.2}]) cube([wall + 1.0, {:.2}, {:.2}]);",
                    cy - cw * 0.5,
                    cz - ch * 0.5,
                    cw,
                    ch
                );
            }
            "left_y_min" => {
                let _ = writeln!(
                    s,
                    "    translate([{:.2}, -0.5, {:.2}]) cube([{:.2}, wall + 1.0, {:.2}]);",
                    cx - cw * 0.5,
                    cz - ch * 0.5,
                    cw,
                    ch
                );
            }
            "right_y_max" => {
                let _ = writeln!(
                    s,
                    "    translate([{:.2}, outer_d - wall - 0.5, {:.2}]) cube([{:.2}, wall + 1.0, {:.2}]);",
                    cx - cw * 0.5,
                    cz - ch * 0.5,
                    cw,
                    ch
                );
            }
            "top_z_max" => {
                let _ = writeln!(
                    s,
                    "    translate([{:.2}, {:.2}, outer_h - wall - 0.5]) cube([{:.2}, {:.2}, wall + 1.0]);",
                    cx - cw * 0.5,
                    cy - ch * 0.5,
                    cw,
                    ch
                );
            }
            _ => {}
        }
    }
    for b in &spec.button_openings {
        let bname = sanitize_comment_text(&b.name);
        let _ = writeln!(
            s,
            "    // Button: {bname}\n    translate([{:.2}, {:.2}, outer_h - wall - 0.5]) cylinder(d={:.2}, h=wall + 1.0, $fn=32);",
            b.center_mm[0], b.center_mm[1], b.diameter_mm
        );
    }
    s.push_str("  }\n}\n\n");
    if !spec.mounting_bosses.is_empty() {
        s.push_str("module mounting_bosses() {\n");
        for boss in &spec.mounting_bosses {
            let bname = sanitize_comment_text(&boss.name);
            let _ = writeln!(
                s,
                "  // Boss: {bname}\n  translate([{:.2}, {:.2}, wall]) difference() {{\n    cylinder(d={:.2}, h=4.0, $fn=24);\n    cylinder(d={:.2}, h=4.5, $fn=24);\n  }}",
                boss.center_mm[0],
                boss.center_mm[1],
                boss.bore_diameter_mm + 2.4,
                boss.bore_diameter_mm
            );
        }
        s.push_str("}\n\n");
    }
    s.push_str("if (part == \"assembly\") {\n  enclosure_shell();\n");
    if !spec.mounting_bosses.is_empty() {
        s.push_str("  mounting_bosses();\n");
    }
    s.push_str("} else if (part == \"base\") {\n  intersection() {\n    enclosure_shell();\n    cube([outer_w, outer_d, split_z]);\n  }\n");
    if !spec.mounting_bosses.is_empty() {
        s.push_str("  mounting_bosses();\n");
    }
    s.push_str("} else if (part == \"lid\") {\n  intersection() {\n    enclosure_shell();\n    translate([0, 0, split_z]) cube([outer_w, outer_d, outer_h - split_z]);\n  }\n}\n");
    s
}

/// Generates editable FreeCAD headless Python script producing STEP/STL.
pub fn format_freecad_script(project_name: &str, spec: &MechanicalSpec) -> String {
    use std::fmt::Write;
    let safe_name = sanitize_comment_text(project_name);
    let [w, d, h] = spec.enclosure_outer_mm;
    let t = spec.wall_thickness_mm;
    let mut s = format!(
        "\"\"\"FreeCAD parametric enclosure script for {safe_name}.\"\"\"\nimport os\nimport FreeCAD\nimport Part\n\nOUTER_W = {w:.2}\nOUTER_D = {d:.2}\nOUTER_H = {h:.2}\nWALL = {t:.2}\n\nouter = Part.makeBox(OUTER_W, OUTER_D, OUTER_H)\ncavity = Part.makeBox(\n    OUTER_W - 2 * WALL,\n    OUTER_D - 2 * WALL,\n    OUTER_H - 2 * WALL,\n    FreeCAD.Vector(WALL, WALL, WALL),\n)\nbody = outer.cut(cavity)\n"
    );
    for c in &spec.connector_cutouts {
        let [cx, cy, cz] = c.cutout_center_mm;
        let [cw, ch] = c.cutout_size_mm;
        let cname = sanitize_comment_text(&c.name);
        let _ = writeln!(s, "# Cutout: {cname}");
        match c.face.as_str() {
            "front_x_min" => {
                let _ = writeln!(
                    s,
                    "body = body.cut(Part.makeBox(WALL + 1.0, {cw:.2}, {ch:.2}, FreeCAD.Vector(-0.5, {:.2}, {:.2})))",
                    cy - cw * 0.5,
                    cz - ch * 0.5
                );
            }
            "back_x_max" => {
                let _ = writeln!(
                    s,
                    "body = body.cut(Part.makeBox(WALL + 1.0, {cw:.2}, {ch:.2}, FreeCAD.Vector(OUTER_W - WALL - 0.5, {:.2}, {:.2})))",
                    cy - cw * 0.5,
                    cz - ch * 0.5
                );
            }
            "left_y_min" => {
                let _ = writeln!(
                    s,
                    "body = body.cut(Part.makeBox({cw:.2}, WALL + 1.0, {ch:.2}, FreeCAD.Vector({:.2}, -0.5, {:.2})))",
                    cx - cw * 0.5,
                    cz - ch * 0.5
                );
            }
            "right_y_max" => {
                let _ = writeln!(
                    s,
                    "body = body.cut(Part.makeBox({cw:.2}, WALL + 1.0, {ch:.2}, FreeCAD.Vector({:.2}, OUTER_D - WALL - 0.5, {:.2})))",
                    cx - cw * 0.5,
                    cz - ch * 0.5
                );
            }
            "top_z_max" => {
                let _ = writeln!(
                    s,
                    "body = body.cut(Part.makeBox({cw:.2}, {ch:.2}, WALL + 1.0, FreeCAD.Vector({:.2}, {:.2}, OUTER_H - WALL - 0.5)))",
                    cx - cw * 0.5,
                    cy - ch * 0.5
                );
            }
            _ => {}
        }
    }
    for b in &spec.button_openings {
        let bname = sanitize_comment_text(&b.name);
        let _ = writeln!(
            s,
            "# Button: {bname}\nbody = body.cut(Part.makeCylinder({:.2}, WALL + 1.0, FreeCAD.Vector({:.2}, {:.2}, OUTER_H - WALL - 0.5)))",
            b.diameter_mm * 0.5,
            b.center_mm[0],
            b.center_mm[1]
        );
    }
    s.push_str("step_out = os.environ.get(\"MAKEY_STEP_OUT\", \"enclosure.step\")\nbody.exportStep(step_out)\n");
    s
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepBounds {
    pub min_mm: [f64; 3],
    pub max_mm: [f64; 3],
    pub size_mm: [f64; 3],
    pub point_count: usize,
}

/// Extracts bounding extents from ISO-10303-21 `.step` / `.stp` CARTESIAN_POINT entities.
pub fn parse_step_bounds(path: &Path) -> MakeyResult<StepBounds> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_3MF_MODEL_BYTES {
        return Err(MakeyError::ParseError(format!(
            "STEP file exceeds {MAX_3MF_MODEL_BYTES} byte limit"
        )));
    }
    let text = std::fs::read_to_string(path)?;
    let upper = text.to_ascii_uppercase();
    if !upper.contains("ISO-10303-21") && !upper.contains("CARTESIAN_POINT") {
        return Err(MakeyError::ParseError(
            "invalid STEP file (missing ISO-10303-21 / CARTESIAN_POINT)".to_string(),
        ));
    }

    let mut min_mm = [f64::INFINITY; 3];
    let mut max_mm = [f64::NEG_INFINITY; 3];
    let mut point_count = 0usize;

    for stmt in text.split(';') {
        let up = stmt.to_ascii_uppercase();
        if let Some(cp_idx) = up.find("CARTESIAN_POINT") {
            let tail = &stmt[cp_idx..];
            if let Some(open) = tail.rfind('(')
                && let Some(rel_close) = tail[open + 1..].find(')')
            {
                let coords: Vec<f64> = tail[open + 1..open + 1 + rel_close]
                    .split(',')
                    .filter_map(|t| t.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .collect();
                if coords.len() == 3 {
                    for c in 0..3 {
                        min_mm[c] = min_mm[c].min(coords[c]);
                        max_mm[c] = max_mm[c].max(coords[c]);
                    }
                    point_count += 1;
                }
            }
        }
    }

    if point_count == 0 {
        return Err(MakeyError::ParseError(
            "STEP file contained zero CARTESIAN_POINT coordinates".to_string(),
        ));
    }

    Ok(StepBounds {
        min_mm,
        max_mm,
        size_mm: [
            max_mm[0] - min_mm[0],
            max_mm[1] - min_mm[1],
            max_mm[2] - min_mm[2],
        ],
        point_count,
    })
}

/// Optional external FreeCADCmd STEP export helper.
pub fn try_export_freecad_step(
    script_path: &Path,
    step_out: &Path,
    tools: &BTreeMap<String, ToolStatus>,
) -> Result<bool, String> {
    let Some(fc) = tools.get("freecadcmd") else {
        return Ok(false);
    };
    if !fc.installed {
        return Ok(false);
    }
    let bin = fc.binary_path.as_deref().unwrap_or("FreeCADCmd");
    let out = Command::new(bin)
        .arg(script_path)
        .env("MAKEY_STEP_OUT", step_out)
        .output()
        .map_err(|e| format!("FreeCADCmd invocation failed: {e}"))?;
    if out.status.success() && step_out.exists() {
        Ok(true)
    } else {
        Err(format!(
            "FreeCADCmd exited {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// Parses an ASCII/Binary STL, OPC 3MF, or Wavefront OBJ file into triangles + stats.
pub fn parse_mesh_file(path: &Path) -> MakeyResult<ParsedMesh> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bytes = std::fs::read(path)?;
    let triangles = match ext.as_str() {
        "3mf" => parse_3mf_bytes(&bytes)?,
        "stl" => parse_stl_bytes(&bytes)?,
        "obj" => parse_obj_bytes(&bytes)?,
        other => {
            return Err(MakeyError::InvalidInput(format!(
                "unsupported mesh extension '.{other}'"
            )));
        }
    };
    let stats = compute_mesh_stats(&triangles);
    Ok(ParsedMesh { triangles, stats })
}

/// Parses a Wavefront `.obj` mesh into triangles, fan-triangulating polygons.
pub fn parse_obj_bytes(bytes: &[u8]) -> MakeyResult<Vec<Triangle>> {
    if bytes.len() as u64 > MAX_3MF_MODEL_BYTES {
        return Err(MakeyError::ParseError(format!(
            "OBJ file exceeds {MAX_3MF_MODEL_BYTES} byte limit"
        )));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|e| MakeyError::ParseError(format!("invalid UTF-8 in OBJ: {e}")))?;
    let mut verts: Vec<[f64; 3]> = Vec::new();
    let mut tris: Vec<Triangle> = Vec::new();

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("v") => {
                let coords: Vec<f64> = parts
                    .take(3)
                    .filter_map(|t| t.parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .collect();
                if coords.len() == 3 {
                    verts.push([coords[0], coords[1], coords[2]]);
                }
            }
            Some("f") => {
                let mut face_idx = Vec::new();
                for tok in parts {
                    let Some(idx_str) = tok.split('/').next() else {
                        continue;
                    };
                    let Ok(raw_idx) = idx_str.parse::<isize>() else {
                        continue;
                    };
                    let resolved = if raw_idx > 0 {
                        (raw_idx - 1) as usize
                    } else if raw_idx < 0 {
                        let back = (-raw_idx) as usize;
                        verts.len().checked_sub(back).ok_or_else(|| {
                            MakeyError::ParseError("OBJ negative vertex index out of range".into())
                        })?
                    } else {
                        return Err(MakeyError::ParseError(
                            "OBJ vertex index 0 is invalid".to_string(),
                        ));
                    };
                    if resolved >= verts.len() {
                        return Err(MakeyError::ParseError(format!(
                            "OBJ vertex index {} out of range ({})",
                            resolved + 1,
                            verts.len()
                        )));
                    }
                    face_idx.push(resolved);
                }
                if face_idx.len() >= 3 {
                    for i in 1..(face_idx.len() - 1) {
                        if tris.len() >= MAX_MESH_TRIANGLES {
                            return Err(MakeyError::ParseError(format!(
                                "OBJ exceeds {MAX_MESH_TRIANGLES} triangles limit"
                            )));
                        }
                        tris.push(Triangle {
                            v: [
                                verts[face_idx[0]],
                                verts[face_idx[i]],
                                verts[face_idx[i + 1]],
                            ],
                        });
                    }
                }
            }
            _ => {}
        }
    }

    if tris.is_empty() {
        return Err(MakeyError::ParseError(
            "OBJ file contained zero valid triangles".to_string(),
        ));
    }
    Ok(tris)
}

pub fn parse_stl_bytes(bytes: &[u8]) -> MakeyResult<Vec<Triangle>> {
    let text = std::str::from_utf8(bytes);
    if let Ok(s) = text
        && s.trim_start().starts_with("solid")
        && s.contains("vertex")
    {
        return parse_ascii_stl(s);
    }
    parse_binary_stl(bytes)
}

fn parse_ascii_stl(s: &str) -> MakeyResult<Vec<Triangle>> {
    let mut tris = Vec::new();
    let mut verts: Vec<[f64; 3]> = Vec::new();
    for line in s.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("vertex ") {
            let nums: Vec<f64> = rest
                .split_whitespace()
                .filter_map(|t| t.parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .collect();
            if nums.len() == 3 {
                verts.push([nums[0], nums[1], nums[2]]);
                if verts.len() == 3 {
                    if tris.len() >= MAX_MESH_TRIANGLES {
                        return Err(MakeyError::ParseError(format!(
                            "ASCII STL exceeds {MAX_MESH_TRIANGLES} triangles limit"
                        )));
                    }
                    tris.push(Triangle {
                        v: [verts[0], verts[1], verts[2]],
                    });
                    verts.clear();
                }
            }
        }
    }
    if tris.is_empty() {
        return Err(MakeyError::ParseError(
            "ASCII STL contained zero triangles".to_string(),
        ));
    }
    Ok(tris)
}

fn parse_binary_stl(bytes: &[u8]) -> MakeyResult<Vec<Triangle>> {
    if bytes.len() < 84 {
        return Err(MakeyError::ParseError("binary STL truncated".to_string()));
    }
    let count = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    if count > MAX_MESH_TRIANGLES {
        return Err(MakeyError::ParseError(format!(
            "binary STL triangle count {count} exceeds limit {MAX_MESH_TRIANGLES}"
        )));
    }
    let expected = count
        .checked_mul(50)
        .and_then(|n| n.checked_add(84))
        .ok_or_else(|| MakeyError::ParseError("binary STL size overflow".to_string()))?;
    if bytes.len() < expected {
        return Err(MakeyError::ParseError(
            "binary STL shorter than declared triangle count".to_string(),
        ));
    }
    let mut tris = Vec::with_capacity(count);
    for i in 0..count {
        let base = 84 + i * 50;
        let mut v = [[0.0f64; 3]; 3];
        for (vi, dst) in v.iter_mut().enumerate() {
            let vbase = base + 12 + vi * 12;
            for (c, slot) in dst.iter_mut().enumerate() {
                let off = vbase + c * 4;
                *slot = f64::from(f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()));
            }
        }
        tris.push(Triangle { v });
    }
    Ok(tris)
}

fn parse_3mf_bytes(bytes: &[u8]) -> MakeyResult<Vec<Triangle>> {
    let cursor = std::io::Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor)
        .map_err(|e| MakeyError::ParseError(format!("invalid 3MF zip: {e}")))?;
    let mut model_xml = String::new();
    let mut found = false;
    for i in 0..archive.len() {
        let f = archive
            .by_index(i)
            .map_err(|e| MakeyError::ParseError(format!("3MF entry error: {e}")))?;
        if f.name().ends_with(".model") {
            if f.size() > MAX_3MF_MODEL_BYTES {
                return Err(MakeyError::ParseError(format!(
                    "3MF model entry exceeds {MAX_3MF_MODEL_BYTES} byte limit"
                )));
            }
            let mut limited = f.take(MAX_3MF_MODEL_BYTES + 1);
            limited.read_to_string(&mut model_xml)?;
            if model_xml.len() as u64 > MAX_3MF_MODEL_BYTES {
                return Err(MakeyError::ParseError(format!(
                    "decompressed 3MF model exceeds {MAX_3MF_MODEL_BYTES} byte limit"
                )));
            }
            found = true;
            break;
        }
    }
    if !found {
        return Err(MakeyError::ParseError("3MF missing .model XML".to_string()));
    }

    let mut verts: Vec<[f64; 3]> = Vec::new();
    let mut tris = Vec::new();
    for tag in model_xml.split('<') {
        if tag.starts_with("vertex ") {
            if let (Some(x), Some(y), Some(z)) = (
                xml_attr(tag, "x")
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite()),
                xml_attr(tag, "y")
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite()),
                xml_attr(tag, "z")
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| v.is_finite()),
            ) {
                verts.push([x, y, z]);
            }
        } else if tag.starts_with("triangle ")
            && let (Some(v1), Some(v2), Some(v3)) = (
                xml_attr(tag, "v1").and_then(|s| s.parse::<usize>().ok()),
                xml_attr(tag, "v2").and_then(|s| s.parse::<usize>().ok()),
                xml_attr(tag, "v3").and_then(|s| s.parse::<usize>().ok()),
            )
            && v1 < verts.len()
            && v2 < verts.len()
            && v3 < verts.len()
        {
            if tris.len() >= MAX_MESH_TRIANGLES {
                return Err(MakeyError::ParseError(format!(
                    "3MF triangle count exceeds {MAX_MESH_TRIANGLES} limit"
                )));
            }
            tris.push(Triangle {
                v: [verts[v1], verts[v2], verts[v3]],
            });
        }
    }
    if tris.is_empty() {
        return Err(MakeyError::ParseError(
            "3MF model contained zero triangles".to_string(),
        ));
    }
    Ok(tris)
}

fn xml_attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("{key}=\"");
    let idx = tag.find(&pat)?;
    let rest = &tag[idx + pat.len()..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

pub fn compute_mesh_stats(tris: &[Triangle]) -> MeshStats {
    if tris.is_empty() {
        return MeshStats {
            triangle_count: 0,
            min_mm: [0.0; 3],
            max_mm: [0.0; 3],
            size_mm: [0.0; 3],
            signed_volume_mm3: 0.0,
            surface_area_mm2: 0.0,
            manifold_edges_ok: false,
            non_manifold_edge_count: 0,
        };
    }

    let mut min_mm = [f64::INFINITY; 3];
    let mut max_mm = [f64::NEG_INFINITY; 3];
    let mut vol_sum = 0.0;
    let mut area_sum = 0.0;
    let mut half_edges: BTreeMap<([i64; 3], [i64; 3]), usize> = BTreeMap::new();
    let mut undirected_edges: BTreeMap<([i64; 3], [i64; 3]), usize> = BTreeMap::new();

    for t in tris {
        for v in &t.v {
            for c in 0..3 {
                min_mm[c] = min_mm[c].min(v[c]);
                max_mm[c] = max_mm[c].max(v[c]);
            }
        }
        let [a, b, c] = t.v;
        vol_sum += dot(a, cross(b, c)) / 6.0;
        let ab = sub(b, a);
        let ac = sub(c, a);
        let cr = cross(ab, ac);
        area_sum += 0.5 * (dot(cr, cr)).sqrt();

        let qa = quantize(a);
        let qb = quantize(b);
        let qc = quantize(c);
        for (u, v) in [(qa, qb), (qb, qc), (qc, qa)] {
            *half_edges.entry((u, v)).or_insert(0) += 1;
            let key = if u <= v { (u, v) } else { (v, u) };
            *undirected_edges.entry(key).or_insert(0) += 1;
        }
    }

    let non_manifold_edge_count = undirected_edges.values().filter(|&&cnt| cnt != 2).count()
        + half_edges
            .iter()
            .filter(|&((u, v), &cnt)| {
                cnt != 1 || half_edges.get(&(*v, *u)).copied().unwrap_or(0) != 1
            })
            .count();

    MeshStats {
        triangle_count: tris.len(),
        min_mm,
        max_mm,
        size_mm: [
            max_mm[0] - min_mm[0],
            max_mm[1] - min_mm[1],
            max_mm[2] - min_mm[2],
        ],
        signed_volume_mm3: vol_sum,
        surface_area_mm2: area_sum,
        manifold_edges_ok: non_manifold_edge_count == 0 && vol_sum > 0.0,
        non_manifold_edge_count,
    }
}

/// Runs mechanical verification against `MechanicalSpec` and STL/3MF meshes.
pub fn verify_cad(
    sandbox: &ProjectSandbox,
    manifest: &ProjectManifest,
    report: &mut EvidenceReport,
) -> MakeyResult<Option<MeshStats>> {
    let spec = &manifest.mechanical;
    let [bw, bd, bh] = spec.board_bbox_mm;
    let [ow, od, oh] = spec.enclosure_outer_mm;
    let t = spec.wall_thickness_mm;
    let margin = spec.clearance_margin_mm;

    let dims_valid = [bw, bd, bh, ow, od, oh, t]
        .iter()
        .all(|v| v.is_finite() && *v > 0.0)
        && margin.is_finite()
        && margin >= 0.0
        && spec.print_tolerance_mm.is_finite()
        && spec.print_tolerance_mm >= 0.0
        && spec.cnc_tolerance_mm.is_finite()
        && spec.cnc_tolerance_mm >= 0.0;
    if !dims_valid || !valid_shell_dimensions(spec) {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "CAD_INVALID_DIMENSION".to_string(),
            design_object: "mechanical".to_string(),
            message: "Invalid dimensions or insufficient space between enclosure walls."
                .to_string(),
            evidence: format!(
                "board={:?} outer={:?} wall={}",
                spec.board_bbox_mm, spec.enclosure_outer_mm, t
            ),
            remediation: "Provide strictly positive finite dimensions and non-negative margins."
                .to_string(),
        });
        return Ok(None);
    }

    if t < 1.2 {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "CAD_THIN_WALL".to_string(),
            design_object: "mechanical.wall_thickness_mm".to_string(),
            message: format!("Wall thickness {t:.2} mm is below 1.2 mm printable minimum."),
            evidence: format!("wall={t:.2}mm"),
            remediation: "Increase wall_thickness_mm to >= 1.6 mm.".to_string(),
        });
    }

    let inner = [ow - 2.0 * t, od - 2.0 * t, oh - 2.0 * t];
    if inner[0] < bw + 2.0 * margin || inner[1] < bd + 2.0 * margin || inner[2] < bh + margin {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "CAD_INSUFFICIENT_CAVITY_CLEARANCE".to_string(),
            design_object: "mechanical.enclosure_outer_mm".to_string(),
            message: format!(
                "Inner cavity [{:.2}, {:.2}, {:.2}] too small for board [{:.2}, {:.2}, {:.2}] + clearance {:.2} mm.",
                inner[0], inner[1], inner[2], bw, bd, bh, margin
            ),
            evidence: format!("inner={:?} board={:?}", inner, spec.board_bbox_mm),
            remediation: "Expand enclosure outer dimensions or reduce wall thickness.".to_string(),
        });
    }

    for boss in &spec.mounting_bosses {
        let err = ((boss.center_mm[0] - boss.board_hole_mm[0]).powi(2)
            + (boss.center_mm[1] - boss.board_hole_mm[1]).powi(2))
        .sqrt();
        if err > spec.print_tolerance_mm {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "CAD_BOSS_MISALIGNED".to_string(),
                design_object: boss.name.clone(),
                message: format!(
                    "Mounting boss '{}' deviates {:.2} mm from board hole (limit {:.2} mm).",
                    boss.name, err, spec.print_tolerance_mm
                ),
                evidence: format!("offset={err:.2}mm"),
                remediation: "Align mounting boss center with PCB hole coordinates.".to_string(),
            });
        }
    }

    for btn in &spec.button_openings {
        let err = ((btn.center_mm[0] - btn.target_switch_center_mm[0]).powi(2)
            + (btn.center_mm[1] - btn.target_switch_center_mm[1]).powi(2))
        .sqrt();
        if err > spec.print_tolerance_mm {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "CAD_BUTTON_MISALIGNED".to_string(),
                design_object: btn.name.clone(),
                message: format!(
                    "Button opening '{}' center deviates {:.2} mm from switch center.",
                    btn.name, err
                ),
                evidence: format!("offset={err:.2}mm"),
                remediation: "Center button aperture directly over PCB tactile switch.".to_string(),
            });
        }
    }

    if let Some(keepout) = &spec.antenna_keepout {
        let airgap = ((inner[0] - bw) * 0.5).max(0.0);
        if airgap < keepout.minimum_wall_clearance_mm {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "CAD_ANTENNA_KEEPOUT_VIOLATION".to_string(),
                design_object: keepout.name.clone(),
                message: format!(
                    "Antenna zone '{}' clearance {:.2} mm below minimum {:.2} mm.",
                    keepout.name, airgap, keepout.minimum_wall_clearance_mm
                ),
                evidence: format!("clearance={airgap:.2}mm"),
                remediation: "Leave adequate non-conductive airgap near PCB antenna.".to_string(),
            });
        }
    }

    // Check manifest geometry once, even if no mesh has been supplied.
    let ports: Vec<_> = spec
        .connector_cutouts
        .iter()
        .filter_map(|cutout| {
            verify_cutout_clearance(cutout, spec, report).map(|center| (cutout, center))
        })
        .collect();
    let mut primary_stats = None;
    for rel in [
        &manifest.artifacts.enclosure_stl,
        &manifest.artifacts.enclosure_3mf,
    ]
    .into_iter()
    .flatten()
    {
        let p = sandbox.resolve_existing(Path::new(rel))?;
        report.input_hashes.insert(rel.clone(), sha256_file(&p)?);
        let mesh = parse_mesh_file(&p)?;
        if !mesh.stats.manifold_edges_ok || mesh.stats.signed_volume_mm3 <= 0.0 {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "CAD_NON_MANIFOLD_OR_EMPTY".to_string(),
                design_object: rel.clone(),
                message: format!(
                    "Mesh '{rel}' is not watertight manifold (non_manifold_edges={}, vol={:.2}).",
                    mesh.stats.non_manifold_edge_count, mesh.stats.signed_volume_mm3
                ),
                evidence: format!("triangles={}", mesh.stats.triangle_count),
                remediation: "Re-export closed watertight manifold mesh.".to_string(),
            });
        }
        for axis in 0..3 {
            if (mesh.stats.size_mm[axis] - spec.enclosure_outer_mm[axis]).abs() > 0.5 {
                report.push_diag(Diagnostic {
                    severity: Severity::Error,
                    code: "CAD_BBOX_MISMATCH".to_string(),
                    design_object: rel.clone(),
                    message: format!(
                        "Mesh '{rel}' bounding size {:?} disagrees with enclosure_outer_mm {:?}.",
                        mesh.stats.size_mm, spec.enclosure_outer_mm
                    ),
                    evidence: format!("axis={axis}"),
                    remediation: "Re-generate enclosure mesh from canonical dimensions."
                        .to_string(),
                });
                break;
            }
        }
        for &(cutout, center) in &ports {
            verify_port_mesh_clearance(cutout, center, spec, &mesh, rel, report);
        }
        for btn in &spec.button_openings {
            verify_button_mesh_clearance(btn, spec, &mesh, rel, report);
        }
        primary_stats.get_or_insert(mesh.stats);
    }
    Ok(primary_stats)
}

fn verify_cutout_clearance(
    cutout: &ConnectorCutout,
    spec: &MechanicalSpec,
    report: &mut EvidenceReport,
) -> Option<[f64; 2]> {
    if !supported_face(&cutout.face) {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "CAD_UNSUPPORTED_FACE".to_string(),
            design_object: cutout.name.clone(),
            message: format!("Unknown connector face '{}'.", cutout.face),
            evidence: "No wall projection for this face".to_string(),
            remediation: "Choose front_x_min, back_x_max, left_y_min, right_y_max or top_z_max."
                .to_string(),
        });
        return None;
    }
    let [px, py, pz] = cutout.port_center_mm;
    let [cx, cy, cz] = cutout.cutout_center_mm;
    let [cw, ch] = cutout.cutout_size_mm;
    let [rw, rh] = cutout.required_plug_clearance_mm;

    let (u_err, v_err, u_port, v_port) = match cutout.face.as_str() {
        "front_x_min" | "back_x_max" => ((py - cy).abs(), (pz - cz).abs(), py, pz),
        "left_y_min" | "right_y_max" => ((px - cx).abs(), (pz - cz).abs(), px, pz),
        _ => ((px - cx).abs(), (py - cy).abs(), px, py),
    };
    let half_slack_u = (cw - rw) * 0.5 - spec.print_tolerance_mm;
    let half_slack_v = (ch - rh) * 0.5 - spec.print_tolerance_mm;

    if u_err > half_slack_u || v_err > half_slack_v || cw < rw || ch < rh {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "CAD_PORT_OBSTRUCTED".to_string(),
            design_object: cutout.name.clone(),
            message: format!(
                "Connector '{}' cutout centered at {:?} (size {:?}) obstructs port at {:?} (required plug clearance {:?}).",
                cutout.name, cutout.cutout_center_mm, cutout.cutout_size_mm, cutout.port_center_mm, cutout.required_plug_clearance_mm
            ),
            evidence: format!("center_offset=({u_err:.2}, {v_err:.2})mm, slack=({half_slack_u:.2}, {half_slack_v:.2})mm"),
            remediation: "Center cutout on port coordinates and enlarge aperture for cable boot + print tolerance.".to_string(),
        });
        return None;
    }
    Some([u_port, v_port])
}

fn verify_port_mesh_clearance(
    cutout: &ConnectorCutout,
    [u_port, v_port]: [f64; 2],
    spec: &MechanicalSpec,
    m: &ParsedMesh,
    path: &str,
    report: &mut EvidenceReport,
) {
    let [rw, rh] = cutout.required_plug_clearance_mm;
    let wall = spec.wall_thickness_mm;
    let samples_u = [u_port - rw * 0.35, u_port, u_port + rw * 0.35];
    let samples_v = [v_port - rh * 0.35, v_port, v_port + rh * 0.35];
    for &su in &samples_u {
        for &sv in &samples_v {
            if ray_hits_face_wall(
                &m.triangles,
                &cutout.face,
                su,
                sv,
                spec.enclosure_outer_mm,
                wall,
            ) {
                report.push_diag(Diagnostic {
                    severity: Severity::Error,
                    code: "CAD_PORT_OBSTRUCTED".to_string(),
                    design_object: cutout.name.clone(),
                    message: format!(
                        "Parsed 3D mesh obstructs port '{}' ({}) ray at ({su:.2}, {sv:.2}) mm.",
                        cutout.name, cutout.face
                    ),
                    evidence: format!("{path} wall triangle intersects plug corridor"),
                    remediation: "Re-export STL/3MF after fixing port cutout alignment."
                        .to_string(),
                });
                return;
            }
        }
    }
}

fn verify_button_mesh_clearance(
    btn: &ButtonOpening,
    spec: &MechanicalSpec,
    mesh: &ParsedMesh,
    path: &str,
    report: &mut EvidenceReport,
) {
    let r = (btn.diameter_mm * 0.5).max(0.5);
    let offset = r * 0.45;
    let samples = [
        (btn.center_mm[0], btn.center_mm[1]),
        (btn.center_mm[0] - offset, btn.center_mm[1]),
        (btn.center_mm[0] + offset, btn.center_mm[1]),
        (btn.center_mm[0], btn.center_mm[1] - offset),
        (btn.center_mm[0], btn.center_mm[1] + offset),
    ];
    for &(sx, sy) in &samples {
        if ray_hits_face_wall(
            &mesh.triangles,
            "top_z_max",
            sx,
            sy,
            spec.enclosure_outer_mm,
            spec.wall_thickness_mm,
        ) {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "CAD_BUTTON_OBSTRUCTED".to_string(),
                design_object: btn.name.clone(),
                message: format!(
                    "Parsed 3D mesh obstructs button aperture '{}' at ({sx:.2}, {sy:.2}) mm.",
                    btn.name
                ),
                evidence: format!("{path} top wall triangle intersects button corridor"),
                remediation: "Regenerate enclosure STL/3MF with matching button opening."
                    .to_string(),
            });
            return;
        }
    }
}

fn ray_hits_face_wall(
    tris: &[Triangle],
    face: &str,
    u: f64,
    v: f64,
    outer: [f64; 3],
    wall: f64,
) -> bool {
    let (origin, dir) = match face {
        "front_x_min" => ([-1.0, u, v], [1.0, 0.0, 0.0]),
        "back_x_max" => ([outer[0] + 1.0, u, v], [-1.0, 0.0, 0.0]),
        "left_y_min" => ([u, -1.0, v], [0.0, 1.0, 0.0]),
        "right_y_max" => ([u, outer[1] + 1.0, v], [0.0, -1.0, 0.0]),
        "top_z_max" => ([u, v, outer[2] + 1.0], [0.0, 0.0, -1.0]),
        _ => return false,
    };
    for tri in tris {
        if let Some(t) = ray_triangle_intersect(origin, dir, tri)
            && t > 0.5
            && t < 1.0 + wall + 0.5
        {
            return true;
        }
    }
    false
}

fn ray_triangle_intersect(orig: [f64; 3], dir: [f64; 3], tri: &Triangle) -> Option<f64> {
    let eps = 1e-7;
    let e1 = sub(tri.v[1], tri.v[0]);
    let e2 = sub(tri.v[2], tri.v[0]);
    let h = cross(dir, e2);
    let a = dot(e1, h);
    if a.abs() < eps {
        return None;
    }
    let f = 1.0 / a;
    let s = sub(orig, tri.v[0]);
    let u = f * dot(s, h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = f * dot(dir, q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = f * dot(e2, q);
    if t > eps { Some(t) } else { None }
}

fn tri_normal(t: &Triangle) -> [f64; 3] {
    let cr = cross(sub(t.v[1], t.v[0]), sub(t.v[2], t.v[0]));
    let len = dot(cr, cr).sqrt();
    if len < 1e-12 {
        [0.0, 0.0, 1.0]
    } else {
        [cr[0] / len, cr[1] / len, cr[2] / len]
    }
}

fn quantize(v: [f64; 3]) -> [i64; 3] {
    [
        (v[0] * 10_000.0).round() as i64,
        (v[1] * 10_000.0).round() as i64,
        (v[2] * 10_000.0).round() as i64,
    ]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::KeepoutZone;

    #[test]
    fn generated_enclosure_stl_and_3mf_are_watertight_manifold() {
        let spec = MechanicalSpec {
            board_bbox_mm: [51.8, 25.4, 13.0],
            enclosure_outer_mm: [62.0, 36.0, 26.0],
            wall_thickness_mm: 2.4,
            clearance_margin_mm: 0.4,
            connector_cutouts: vec![ConnectorCutout {
                name: "USB_C".to_string(),
                face: "front_x_min".to_string(),
                port_center_mm: [2.4, 18.0, 10.0],
                cutout_center_mm: [2.4, 18.0, 10.0],
                cutout_size_mm: [12.0, 7.0],
                required_plug_clearance_mm: [11.0, 6.2],
            }],
            button_openings: vec![],
            mounting_bosses: vec![],
            antenna_keepout: Some(KeepoutZone {
                name: "ANT".to_string(),
                bbox_xy_mm: [45.0, 2.0, 56.0, 23.4],
                requires_no_copper: true,
                minimum_wall_clearance_mm: 1.5,
            }),
            print_tolerance_mm: 0.25,
            cnc_tolerance_mm: 0.05,
        };
        let tris = generate_enclosure_triangles(&spec);
        let stl = format_ascii_stl("enclosure", &tris);
        let parsed_stl = parse_stl_bytes(stl.as_bytes()).unwrap();
        let stats_stl = compute_mesh_stats(&parsed_stl);
        assert!(stats_stl.manifold_edges_ok, "non-manifold: {:?}", stats_stl);
        assert!(stats_stl.signed_volume_mm3 > 1000.0);

        let bytes_3mf = build_3mf_bytes("enclosure", &tris).unwrap();
        let parsed_3mf = parse_3mf_bytes(&bytes_3mf).unwrap();
        let stats_3mf = compute_mesh_stats(&parsed_3mf);
        assert!(stats_3mf.manifold_edges_ok);
        assert_eq!(stats_stl.triangle_count, stats_3mf.triangle_count);

        let (base, lid) = generate_two_piece_enclosure_triangles(&spec);
        let base_stats = compute_mesh_stats(&base);
        let lid_stats = compute_mesh_stats(&lid);
        assert!(
            base_stats.manifold_edges_ok,
            "base non-manifold: {:?}",
            base_stats
        );
        assert!(
            lid_stats.manifold_edges_ok,
            "lid non-manifold: {:?}",
            lid_stats
        );
        assert!(base_stats.signed_volume_mm3 > 1000.0);
        assert!(lid_stats.signed_volume_mm3 > 1000.0);
    }

    #[test]
    fn parses_wavefront_obj_and_iso_step_bounds() {
        let obj = "v 0 0 0\nv 10 0 0\nv 10 10 0\nv 0 10 0\nf 1/1/1 2/2/1 3/3/1 4/4/1\n";
        let tris = parse_obj_bytes(obj.as_bytes()).unwrap();
        assert_eq!(tris.len(), 2);

        let tmp = crate::temp::ScopedTempDir::new("makey_step_test").unwrap();
        let step_p = tmp.path().join("part.step");
        std::fs::write(
            &step_p,
            "ISO-10303-21;\nDATA;\n#1=CARTESIAN_POINT('',(0.,0.,0.));\n#2=CARTESIAN_POINT('',(28.0,28.0,18.0));\nENDSEC;\nEND-ISO-10303-21;\n",
        )
        .unwrap();
        let b = parse_step_bounds(&step_p).unwrap();
        assert_eq!(b.point_count, 2);
        assert_eq!(b.size_mm, [28.0, 28.0, 18.0]);
    }
}

#[cfg(test)]
mod clearance_study;

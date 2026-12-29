//! Shared pure-Rust helpers for opt-in, digest-bound CAD inspection cards.
//!
//! All geometry projections operate directly on verified STL triangles or
//! explicit manifest dimensions. No external CAD renderer, GPU, or network
//! access is used, and no physical fit or printability claim is asserted.

use crate::cad::Triangle;
use crate::schema::MechanicalSpec;
use serde::Serialize;
use std::fmt::Write;

/// Axis-aligned SVG panel rectangle in SVG user units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl PanelRect {
    #[must_use]
    pub fn contains_bounds(&self, bounds: [f64; 4], tol: f64) -> bool {
        bounds[0] >= self.x - tol
            && bounds[1] >= self.y - tol
            && bounds[2] <= self.x + self.width + tol
            && bounds[3] <= self.y + self.height + tol
    }
}

/// Explicit provenance classification distinguishing observed values from
/// generator-derived values and unverified physical quantities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DimensionProvenance {
    Measured,
    Inferred,
    Unknown,
}

impl DimensionProvenance {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Measured => "Measured",
            Self::Inferred => "Inferred",
            Self::Unknown => "Unknown",
        }
    }
}

/// Result of projecting verified 3D mesh triangles into a restrained isometric SVG preview.
#[derive(Debug, Clone)]
pub struct IsometricProjection {
    pub svg_markup: String,
    pub bounds: [f64; 4],
    pub scale_px_per_mm: f64,
    pub visible_triangles: usize,
    pub total_triangles: usize,
}

/// Result of projecting an exploded known-geometry schematic for an enclosure.
#[derive(Debug, Clone)]
pub struct ExplodedSchematic {
    pub svg_markup: String,
    pub bounds: [f64; 4],
}

/// Escapes XML text content and attribute values for deterministic SVG output.
#[must_use]
pub fn xml_escape(input: &str) -> String {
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

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalize3(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = dot3(v, v).sqrt();
    if !len.is_finite() || len < 1e-12 {
        return None;
    }
    Some([v[0] / len, v[1] / len, v[2] / len])
}

/// Standard isometric basis looking from `(-X, -Y, +Z)` toward the origin so
/// `front_x_min`, `side_y_min`, and `top_z_max` are all front-facing.
fn isometric_basis() -> ([f64; 3], [f64; 3], [f64; 3]) {
    let inv_sqrt2 = std::f64::consts::FRAC_1_SQRT_2;
    let inv_sqrt3 = 1.0 / 3.0_f64.sqrt();
    let inv_sqrt6 = 1.0 / 6.0_f64.sqrt();
    let view_dir = [-inv_sqrt3, -inv_sqrt3, inv_sqrt3];
    let right = [inv_sqrt2, -inv_sqrt2, 0.0];
    let up = [inv_sqrt6, inv_sqrt6, 2.0 * inv_sqrt6];
    (right, up, view_dir)
}

fn project_iso_raw(p: [f64; 3]) -> [f64; 2] {
    let (right, up, _) = isometric_basis();
    [dot3(p, right), dot3(p, up)]
}

fn neutral_shade_hex(intensity: f64) -> String {
    let t = intensity.clamp(0.0, 1.0);
    // Restrained blueprint-slate range: #9cb4be (shadow) .. #e3eff3 (highlight).
    let r = (156.0 + t * (227.0 - 156.0)).round() as u8;
    let g = (180.0 + t * (239.0 - 180.0)).round() as u8;
    let b = (190.0 + t * (243.0 - 190.0)).round() as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Projects actual STL triangles into a backface-culled, painter-sorted, neutral
/// Lambert-shaded isometric SVG preview strictly fitted inside `panel`.
pub fn project_mesh_isometric(
    triangles: &[Triangle],
    panel: PanelRect,
    padding: f64,
) -> Result<IsometricProjection, String> {
    if triangles.is_empty() {
        return Err("Cannot project an empty mesh".to_string());
    }
    let avail_w = panel.width - 2.0 * padding;
    let avail_h = panel.height - 2.0 * padding;
    if !avail_w.is_finite() || !avail_h.is_finite() || avail_w <= 4.0 || avail_h <= 4.0 {
        return Err("Isometric panel dimensions are too small".to_string());
    }

    let (_, _, view_dir) = isometric_basis();
    let light_dir = normalize3([-0.45, -0.35, 0.82]).ok_or("Invalid light direction")?;

    let mut min_u = f64::INFINITY;
    let mut max_u = f64::NEG_INFINITY;
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;

    struct VisibleTri {
        uv: [[f64; 2]; 3],
        depth_key: i64,
        tie_key: [i64; 3],
        fill_hex: String,
    }

    let mut visible: Vec<VisibleTri> = Vec::new();
    for tri in triangles {
        let e1 = sub3(tri.v[1], tri.v[0]);
        let e2 = sub3(tri.v[2], tri.v[0]);
        let Some(normal) = normalize3(cross3(e1, e2)) else {
            continue;
        };
        if dot3(normal, view_dir) <= 1e-6 {
            continue;
        }
        let mut uv = [[0.0; 2]; 3];
        for (i, &pt) in tri.v.iter().enumerate() {
            let p2 = project_iso_raw(pt);
            if !p2[0].is_finite() || !p2[1].is_finite() {
                return Err("Non-finite mesh coordinate during isometric projection".to_string());
            }
            min_u = min_u.min(p2[0]);
            max_u = max_u.max(p2[0]);
            min_v = min_v.min(p2[1]);
            max_v = max_v.max(p2[1]);
            uv[i] = p2;
        }
        let centroid = [
            (tri.v[0][0] + tri.v[1][0] + tri.v[2][0]) / 3.0,
            (tri.v[0][1] + tri.v[1][1] + tri.v[2][1]) / 3.0,
            (tri.v[0][2] + tri.v[1][2] + tri.v[2][2]) / 3.0,
        ];
        // Larger dot(centroid, view_dir) is closer to the camera, so sort ascending
        // for painter's order (farther triangles first).
        let depth_key = (dot3(centroid, view_dir) * 100_000.0).round() as i64;
        let tie_key = [
            (centroid[0] * 10_000.0).round() as i64,
            (centroid[1] * 10_000.0).round() as i64,
            (centroid[2] * 10_000.0).round() as i64,
        ];
        let lambert = dot3(normal, light_dir).max(0.0);
        let fill_hex = neutral_shade_hex(0.18 + 0.82 * lambert);
        visible.push(VisibleTri {
            uv,
            depth_key,
            tie_key,
            fill_hex,
        });
    }

    if visible.is_empty() {
        return Err("No front-facing triangles found for isometric projection".to_string());
    }

    let span_u = (max_u - min_u).max(1e-6);
    let span_v = (max_v - min_v).max(1e-6);
    let scale = (avail_w / span_u).min(avail_h / span_v);
    if !scale.is_finite() || scale <= 0.0 {
        return Err("Degenerate isometric projection scale".to_string());
    }

    visible.sort_by_key(|t| (t.depth_key, t.tie_key));

    let cx = panel.x + panel.width * 0.5;
    let cy = panel.y + panel.height * 0.5;
    let mid_u = 0.5 * (min_u + max_u);
    let mid_v = 0.5 * (min_v + max_v);

    let mut out = String::new();
    let mut b_min_x = f64::INFINITY;
    let mut b_min_y = f64::INFINITY;
    let mut b_max_x = f64::NEG_INFINITY;
    let mut b_max_y = f64::NEG_INFINITY;

    for tri in &visible {
        let mut pts = [[0.0; 2]; 3];
        for (i, p) in tri.uv.iter().enumerate() {
            let sx = cx + (p[0] - mid_u) * scale;
            let sy = cy - (p[1] - mid_v) * scale;
            b_min_x = b_min_x.min(sx);
            b_max_x = b_max_x.max(sx);
            b_min_y = b_min_y.min(sy);
            b_max_y = b_max_y.max(sy);
            pts[i] = [sx, sy];
        }
        let _ = writeln!(
            out,
            r##"<path d="M{:.3} {:.3}L{:.3} {:.3}L{:.3} {:.3}Z" fill="{}" stroke="#415c6d" stroke-width="0.45" stroke-linejoin="round"/>"##,
            pts[0][0], pts[0][1], pts[1][0], pts[1][1], pts[2][0], pts[2][1], tri.fill_hex
        );
    }

    Ok(IsometricProjection {
        svg_markup: out,
        bounds: [b_min_x, b_min_y, b_max_x, b_max_y],
        scale_px_per_mm: scale,
        visible_triangles: visible.len(),
        total_triangles: triangles.len(),
    })
}

/// Renders an exploded isometric schematic strictly from known manifest dimensions:
/// top shell envelope, carrier PCB bounding box (+ optional RF antenna keepout),
/// and base shell floor, linked by dashed vertical alignment axes.
pub fn render_exploded_schematic_svg(
    spec: &MechanicalSpec,
    panel: PanelRect,
    padding: f64,
) -> Result<ExplodedSchematic, String> {
    let [ow, od, oh] = spec.enclosure_outer_mm;
    let [bw, bd, _bh] = spec.board_bbox_mm;
    let wall = spec.wall_thickness_mm;
    if ![ow, od, oh, bw, bd, wall]
        .iter()
        .all(|v| v.is_finite() && *v > 0.0)
    {
        return Err("Invalid enclosure or board dimensions for exploded schematic".to_string());
    }

    let z_gap = (oh * 0.65).max(16.0);
    let z_base = 0.0;
    let z_pcb = z_gap;
    let z_top = 2.0 * z_gap;

    let pcb_x0 = (ow - bw) * 0.5;
    let pcb_y0 = (od - bd) * 0.5;
    let pcb_x1 = pcb_x0 + bw;
    let pcb_y1 = pcb_y0 + bd;

    let rect_3d = |x0: f64, y0: f64, x1: f64, y1: f64, z: f64| -> [[f64; 3]; 4] {
        [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]]
    };

    let base_loop = rect_3d(0.0, 0.0, ow, od, z_base);
    let pcb_loop = rect_3d(pcb_x0, pcb_y0, pcb_x1, pcb_y1, z_pcb);
    let top_loop = rect_3d(0.0, 0.0, ow, od, z_top);
    let inner_top_loop = rect_3d(wall, wall, ow - wall, od - wall, z_top);

    let mut raw_pts: Vec<[f64; 2]> = Vec::new();
    for lp in [&base_loop, &pcb_loop, &top_loop, &inner_top_loop] {
        for &pt in lp {
            raw_pts.push(project_iso_raw(pt));
        }
    }
    let min_u = raw_pts.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let max_u = raw_pts
        .iter()
        .map(|p| p[0])
        .fold(f64::NEG_INFINITY, f64::max);
    let min_v = raw_pts.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let max_v = raw_pts
        .iter()
        .map(|p| p[1])
        .fold(f64::NEG_INFINITY, f64::max);

    let avail_w = (panel.width - 2.0 * padding).max(10.0);
    let avail_h = (panel.height - 2.0 * padding).max(10.0);
    let scale = (avail_w / (max_u - min_u).max(1e-6)).min(avail_h / (max_v - min_v).max(1e-6));
    let cx = panel.x + panel.width * 0.5;
    let cy = panel.y + panel.height * 0.5;
    let mid_u = 0.5 * (min_u + max_u);
    let mid_v = 0.5 * (min_v + max_v);

    let map_pt = |pt: [f64; 3]| -> [f64; 2] {
        let p2 = project_iso_raw(pt);
        [cx + (p2[0] - mid_u) * scale, cy - (p2[1] - mid_v) * scale]
    };

    let mut bounds = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let track_pt = |b: &mut [f64; 4], p: [f64; 2]| -> [f64; 2] {
        b[0] = b[0].min(p[0]);
        b[1] = b[1].min(p[1]);
        b[2] = b[2].max(p[0]);
        b[3] = b[3].max(p[1]);
        p
    };
    let format_quad = |b: &mut [f64; 4], loop3: [[f64; 3]; 4]| -> String {
        let p0 = track_pt(b, map_pt(loop3[0]));
        let p1 = track_pt(b, map_pt(loop3[1]));
        let p2 = track_pt(b, map_pt(loop3[2]));
        let p3 = track_pt(b, map_pt(loop3[3]));
        format!(
            "M{:.3} {:.3}L{:.3} {:.3}L{:.3} {:.3}L{:.3} {:.3}Z",
            p0[0], p0[1], p1[0], p1[1], p2[0], p2[1], p3[0], p3[1]
        )
    };

    let base_d = format_quad(&mut bounds, base_loop);
    let pcb_d = format_quad(&mut bounds, pcb_loop);
    let top_d = format_quad(&mut bounds, top_loop);
    let inner_d = format_quad(&mut bounds, inner_top_loop);

    let mut out = String::new();
    // Vertical alignment guides at the four outer shell corners.
    for (x, y) in [(0.0, 0.0), (ow, 0.0), (ow, od), (0.0, od)] {
        let p0 = track_pt(&mut bounds, map_pt([x, y, z_base]));
        let p1 = track_pt(&mut bounds, map_pt([x, y, z_top]));
        let _ = writeln!(
            out,
            r##"<path d="M{:.3} {:.3}L{:.3} {:.3}" stroke="#9db2bd" stroke-width="1" stroke-dasharray="4 4"/>"##,
            p0[0], p0[1], p1[0], p1[1]
        );
    }

    // 1. Base shell floor
    let _ = writeln!(
        out,
        r##"<path d="{base_d}" fill="#dfe9ed" stroke="#183246" stroke-width="1.3"/>"##
    );
    // 2. Carrier PCB bounding box
    let _ = writeln!(
        out,
        r##"<path d="{pcb_d}" fill="#cbe1d8" stroke="#1e6b52" stroke-width="1.4"/>"##
    );
    // Optional RF antenna keepout region on PCB layer
    if let Some(rf) = &spec.antenna_keepout {
        let [rx0, ry0, rx1, ry1] = rf.bbox_xy_mm;
        if rx1 > rx0 && ry1 > ry0 {
            let kx0 = (pcb_x0 + rx0).clamp(pcb_x0, pcb_x1);
            let ky0 = (pcb_y0 + ry0).clamp(pcb_y0, pcb_y1);
            let kx1 = (pcb_x0 + rx1).clamp(pcb_x0, pcb_x1);
            let ky1 = (pcb_y0 + ry1).clamp(pcb_y0, pcb_y1);
            if kx1 > kx0 && ky1 > ky0 {
                let rf_d = format_quad(&mut bounds, rect_3d(kx0, ky0, kx1, ky1, z_pcb));
                let _ = writeln!(
                    out,
                    r##"<path d="{rf_d}" fill="none" stroke="#8a4b08" stroke-width="1.2" stroke-dasharray="3 2"/>"##
                );
            }
        }
    }
    // 3. Top shell envelope + inner wall perimeter
    let _ = writeln!(
        out,
        r##"<path d="{top_d}" fill="#d2e8e8" fill-opacity="0.88" stroke="#183246" stroke-width="1.4"/>"##
    );
    let _ = writeln!(
        out,
        r##"<path d="{inner_d}" fill="none" stroke="#466375" stroke-width="1.0" stroke-dasharray="3 3"/>"##
    );

    // Top-face cutout footprints on the top shell plane
    for c in &spec.connector_cutouts {
        if c.face == "top_z_max" {
            let [cw, ch] = c.cutout_size_mm;
            let cx0 = c.cutout_center_mm[0] - cw * 0.5;
            let cy0 = c.cutout_center_mm[1] - ch * 0.5;
            let cut_d = format_quad(&mut bounds, rect_3d(cx0, cy0, cx0 + cw, cy0 + ch, z_top));
            let _ = writeln!(
                out,
                r##"<path d="{cut_d}" fill="#f8fafb" stroke="#1e6b52" stroke-width="1.1"/>"##
            );
        }
    }

    // Mounting boss alignment axes between base and PCB
    for boss in &spec.mounting_bosses {
        let p0 = track_pt(
            &mut bounds,
            map_pt([boss.center_mm[0], boss.center_mm[1], z_base]),
        );
        let p1 = track_pt(
            &mut bounds,
            map_pt([boss.board_hole_mm[0], boss.board_hole_mm[1], z_pcb]),
        );
        let _ = writeln!(
            out,
            r##"<path d="M{:.3} {:.3}L{:.3} {:.3}" stroke="#306775" stroke-width="1.0" stroke-dasharray="2 2"/>"##,
            p0[0], p0[1], p1[0], p1[1]
        );
    }

    Ok(ExplodedSchematic {
        svg_markup: out,
        bounds,
    })
}

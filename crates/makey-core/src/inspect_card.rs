//! Shared pure-Rust helpers for opt-in, digest-bound CAD inspection cards.
//!
//! All geometry projections operate directly on verified STL triangles or
//! explicit manifest dimensions. No external CAD renderer, GPU, or network
//! access is used, and no physical fit or printability claim is asserted.

use crate::cad::{Triangle, compute_mesh_stats};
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

/// Default overhang angle threshold from vertical (+Z build axis), in degrees.
pub const DEFAULT_OVERHANG_THRESHOLD_DEG: f64 = 45.0;

/// Downward-facing overhang facet analysis derived directly from STL normals
/// assuming a +Z build orientation.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OverhangAnalysis {
    pub threshold_deg: f64,
    pub elevated_downward_triangles: usize,
    pub overhang_triangle_count: usize,
    pub overhang_area_mm2: f64,
    pub overhang_area_ratio: f64,
    pub max_overhang_angle_deg: f64,
    pub provenance: DimensionProvenance,
    pub note: String,
}

/// Explicit mass record preventing unverified material or infill assumptions.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MassEstimate {
    pub grams: Option<f64>,
    pub material: Option<String>,
    pub provenance: DimensionProvenance,
    pub note: String,
}

impl MassEstimate {
    #[must_use]
    pub fn unknown() -> Self {
        Self {
            grams: None,
            material: None,
            provenance: DimensionProvenance::Unknown,
            note: "Material density and infill are not bound in CAD artifacts; see opt-in makey preview for filament estimates.".to_string(),
        }
    }
}

/// Truthful geometric metrics computed directly from verified STL triangles.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MeshInspectionMetrics {
    pub triangle_count: usize,
    pub bbox_min_mm: [f64; 3],
    pub bbox_max_mm: [f64; 3],
    pub bbox_size_mm: [f64; 3],
    pub signed_volume_mm3: f64,
    pub signed_volume_cm3: f64,
    pub surface_area_mm2: f64,
    pub manifold_edges_ok: bool,
    pub non_manifold_edge_count: usize,
    pub overhang: OverhangAnalysis,
    pub mass: MassEstimate,
}

/// Computes bounding box, watertight volume, surface area, overhang geometry,
/// and explicit unknown-mass status directly from verified STL triangles.
pub fn compute_mesh_inspection_metrics(
    triangles: &[Triangle],
    overhang_threshold_deg: f64,
) -> Result<MeshInspectionMetrics, String> {
    if triangles.is_empty() {
        return Err("Cannot compute inspection metrics for an empty mesh".to_string());
    }
    if !overhang_threshold_deg.is_finite() || !(0.0..90.0).contains(&overhang_threshold_deg) {
        return Err(format!(
            "overhang_threshold_deg {overhang_threshold_deg} must be finite and within [0, 90)"
        ));
    }
    for tri in triangles {
        for pt in &tri.v {
            if !pt.iter().all(|c| c.is_finite()) {
                return Err("Non-finite mesh coordinate during geometry inspection".to_string());
            }
        }
    }

    let stats = compute_mesh_stats(triangles);
    let min_z = stats.min_mm[2];
    let mut elevated_downward_triangles = 0usize;
    let mut overhang_triangle_count = 0usize;
    let mut overhang_area_mm2 = 0.0f64;
    let mut max_overhang_angle_deg = 0.0f64;

    for tri in triangles {
        let e1 = sub3(tri.v[1], tri.v[0]);
        let e2 = sub3(tri.v[2], tri.v[0]);
        let cr = cross3(e1, e2);
        let cr_len = dot3(cr, cr).sqrt();
        if !cr_len.is_finite() || cr_len < 1e-12 {
            continue;
        }
        // Bottom facets resting on the build plate (z == min_z) are bed-supported.
        if tri.v.iter().all(|v| (v[2] - min_z).abs() <= 1e-3) {
            continue;
        }
        let nz = cr[2] / cr_len;
        if nz < -1e-6 {
            elevated_downward_triangles += 1;
            // Overhang angle measured from vertical (+Z): 0 deg = vertical wall,
            // 45 deg = 45-degree slope, 90 deg = horizontal downward-facing ceiling.
            let angle_deg = (-nz).clamp(0.0, 1.0).asin().to_degrees();
            if angle_deg > max_overhang_angle_deg {
                max_overhang_angle_deg = angle_deg;
            }
            if angle_deg > overhang_threshold_deg + 1e-6 {
                overhang_triangle_count += 1;
                overhang_area_mm2 += 0.5 * cr_len;
            }
        }
    }

    let overhang_area_ratio = if stats.surface_area_mm2 > 0.0 {
        (overhang_area_mm2 / stats.surface_area_mm2).clamp(0.0, 1.0)
    } else {
        0.0
    };

    Ok(MeshInspectionMetrics {
        triangle_count: stats.triangle_count,
        bbox_min_mm: stats.min_mm,
        bbox_max_mm: stats.max_mm,
        bbox_size_mm: stats.size_mm,
        signed_volume_mm3: stats.signed_volume_mm3,
        signed_volume_cm3: stats.signed_volume_mm3 / 1000.0,
        surface_area_mm2: stats.surface_area_mm2,
        manifold_edges_ok: stats.manifold_edges_ok,
        non_manifold_edge_count: stats.non_manifold_edge_count,
        overhang: OverhangAnalysis {
            threshold_deg: overhang_threshold_deg,
            elevated_downward_triangles,
            overhang_triangle_count,
            overhang_area_mm2,
            overhang_area_ratio,
            max_overhang_angle_deg,
            provenance: DimensionProvenance::Inferred,
            note: "Derived from STL facet normals assuming +Z build orientation; support need depends on slicer orientation and cooling (unknown).".to_string(),
        },
        mass: MassEstimate::unknown(),
    })
}

/// Measured shell wall thicknesses extracted directly from interior cavity
/// planes of an axis-aligned hollow enclosure STL.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EnclosureWallMeasurements {
    pub nominal_wall_mm: f64,
    pub measured_x_min_wall_mm: Option<f64>,
    pub measured_x_max_wall_mm: Option<f64>,
    pub measured_y_min_wall_mm: Option<f64>,
    pub measured_y_max_wall_mm: Option<f64>,
    pub measured_z_min_wall_mm: Option<f64>,
    pub measured_z_max_wall_mm: Option<f64>,
    pub min_measured_wall_mm: Option<f64>,
    pub max_wall_deviation_mm: Option<f64>,
    pub provenance: DimensionProvenance,
}

/// Inspects inward-facing axis-aligned interior planes in an enclosure STL to
/// measure wall thicknesses along all six faces without fabricating values for
/// non-hollow or non-axis-aligned meshes.
#[must_use]
pub fn measure_enclosure_walls_from_stl(
    triangles: &[Triangle],
    nominal_wall_mm: f64,
) -> EnclosureWallMeasurements {
    if triangles.is_empty()
        || triangles
            .iter()
            .any(|t| t.v.iter().any(|p| !p.iter().all(|c| c.is_finite())))
    {
        return EnclosureWallMeasurements {
            nominal_wall_mm,
            measured_x_min_wall_mm: None,
            measured_x_max_wall_mm: None,
            measured_y_min_wall_mm: None,
            measured_y_max_wall_mm: None,
            measured_z_min_wall_mm: None,
            measured_z_max_wall_mm: None,
            min_measured_wall_mm: None,
            max_wall_deviation_mm: None,
            provenance: DimensionProvenance::Unknown,
        };
    }

    let stats = compute_mesh_stats(triangles);
    let min_mm = stats.min_mm;
    let max_mm = stats.max_mm;
    let mid = [
        0.5 * (min_mm[0] + max_mm[0]),
        0.5 * (min_mm[1] + max_mm[1]),
        0.5 * (min_mm[2] + max_mm[2]),
    ];

    let mut inner_low: [Option<f64>; 3] = [None; 3];
    let mut inner_high: [Option<f64>; 3] = [None; 3];

    for tri in triangles {
        let e1 = sub3(tri.v[1], tri.v[0]);
        let e2 = sub3(tri.v[2], tri.v[0]);
        let Some(n) = normalize3(cross3(e1, e2)) else {
            continue;
        };
        for axis in 0..3 {
            let v0 = tri.v[0][axis];
            if (tri.v[1][axis] - v0).abs() > 1e-3 || (tri.v[2][axis] - v0).abs() > 1e-3 {
                continue;
            }
            if n[axis] > 0.999 && v0 > min_mm[axis] + 1e-3 && v0 < mid[axis] {
                inner_low[axis] = Some(match inner_low[axis] {
                    Some(prev) => prev.min(v0),
                    None => v0,
                });
            } else if n[axis] < -0.999 && v0 < max_mm[axis] - 1e-3 && v0 > mid[axis] {
                inner_high[axis] = Some(match inner_high[axis] {
                    Some(prev) => prev.max(v0),
                    None => v0,
                });
            }
        }
    }

    let measured = [
        inner_low[0].map(|x| x - min_mm[0]),
        inner_high[0].map(|x| max_mm[0] - x),
        inner_low[1].map(|y| y - min_mm[1]),
        inner_high[1].map(|y| max_mm[1] - y),
        inner_low[2].map(|z| z - min_mm[2]),
        inner_high[2].map(|z| max_mm[2] - z),
    ];
    let present: Vec<f64> = measured.into_iter().flatten().collect();
    let min_measured_wall_mm = present.iter().copied().reduce(f64::min);
    let max_wall_deviation_mm = present
        .iter()
        .map(|w| (w - nominal_wall_mm).abs())
        .reduce(f64::max);
    let provenance = match present.len() {
        6 => DimensionProvenance::Measured,
        0 => DimensionProvenance::Unknown,
        _ => DimensionProvenance::Inferred,
    };

    EnclosureWallMeasurements {
        nominal_wall_mm,
        measured_x_min_wall_mm: measured[0],
        measured_x_max_wall_mm: measured[1],
        measured_y_min_wall_mm: measured[2],
        measured_y_max_wall_mm: measured[3],
        measured_z_min_wall_mm: measured[4],
        measured_z_max_wall_mm: measured[5],
        min_measured_wall_mm,
        max_wall_deviation_mm,
        provenance,
    }
}

/// Key-value metric row for companion Markdown and offline HTML inspection cards.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CardKeyValue {
    pub label: String,
    pub value: String,
    pub provenance: DimensionProvenance,
}

/// Structured table section for companion Markdown and offline HTML inspection cards.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CardTable {
    pub title: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// Bound artifact digest row embedded in companion inspection cards.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CardDigest {
    pub label: String,
    pub path: String,
    pub sha256: String,
}

/// Shared structured representation for offline Markdown and self-contained HTML
/// companion inspection cards.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CardDocument {
    pub title: String,
    pub subtitle: String,
    pub status_banner: String,
    pub is_failure: bool,
    pub summary_items: Vec<CardKeyValue>,
    pub tables: Vec<CardTable>,
    pub diagnostics: Vec<String>,
    pub unknown_claims: Vec<String>,
    pub digests: Vec<CardDigest>,
}

fn md_escape_cell(input: &str) -> String {
    input.replace('|', "\\|").replace(['\r', '\n'], " ")
}

/// Renders a deterministic, plain-ASCII GitHub-Flavored Markdown companion
/// inspection card bound to verified digests and provenance labels.
#[must_use]
pub fn render_markdown_card(doc: &CardDocument) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# {}", doc.title);
    let _ = writeln!(out);
    let _ = writeln!(out, "> **Status:** {}", doc.status_banner);
    if !doc.subtitle.is_empty() {
        let _ = writeln!(out, "> {}", doc.subtitle);
    }
    let _ = writeln!(out);

    if !doc.summary_items.is_empty() {
        let _ = writeln!(out, "## Geometry, Tolerances & Measurements");
        let _ = writeln!(out);
        let _ = writeln!(out, "| Metric | Value | Provenance |");
        let _ = writeln!(out, "|---|---|---|");
        for item in &doc.summary_items {
            let _ = writeln!(
                out,
                "| {} | {} | {} |",
                md_escape_cell(&item.label),
                md_escape_cell(&item.value),
                item.provenance.label()
            );
        }
        let _ = writeln!(out);
    }

    for table in &doc.tables {
        let _ = writeln!(out, "## {}", table.title);
        let _ = writeln!(out);
        if !table.headers.is_empty() {
            let _ = write!(out, "|");
            for h in &table.headers {
                let _ = write!(out, " {} |", md_escape_cell(h));
            }
            let _ = writeln!(out);
            let _ = write!(out, "|");
            for _ in &table.headers {
                let _ = write!(out, "---|");
            }
            let _ = writeln!(out);
            for row in &table.rows {
                let _ = write!(out, "|");
                for cell in row {
                    let _ = write!(out, " {} |", md_escape_cell(cell));
                }
                let _ = writeln!(out);
            }
            let _ = writeln!(out);
        }
    }

    if !doc.diagnostics.is_empty() {
        let _ = writeln!(out, "## Verifier Diagnostics");
        let _ = writeln!(out);
        for d in &doc.diagnostics {
            let _ = writeln!(out, "- {d}");
        }
        let _ = writeln!(out);
    }

    if !doc.unknown_claims.is_empty() {
        let _ = writeln!(out, "## Unknown / Not Certified");
        let _ = writeln!(out);
        for u in &doc.unknown_claims {
            let _ = writeln!(out, "- {u}");
        }
        let _ = writeln!(out);
    }

    if !doc.digests.is_empty() {
        let _ = writeln!(out, "## Verified Source Digests (SHA-256)");
        let _ = writeln!(out);
        let _ = writeln!(out, "| Artifact | Path | SHA-256 |");
        let _ = writeln!(out, "|---|---|---|");
        for d in &doc.digests {
            let _ = writeln!(
                out,
                "| {} | `{}` | `{}` |",
                md_escape_cell(&d.label),
                md_escape_cell(&d.path),
                md_escape_cell(&d.sha256)
            );
        }
    }

    out
}

/// Renders a deterministic, 100% self-contained offline HTML5 companion
/// inspection card embedding the verified SVG drawing alongside structured
/// measurement tables and SHA-256 artifact digests. Requires no network access,
/// no JavaScript, and no GPU/WebGL renderer.
#[must_use]
pub fn render_html_card(doc: &CardDocument, embedded_svg: &str) -> String {
    let title = xml_escape(&doc.title);
    let subtitle = xml_escape(&doc.subtitle);
    let banner = xml_escape(&doc.status_banner);
    let banner_class = if doc.is_failure {
        "banner fail"
    } else {
        "banner ok"
    };
    let safe_svg = if embedded_svg.trim_start().starts_with("<svg")
        && embedded_svg.trim_end().ends_with("</svg>")
    {
        embedded_svg
    } else {
        ""
    };

    let mut out = format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
body {{ font-family: system-ui, -apple-system, sans-serif; margin: 0; padding: 24px; background: #f3f6f8; color: #183246; line-height: 1.45; }}
main {{ max-width: 1280px; margin: 0 auto; background: #f8fafb; border: 1px solid #acbec6; padding: 24px; }}
h1 {{ margin: 0 0 8px 0; font-size: 24px; }}
h2 {{ margin: 24px 0 10px 0; font-size: 17px; border-bottom: 1px solid #acbec6; padding-bottom: 4px; }}
.subtitle {{ margin: 0 0 14px 0; color: #466375; font-size: 14px; }}
.banner {{ padding: 10px 14px; margin: 0 0 18px 0; font-weight: 700; font-size: 14px; border: 1px solid #acbec6; }}
.banner.ok {{ background: #e8f1f4; color: #183246; }}
.banner.fail {{ background: #fdeceb; color: #8b1a10; border: 2px dashed #b42318; }}
figure {{ margin: 0 0 20px 0; padding: 10px; background: #ffffff; border: 1px solid #d2dde2; overflow-x: auto; }}
figure svg {{ display: block; max-width: 100%; height: auto; margin: 0 auto; }}
table {{ width: 100%; border-collapse: collapse; margin: 0 0 16px 0; font-size: 13px; background: #ffffff; }}
th, td {{ border: 1px solid #cfdbe0; padding: 6px 10px; text-align: left; vertical-align: top; }}
th {{ background: #e8f1f4; font-weight: 700; }}
code {{ font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 12px; word-break: break-all; }}
ul {{ margin: 6px 0 14px 20px; padding: 0; font-size: 13px; }}
.prov {{ font-weight: 600; }}
</style>
</head>
<body>
<main>
<h1>{title}</h1>
<p class="subtitle">{subtitle}</p>
<div class="{banner_class}">{banner}</div>
"##
    );

    if !safe_svg.is_empty() {
        let _ = writeln!(out, "<figure>\n{safe_svg}\n</figure>");
    }

    if !doc.summary_items.is_empty() {
        let _ = writeln!(
            out,
            "<h2>Geometry, Tolerances &amp; Measurements</h2>\n<table>\n<thead><tr><th>Metric</th><th>Value</th><th>Provenance</th></tr></thead>\n<tbody>"
        );
        for item in &doc.summary_items {
            let _ = writeln!(
                out,
                "<tr><td>{}</td><td>{}</td><td class=\"prov\">{}</td></tr>",
                xml_escape(&item.label),
                xml_escape(&item.value),
                item.provenance.label()
            );
        }
        let _ = writeln!(out, "</tbody>\n</table>");
    }

    for table in &doc.tables {
        let _ = writeln!(out, "<h2>{}</h2>\n<table>", xml_escape(&table.title));
        if !table.headers.is_empty() {
            let _ = write!(out, "<thead><tr>");
            for h in &table.headers {
                let _ = write!(out, "<th>{}</th>", xml_escape(h));
            }
            let _ = writeln!(out, "</tr></thead>\n<tbody>");
            for row in &table.rows {
                let _ = write!(out, "<tr>");
                for cell in row {
                    let _ = write!(out, "<td>{}</td>", xml_escape(cell));
                }
                let _ = writeln!(out, "</tr>");
            }
            let _ = writeln!(out, "</tbody>");
        }
        let _ = writeln!(out, "</table>");
    }

    if !doc.diagnostics.is_empty() {
        let _ = writeln!(out, "<h2>Verifier Diagnostics</h2>\n<ul>");
        for d in &doc.diagnostics {
            let _ = writeln!(out, "<li>{}</li>", xml_escape(d));
        }
        let _ = writeln!(out, "</ul>");
    }

    if !doc.unknown_claims.is_empty() {
        let _ = writeln!(out, "<h2>Unknown / Not Certified</h2>\n<ul>");
        for u in &doc.unknown_claims {
            let _ = writeln!(out, "<li>{}</li>", xml_escape(u));
        }
        let _ = writeln!(out, "</ul>");
    }

    if !doc.digests.is_empty() {
        let _ = writeln!(
            out,
            "<h2>Verified Source Digests (SHA-256)</h2>\n<table>\n<thead><tr><th>Artifact</th><th>Path</th><th>SHA-256</th></tr></thead>\n<tbody>"
        );
        for d in &doc.digests {
            let _ = writeln!(
                out,
                "<tr><td>{}</td><td><code>{}</code></td><td><code>{}</code></td></tr>",
                xml_escape(&d.label),
                xml_escape(&d.path),
                xml_escape(&d.sha256)
            );
        }
        let _ = writeln!(out, "</tbody>\n</table>");
    }

    out.push_str("</main>\n</body>\n</html>\n");
    out
}

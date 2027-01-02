//! Checks the printed meshes against the real parts, without using any of the
//! geometry code that produced them. A part fits only if nothing in the mesh
//! touches its envelope, it can be lowered into place, and its screws have
//! plastic to bite.
use super::case::{Envelope, Home, LID_MM, Layout, LidHole};
use crate::cad::corridor::Corridor;
use crate::cad::{ParsedMesh, Triangle};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub code: &'static str,
    pub detail: String,
}

fn axis_gap(axis: [f64; 3], tri: &[[f64; 3]; 3], half: [f64; 3]) -> bool {
    let dot = |v: &[f64; 3]| v[0] * axis[0] + v[1] * axis[1] + v[2] * axis[2];
    let p = [dot(&tri[0]), dot(&tri[1]), dot(&tri[2])];
    let r = half[0] * axis[0].abs() + half[1] * axis[1].abs() + half[2] * axis[2].abs();
    let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
    lo >= r - 1e-9 || hi <= -r + 1e-9
}

/// Separating-axis test between a triangle and the open interior of a box.
pub fn touches(tri: &Triangle, min: [f64; 3], max: [f64; 3]) -> bool {
    let c: [f64; 3] = std::array::from_fn(|i| (min[i] + max[i]) / 2.0);
    let h: [f64; 3] = std::array::from_fn(|i| (max[i] - min[i]) / 2.0);
    let v = tri.v.map(|p| std::array::from_fn(|i| p[i] - c[i]));
    let e: [[f64; 3]; 3] = std::array::from_fn(|i| {
        let (a, b): ([f64; 3], [f64; 3]) = (v[i], v[(i + 1) % 3]);
        std::array::from_fn(|k| b[k] - a[k])
    });
    let unit = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    if unit.iter().any(|&u| axis_gap(u, &v, h)) || axis_gap(cross(e[0], e[1]), &v, h) {
        return false;
    }
    for u in unit {
        for edge in e {
            let a = cross(u, edge);
            if a.iter().any(|x| x.abs() > 1e-12) && axis_gap(a, &v, h) {
                return false;
            }
        }
    }
    true
}

/// Point-in-solid by counting surface crossings along a slightly skewed ray.
pub fn inside(tris: &[Triangle], p: [f64; 3]) -> bool {
    let dir = [0.000_317, 0.000_513, 1.0];
    let mut hits = 0;
    for t in tris {
        let [a, b, c] = t.v;
        let sub = |x: [f64; 3], y: [f64; 3]| [x[0] - y[0], x[1] - y[1], x[2] - y[2]];
        let dot = |x: [f64; 3], y: [f64; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
        let cross = |a: [f64; 3], b: [f64; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let (e1, e2) = (sub(b, a), sub(c, a));
        let q = cross(dir, e2);
        let det = dot(e1, q);
        if det.abs() < 1e-12 {
            continue;
        }
        let s = sub(p, a);
        let u = dot(s, q) / det;
        let r = cross(s, e1);
        let w = dot(dir, r) / det;
        if u >= 0.0 && w >= 0.0 && u + w <= 1.0 && dot(e2, r) / det > 0.0 {
            hits += 1;
        }
    }
    hits % 2 == 1
}

fn overlap(a: &Envelope, b: &Envelope) -> bool {
    (0..3).all(|i| a.min[i] < b.max[i] - 0.05 && b.min[i] < a.max[i] - 0.05)
}

pub fn check(l: &Layout, base: &ParsedMesh, lid: &ParsedMesh, printer: [f64; 3]) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut add = |code, detail: String| out.push(Finding { code, detail });
    let [w, d, h] = l.outer;
    for (name, mesh, z0, z1) in [
        ("base", base, 0.0, l.base_h),
        ("lid", lid, lid.stats.min_mm[2], h),
    ] {
        let s = &mesh.stats;
        if !s.manifold_edges_ok || s.signed_volume_mm3 <= 0.0 {
            add(
                "CASE_NOT_WATERTIGHT",
                format!(
                    "{name}: {} open edges, volume {:.0} mm3",
                    s.non_manifold_edge_count, s.signed_volume_mm3
                ),
            );
        }
        let want = [[0.0, 0.0, z0], [w, d, z1]];
        if (0..3).any(|i| {
            (s.min_mm[i] - want[0][i]).abs() > 0.05 || (s.max_mm[i] - want[1][i]).abs() > 0.05
        }) {
            add(
                "CASE_WRONG_SIZE",
                format!(
                    "{name}: measured {:?} to {:?}, planned {want:?}",
                    s.min_mm, s.max_mm
                ),
            );
        }
        let mut size = [s.size_mm[0], s.size_mm[1]];
        let mut bed = [printer[0], printer[1]];
        size.sort_by(f64::total_cmp);
        bed.sort_by(f64::total_cmp);
        if size[0] > bed[0] || size[1] > bed[1] || s.size_mm[2] > printer[2] {
            add(
                "CASE_TOO_BIG_TO_PRINT",
                format!(
                    "{name} is {:.0} x {:.0} x {:.0} mm; the printer allows {printer:?}",
                    s.size_mm[0], s.size_mm[1], s.size_mm[2]
                ),
            );
        }
    }

    let eps = 0.05;
    for e in &l.envelopes {
        let lo = e.min.map(|v| v + eps);
        let hi = e.max.map(|v| v - eps);
        for (name, mesh) in [("base", base), ("lid", lid)] {
            // The USB socket is allowed to reach into its own wall opening.
            if mesh.triangles.iter().any(|t| touches(t, lo, hi)) {
                add(
                    "CASE_COLLISION",
                    format!("{} {} touches the {name}", e.owner, e.what),
                );
            }
        }
        // Sweep along the assembly direction: base parts drop in from above,
        // lid parts are pushed up from below.
        let (mesh, lo2, hi2) = match e.home {
            Home::Base => (base, lo, [hi[0], hi[1], l.base_h + 1.0]),
            Home::Lid => (lid, [lo[0], lo[1], -1.0], hi),
        };
        // A USB socket sits behind its opening and slides in at an angle; only
        // the part of it inside the walls has to follow the straight path.
        let lo2 = [lo2[0].max(l.wall + eps), lo2[1], lo2[2]];
        if mesh.triangles.iter().any(|t| touches(t, lo2, hi2)) {
            add(
                "CASE_CANNOT_ASSEMBLE",
                format!("{} {} cannot reach its place", e.owner, e.what),
            );
        }
    }
    for (i, a) in l.envelopes.iter().enumerate() {
        for b in &l.envelopes[i + 1..] {
            if a.owner != b.owner && overlap(a, b) {
                add(
                    "PARTS_OVERLAP",
                    format!("{} {} and {} {}", a.owner, a.what, b.owner, b.what),
                );
            }
        }
    }

    for m in &l.mounts {
        let (mesh, dir) = match m.home {
            Home::Base => (base, -1.0),
            Home::Lid => (lid, 1.0),
        };
        let ring_ok = (0..8).all(|k| {
            let a = f64::from(k) * std::f64::consts::FRAC_PI_4 + 0.2;
            inside(
                &mesh.triangles,
                [
                    m.at[0] + 1.5 * a.cos(),
                    m.at[1] + 1.5 * a.sin(),
                    m.seat_z + dir * 0.4,
                ],
            )
        });
        if !ring_ok {
            add(
                "MOUNT_NO_SUPPORT",
                format!(
                    "{} hole at ({:.1}, {:.1}) has no post under it",
                    m.owner, m.at[0], m.at[1]
                ),
            );
        }
        if m.screw
            && [0.5, 2.0, 3.5]
                .iter()
                .any(|z| inside(&mesh.triangles, [m.at[0], m.at[1], m.seat_z + dir * z]))
        {
            add(
                "MOUNT_NO_SCREW_HOLE",
                format!(
                    "{} post at ({:.1}, {:.1}) has no pilot hole",
                    m.owner, m.at[0], m.at[1]
                ),
            );
        }
    }

    for f in &l.fences {
        // Measured near the top, where the fence holds the board's edge.
        let at = [(f[0] + f[3]) / 2.0, (f[1] + f[4]) / 2.0, f[5] - 0.3];
        if !inside(&base.triangles, at) {
            add(
                "BOARD_LOOSE",
                format!(
                    "the wall that holds the controller is missing at ({:.1}, {:.1})",
                    at[0], at[1]
                ),
            );
        }
    }

    for p in &l.ports {
        let face = match p.side.as_str() {
            "left" => "front_x_min",
            "right" => "back_x_max",
            _ => "left_y_min",
        };
        let way = Corridor::port(face, l.outer, l.wall, p.at, p.plug);
        if base.triangles.iter().any(|t| way.intersects(t)) {
            add(
                "USB_BLOCKED",
                format!("a {} plug cannot pass through the wall", p.name),
            );
        }
    }
    for hole in &l.lid_holes {
        let (owner, c) = match hole {
            LidHole::Round {
                owner, at, clear, ..
            } => (owner, Corridor::button(l.outer, LID_MM, *at, *clear)),
            LidHole::Rect {
                owner, min, max, ..
            } => (
                owner,
                Corridor::port(
                    "top_z_max",
                    l.outer,
                    LID_MM,
                    [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0],
                    [max[0] - min[0], max[1] - min[1]],
                ),
            ),
        };
        if lid.triangles.iter().any(|t| c.intersects(t)) {
            add(
                "OPENING_BLOCKED",
                format!("the lid covers part of '{owner}'"),
            );
        }
    }
    out
}

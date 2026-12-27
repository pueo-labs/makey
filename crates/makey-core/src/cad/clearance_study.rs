//! Offline comparison only. The test fixtures are extrusions confined to the
//! 2 mm wall, so their projections are exact. Do not use on arbitrary meshes.
use super::*;
use std::time::Instant;
type Point = [f64; 3];
const OUTER: Point = [40.; 3];
const FACES: [&str; 6] = [
    "front_x_min",
    "back_x_max",
    "left_y_min",
    "right_y_max",
    "top_z_max",
    "top_z_max",
];

#[derive(Clone, Copy)]
struct Opening {
    family: usize,
    u: f64,
}

impl Opening {
    fn world(self, [x, y, z]: Point) -> Point {
        let (u, v) = (self.u + x, 20. + y);
        match self.family {
            0 => [z, u, v],
            1 => [40. - z, u, v],
            2 => [u, z, v],
            3 => [u, 40. - z, v],
            _ => [u, v, 40. - z],
        }
    }
    fn local(self, [x, y, z]: Point) -> [f64; 2] {
        let [u, v] = match self.family {
            0 | 1 => [y, z],
            2 | 3 => [x, z],
            _ => [x, y],
        };
        [u - self.u, v - 20.]
    }
    fn button(self) -> bool {
        self.family == 5
    }
    fn rays(self, tris: &[Triangle], dense: bool) -> bool {
        let hit =
            |x, y| ray_hits_face_wall(tris, FACES[self.family], self.u + x, 20. + y, OUTER, 2.);
        if dense {
            return (-4..=4).any(|i| {
                (-4..=4).any(|j| {
                    (!self.button() || i * i + j * j <= 16) && hit(i as f64 * 0.9, j as f64 * 0.9)
                })
            });
        }
        if self.button() {
            return [(0., 0.), (-1.8, 0.), (1.8, 0.), (0., -1.8), (0., 1.8)]
                .into_iter()
                .any(|(x, y)| hit(x, y));
        }
        [-2.8, 0., 2.8]
            .into_iter()
            .any(|x| [-2.8, 0., 2.8].into_iter().any(|y| hit(x, y)))
    }
    fn intersects(self, tri: &Triangle) -> bool {
        let p = tri.v.map(|v| self.local(v));
        let r = 3.99;
        for axis in 0..2 {
            if p.iter().all(|v| v[axis] > r) || p.iter().all(|v| v[axis] < -r) {
                return false;
            }
        }
        // For a disk, check the nearest point on each edge and containment.
        // For a square, the remaining separating axes are the edge normals.
        let mut sides = [0.; 3];
        for i in 0..3 {
            let [x, y] = p[i];
            let [u, v] = p[(i + 1) % 3];
            let (dx, dy) = (u - x, v - y);
            sides[i] = x * dy - y * dx;
            if self.button() {
                let len = dx * dx + dy * dy;
                let t = if len == 0. {
                    0.
                } else {
                    (-(x * dx + y * dy) / len).clamp(0., 1.)
                };
                if (x + t * dx).powi(2) + (y + t * dy).powi(2) <= r * r {
                    return true;
                }
            } else {
                let limit = r * (dx.abs() + dy.abs());
                let proj = p.map(|[a, b]| a * dy - b * dx);
                if proj.iter().all(|v| *v > limit) || proj.iter().all(|v| *v < -limit) {
                    return false;
                }
            }
        }
        !self.button() || sides.iter().all(|s| *s > 0.) || sides.iter().all(|s| *s < 0.)
    }
    fn check(self, tris: &[Triangle], method: usize) -> bool {
        if method == 3 {
            let center = [self.u, 20.];
            let corridor = if self.button() {
                corridor::Corridor::button(OUTER, 2., center, 8.)
            } else {
                corridor::Corridor::port(FACES[self.family], OUTER, 2., center, [8.; 2])
            };
            tris.iter().any(|tri| corridor.intersects(tri))
        } else if method == 2 {
            tris.iter().any(|t| self.intersects(t))
        } else {
            self.rays(tris, method == 1)
        }
    }
}

// Analytic rectangular prisms, local coordinates, before tessellation.
type Rect = [f64; 4];
fn mesh(port: Opening, boxes: &[Rect], fine: bool) -> Vec<Triangle> {
    let mut tris = Vec::new();
    for &[a, b, c, d] in boxes {
        let vertices = [[a, b], [c, b], [c, d], [a, d]];
        let point = |i: usize| {
            let [x, y] = vertices[i % 4];
            port.world([x, y, if i < 4 { 0. } else { 2. }])
        };
        for [i, j, k, l] in [
            [3, 2, 1, 0],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [1, 2, 6, 5],
            [2, 3, 7, 6],
            [3, 0, 4, 7],
        ] {
            let [a, b, c, d] = [i, j, k, l].map(point);
            if fine {
                let center = std::array::from_fn(|q| (a[q] + c[q]) * 0.5);
                for (u, v) in [(a, b), (b, c), (c, d), (d, a)] {
                    tris.push(Triangle { v: [u, v, center] })
                }
            } else {
                push_quad(&mut tris, a, b, c, d)
            }
        }
    }
    tris
}

#[derive(Default)]
struct Results {
    misses: usize,
    alarms: usize,
    times: Vec<u128>,
}

fn trial(held: bool) {
    let offsets = if held {
        [
            -3.73, -3.11, -2.8, -2.07, -1.78, -0.22, 0.01, 0.54, 1.82, 2.16, 3.28, 3.88,
        ]
    } else {
        [
            -3.8, -3.2, -2.35, -1.8, -1.32, -0.7, 0., 0.27, 1.13, 2.8, 3.03, 3.67,
        ]
    };
    for (family, face) in FACES.iter().enumerate() {
        let mut peak_bytes = 0;
        let mut results: [Results; 4] = Default::default();
        for (index, x) in offsets.into_iter().enumerate() {
            let frame = [
                [-8., -8., -4.5, 8.],
                [4.5, -8., 8., 8.],
                [-4.5, -8., 4.5, -4.5],
                [-4.5, 4.5, 4.5, 8.],
            ];
            for case in 0..4 {
                let port = Opening {
                    family,
                    u: 18. + index as f64 * 0.25 + if case == 3 { 2. } else { 0. },
                };
                let mut boxes = frame.to_vec();
                if case == 1 || case == 2 {
                    let center = if case == 1 { x } else { 4.25 };
                    boxes.push([center - 0.04, -4.4, center + 0.04, 4.4]);
                }
                // Independent mid-wall section at v=0. Every possible obstruction
                // spans that line. All frame rails lie outside both apertures.
                let blocked = boxes
                    .iter()
                    .any(|&[a, b, c, d]| b < 0. && d > 0. && c > -4. && a < 4.);
                assert_eq!(blocked, case == 1);
                let mut first = None;
                for fine in [false, true] {
                    let tris = mesh(port, &boxes, fine);
                    let stl = parse_stl_bytes(format_ascii_stl("wall", &tris).as_bytes()).unwrap();
                    let mf = parse_3mf_bytes(&build_3mf_bytes("wall", &tris).unwrap()).unwrap();
                    for mut parsed in [stl, mf] {
                        peak_bytes =
                            peak_bytes.max(parsed.capacity() * std::mem::size_of::<Triangle>());
                        for reverse in [false, true] {
                            if reverse {
                                parsed.reverse()
                            }
                            let mut answers = [false; 4];
                            for (method, result) in results.iter_mut().enumerate() {
                                let start = Instant::now();
                                let hit = std::hint::black_box(port.check(&parsed, method));
                                result.times.push(start.elapsed().as_nanos());
                                answers[method] = hit;
                            }
                            assert_eq!(
                                *first.get_or_insert(answers),
                                answers,
                                "order, resolution or format disagreement"
                            );
                        }
                    }
                }
                for (result, hit) in results.iter_mut().zip(first.unwrap()) {
                    result.misses += usize::from(blocked && !hit);
                    result.alarms += usize::from(!blocked && hit);
                }
            }
        }
        for (method, mut result) in results.into_iter().enumerate() {
            result.times.sort_unstable();
            let p95 = result.times[(result.times.len() * 95).div_ceil(100) - 1];
            println!(
                "{family} {face} {method} misses={} alarms={} p95_ns={p95} peak_mesh_bytes={peak_bytes}",
                result.misses, result.alarms
            );
            assert_eq!(result.alarms, 0);
            if method >= 2 {
                assert_eq!(result.misses, 0)
            }
        }
    }
}
#[test]
fn development() {
    trial(false)
}
#[test]
fn held_out() {
    trial(true)
}

#[test]
fn boundary_and_shape() {
    let button = Opening { family: 5, u: 20. };
    let port = Opening {
        family: 4,
        ..button
    };
    for (x, hit) in [(4., false), (3.995, false), (3.98, true)] {
        let tris = mesh(port, &[[x, -1., x + 0.1, 1.]], false);
        for aperture in [button, port] {
            assert_eq!(aperture.check(&tris, 2), hit)
        }
    }
    let corner = mesh(port, &[[3., 3., 3.5, 3.5]], false);
    assert!(!button.check(&corner, 2));
    assert!(port.check(&corner, 2));
    let crossing = Triangle {
        v: [[-15., -12., 1.], [15., -12., 1.], [0., 14., 1.]].map(|v| button.world(v)),
    };
    assert!(button.intersects(&crossing));
    let outside = Triangle {
        v: [[3., 6., 1.], [6., 3., 1.], [7., 7., 1.]].map(|v| port.world(v)),
    };
    assert!(!port.intersects(&outside));
}

#[test]
fn one_export_changes() {
    for family in 0..6 {
        let port = Opening { family, u: 20. };
        let frame = [
            [-8., -8., -4.5, 8.],
            [4.5, -8., 8., 8.],
            [-4.5, -8., 4.5, -4.5],
            [-4.5, 4.5, 4.5, 8.],
            [1.1, -4.4, 1.18, 4.4],
        ];
        let tris = |blocked: bool| mesh(port, &frame[..4 + usize::from(blocked)], false);
        for expected in [[true, false], [false, true]] {
            let stl =
                parse_stl_bytes(format_ascii_stl("wall", &tris(expected[0])).as_bytes()).unwrap();
            let mf =
                parse_3mf_bytes(&build_3mf_bytes("wall", &tris(expected[1])).unwrap()).unwrap();
            for method in [2, 3] {
                assert_eq!(
                    [port.check(&stl, method), port.check(&mf, method)],
                    expected
                );
            }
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

#[test]
fn clipping_respects_depth_and_orientation() {
    for family in 0..6 {
        let port = Opening { family, u: 20. };
        // Overlap in projection alone, an oblique slice, and a crossing with
        // every vertex outside the slab (the last case requires both cuts).
        for (points, expected) in [
            ([[0., 0., 2.1], [0., 2., 2.1], [1., 2., 2.1]], false),
            ([[0., 0., -0.1], [0., 2., -0.1], [1., 2., -0.1]], false),
            ([[0., 0., 8.], [8., -1., 1.], [8., 1., 1.]], false),
            ([[0., 0., 2.1], [8., -1., 1.], [8., 1., 1.]], true),
            ([[0., 0., -2.], [1., -1., 4.], [1., 1., 4.]], true),
            ([[-12., -10., 1.], [12., -10., 1.], [0., 15., 1.]], true),
            ([[3., 3., 1.], [4., 3., 1.], [3., 4., 1.]], family != 5),
            ([[3., 6., 1.], [6., 3., 1.], [7., 7., 1.]], false),
            ([[1., 0., 1.], [1., 0., 2.], [1., 0., 0.]], true),
        ] {
            let mut tri = Triangle {
                v: points.map(|p| port.world(p)),
            };
            for _ in 0..2 {
                assert_eq!(port.check(&[tri], 3), expected, "family {family}, {tri:?}");
                tri.v.reverse();
            }
        }
    }
}

#[test]
fn button_accepts_exported_facets_but_rejects_a_shift() {
    let button = Opening { family: 5, u: 20. };
    for shift in [0., 0.2] {
        let point = |i: usize, z: f64| {
            let a = i as f64 * std::f64::consts::TAU / 32.;
            button.world([shift + 4. * a.cos(), 4. * a.sin(), z])
        };
        let mut wall = Vec::new();
        for i in 0..32 {
            push_quad(
                &mut wall,
                point(i, 0.),
                point(i, 2.),
                point(i + 1, 2.),
                point(i + 1, 0.),
            );
        }
        let stl = parse_stl_bytes(format_ascii_stl("round", &wall).as_bytes()).unwrap();
        let mf = parse_3mf_bytes(&build_3mf_bytes("round", &wall).unwrap()).unwrap();
        for parsed in [stl, mf] {
            assert_eq!(button.check(&parsed, 3), shift > 0.)
        }
    }
}

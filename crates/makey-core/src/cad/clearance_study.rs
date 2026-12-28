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

/// Independently modeled watertight 2-manifold hollow enclosure shell with a
/// top circular opening tessellated into `segments` radial facets (unrelated to
/// `generate_enclosure_triangles`'s voxel grid).
fn build_independent_round_button_shell(
    outer: [f64; 3],
    wall: f64,
    center: [f64; 2],
    radius: f64,
    segments: usize,
    phase: f64,
) -> Vec<Triangle> {
    let [w, d, h] = outer;
    let [cx, cy] = center;
    let o = [[0., 0., 0.], [w, 0., 0.], [w, d, 0.], [0., d, 0.]];
    let t = [[0., 0., h], [w, 0., h], [w, d, h], [0., d, h]];
    let f = [
        [wall, wall, wall],
        [w - wall, wall, wall],
        [w - wall, d - wall, wall],
        [wall, d - wall, wall],
    ];
    let c = [
        [wall, wall, h - wall],
        [w - wall, wall, h - wall],
        [w - wall, d - wall, h - wall],
        [wall, d - wall, h - wall],
    ];

    let mut tris = Vec::new();
    // Outer bottom (-Z) and 4 outer vertical walls
    tris.push(Triangle {
        v: [o[0], o[3], o[2]],
    });
    tris.push(Triangle {
        v: [o[0], o[2], o[1]],
    });
    for k in 0..4 {
        let kn = (k + 1) % 4;
        tris.push(Triangle {
            v: [o[k], o[kn], t[kn]],
        });
        tris.push(Triangle {
            v: [o[k], t[kn], t[k]],
        });
    }
    // Inner cavity floor (+Z) and 4 inner cavity walls
    tris.push(Triangle {
        v: [f[0], f[1], f[2]],
    });
    tris.push(Triangle {
        v: [f[0], f[2], f[3]],
    });
    for k in 0..4 {
        let kn = (k + 1) % 4;
        tris.push(Triangle {
            v: [f[k], c[kn], f[kn]],
        });
        tris.push(Triangle {
            v: [f[k], c[k], c[kn]],
        });
    }

    // Ring vertices for the N-sided hole at top outer (z=h) and inner ceiling (z=h-wall)
    let mut ht = Vec::with_capacity(segments);
    let mut hc = Vec::with_capacity(segments);
    for i in 0..segments {
        let ang = phase + (i as f64) * std::f64::consts::TAU / (segments as f64);
        let x = cx + radius * ang.cos();
        let y = cy + radius * ang.sin();
        ht.push([x, y, h]);
        hc.push([x, y, h - wall]);
    }

    // Cylindrical bore wall (inward normal toward hole center)
    for i in 0..segments {
        let j = (i + 1) % segments;
        tris.push(Triangle {
            v: [hc[i], ht[i], ht[j]],
        });
        tris.push(Triangle {
            v: [hc[i], ht[j], hc[j]],
        });
    }

    // Bridge each hole ring edge to the 4 outer/inner corners (quadrant assignment)
    // Corner indices: 0=(0,0) SW, 1=(w,0) SE, 2=(w,d) NE, 3=(0,d) NW
    let corner_for = |p: Point| -> usize {
        let dx = p[0] - cx;
        let dy = p[1] - cy;
        match (dx >= 0., dy >= 0.) {
            (true, true) => 2,
            (false, true) => 3,
            (false, false) => 0,
            (true, false) => 1,
        }
    };

    for i in 0..segments {
        let j = (i + 1) % segments;
        let ki = corner_for(ht[i]);
        let kj = corner_for(ht[j]);
        // Top outer face (+Z): hole edge HT[j] -> HT[i], outer edge T[ki] -> T[kj]
        if ki == kj {
            tris.push(Triangle {
                v: [t[ki], ht[j], ht[i]],
            });
            tris.push(Triangle {
                v: [c[ki], hc[i], hc[j]],
            });
        } else {
            tris.push(Triangle {
                v: [t[ki], t[kj], ht[j]],
            });
            tris.push(Triangle {
                v: [t[ki], ht[j], ht[i]],
            });
            tris.push(Triangle {
                v: [c[ki], hc[j], c[kj]],
            });
            tris.push(Triangle {
                v: [c[ki], hc[i], hc[j]],
            });
        }
    }
    tris
}

/// Independently modeled watertight 2-manifold hollow enclosure shell with a
/// front (`front_x_min`) rectangular cutout subdivided into `segments` perimeter
/// segments (`segments` must be a positive multiple of 4).
fn build_independent_rect_port_shell(
    outer: [f64; 3],
    wall: f64,
    center_yz: [f64; 2],
    size_yz: [f64; 2],
    segments: usize,
) -> Vec<Triangle> {
    let [w, d, h] = outer;
    let [cy, cz] = center_yz;
    let [hw, hh] = [size_yz[0] * 0.5, size_yz[1] * 0.5];
    let per_side = (segments / 4).max(1);

    // Outer and inner corners ordered CCW when looking from -X toward +X:
    // +Y right, +Z up -> 0=(0,0) BL, 1=(d,0) BR, 2=(d,h) TR, 3=(0,h) TL
    let o = [[0., 0., 0.], [0., d, 0.], [0., d, h], [0., 0., h]];
    let b = [[w, 0., 0.], [w, d, 0.], [w, d, h], [w, 0., h]];
    let f = [
        [wall, wall, wall],
        [wall, d - wall, wall],
        [wall, d - wall, h - wall],
        [wall, wall, h - wall],
    ];
    let r = [
        [w - wall, wall, wall],
        [w - wall, d - wall, wall],
        [w - wall, d - wall, h - wall],
        [w - wall, wall, h - wall],
    ];

    let mut tris = Vec::new();
    // Back outer face (+X normal) and 4 outer side walls along X=[0..w]
    tris.push(Triangle {
        v: [b[0], b[1], b[2]],
    });
    tris.push(Triangle {
        v: [b[0], b[2], b[3]],
    });
    for k in 0..4 {
        let kn = (k + 1) % 4;
        tris.push(Triangle {
            v: [o[k], o[kn], b[kn]],
        });
        tris.push(Triangle {
            v: [o[k], b[kn], b[k]],
        });
    }
    // Inner back wall (-X normal) and 4 inner cavity walls along X=[wall..w-wall]
    tris.push(Triangle {
        v: [r[0], r[2], r[1]],
    });
    tris.push(Triangle {
        v: [r[0], r[3], r[2]],
    });
    for k in 0..4 {
        let kn = (k + 1) % 4;
        tris.push(Triangle {
            v: [f[k], r[k], r[kn]],
        });
        tris.push(Triangle {
            v: [f[k], r[kn], f[kn]],
        });
    }

    // Subdivided rectangular hole perimeter in CCW (Y, Z) order:
    // bottom edge (y0->y1, z0), right (y1, z0->z1), top (y1->y0, z1), left (y0, z1->z0)
    let hole_corners = [
        [cy - hw, cz - hh],
        [cy + hw, cz - hh],
        [cy + hw, cz + hh],
        [cy - hw, cz + hh],
    ];
    let mut ho = Vec::with_capacity(per_side * 4);
    let mut hi = Vec::with_capacity(per_side * 4);
    let mut side_corner = Vec::with_capacity(per_side * 4);
    for side in 0..4 {
        let p0 = hole_corners[side];
        let p1 = hole_corners[(side + 1) % 4];
        for s in 0..per_side {
            let u = s as f64 / per_side as f64;
            let y = p0[0] + u * (p1[0] - p0[0]);
            let z = p0[1] + u * (p1[1] - p0[1]);
            ho.push([0., y, z]);
            hi.push([wall, y, z]);
            side_corner.push(side);
        }
    }
    let n = ho.len();

    // Cutout tunnel walls (normals pointing inward into the rectangular opening)
    for i in 0..n {
        let j = (i + 1) % n;
        tris.push(Triangle {
            v: [ho[i], hi[i], hi[j]],
        });
        tris.push(Triangle {
            v: [ho[i], hi[j], ho[j]],
        });
    }

    // Front outer face (-X normal) and front inner wall (+X normal)
    for i in 0..n {
        let j = (i + 1) % n;
        let ki = side_corner[i];
        let kj = side_corner[j];
        if ki == kj {
            tris.push(Triangle {
                v: [o[ki], ho[i], ho[j]],
            });
            tris.push(Triangle {
                v: [f[ki], hi[j], hi[i]],
            });
        } else {
            tris.push(Triangle {
                v: [o[kj], o[ki], ho[j]],
            });
            tris.push(Triangle {
                v: [o[ki], ho[i], ho[j]],
            });
            tris.push(Triangle {
                v: [f[ki], f[kj], hi[j]],
            });
            tris.push(Triangle {
                v: [f[ki], hi[j], hi[i]],
            });
        }
    }
    tris
}

#[test]
fn tessellation_study_round_button_inset() {
    let outer = [88., 54., 32.];
    let wall = 2.4;
    let center = [64., 27.];
    let shifts = [0., 0.005, 0.015, 0.02, 0.03, 0.05, 0.10, 0.20];

    for (label, diameter) in [
        ("ack_4.0mm", 4.0_f64),
        ("ec11_7.2mm", 7.2_f64),
        ("ref_8.0mm", 8.0_f64),
    ] {
        let corridor = corridor::Corridor::button(outer, wall, center, diameter);
        let check_r = diameter * 0.5 * (std::f64::consts::PI / 32.).cos() - 0.01;
        for segments in [16usize, 32, 64] {
            let inradius = (diameter * 0.5) * (std::f64::consts::PI / segments as f64).cos();
            let rim_gap_mm = inradius - check_r;
            let mut times = Vec::new();
            let mut first_caught_shift: Option<f64> = None;
            let mut unshifted_hit = None;
            let mut tri_count = 0usize;
            let mut stl_bytes_len = 0usize;
            let mut mf_bytes_len = 0usize;

            for &shift in &shifts {
                let mut shift_hit = None;
                for phase in [0.0, std::f64::consts::PI / segments as f64] {
                    let tris = build_independent_round_button_shell(
                        outer,
                        wall,
                        [center[0] + shift, center[1]],
                        diameter * 0.5,
                        segments,
                        phase,
                    );
                    let stats = compute_mesh_stats(&tris);
                    assert!(
                        stats.manifold_edges_ok,
                        "independent {segments}-seg shell not manifold: {stats:?}"
                    );
                    assert_eq!(stats.non_manifold_edge_count, 0);
                    assert!((stats.size_mm[0] - outer[0]).abs() < 1e-4);
                    assert!((stats.size_mm[1] - outer[1]).abs() < 1e-4);
                    assert!((stats.size_mm[2] - outer[2]).abs() < 1e-4);
                    tri_count = stats.triangle_count;

                    let stl_txt = format_ascii_stl("shell", &tris);
                    let mf_raw = build_3mf_bytes("shell", &tris).unwrap();
                    stl_bytes_len = stl_txt.len();
                    mf_bytes_len = mf_raw.len();
                    let stl = parse_stl_bytes(stl_txt.as_bytes()).unwrap();
                    let mf = parse_3mf_bytes(&mf_raw).unwrap();

                    let mut fmt_hits = [false; 2];
                    for (fi, parsed) in [stl, mf].iter().enumerate() {
                        let start = Instant::now();
                        let hit =
                            std::hint::black_box(parsed.iter().any(|tri| corridor.intersects(tri)));
                        times.push(start.elapsed().as_nanos());
                        fmt_hits[fi] = hit;
                    }
                    assert_eq!(
                        fmt_hits[0], fmt_hits[1],
                        "STL vs 3MF disagreement for {label} seg={segments} shift={shift} phase={phase}"
                    );
                    if phase == 0.0 {
                        shift_hit = Some(fmt_hits[0]);
                    }
                }
                let hit = shift_hit.unwrap();
                if shift == 0.0 {
                    unshifted_hit = Some(hit);
                } else if hit && first_caught_shift.is_none() {
                    first_caught_shift = Some(shift);
                }
            }

            // Expected physical-geometric outcomes of the documented 32-gon - 0.01 mm inset:
            // - 16-segment inscribed polygons encroach inside the 32-gon check disk at shift=0.
            // - 32-segment inscribed polygons clear at shift=0 and catch shifts >= 0.02 mm.
            // - 64-segment inscribed polygons clear at shift=0 and catch shifts >= 0.03 mm
            //   (and >= 0.02 mm for D=4.0 mm where rim_gap = 0.0172 mm).
            let unshifted = unshifted_hit.unwrap();
            if segments == 16 {
                assert!(
                    unshifted,
                    "{label} 16-seg inscribed chord flattening must be flagged"
                );
                // Circumscribed 16-seg polygon (inradius == nominal R) must clear at shift=0
                // and catch a 0.05 mm shift.
                let circum_r = (diameter * 0.5) / (std::f64::consts::PI / 16.0).cos();
                let clear_tris =
                    build_independent_round_button_shell(outer, wall, center, circum_r, 16, 0.0);
                assert!(compute_mesh_stats(&clear_tris).manifold_edges_ok);
                assert!(!clear_tris.iter().any(|t| corridor.intersects(t)));
                let shifted_tris = build_independent_round_button_shell(
                    outer,
                    wall,
                    [center[0] + 0.05, center[1]],
                    circum_r,
                    16,
                    0.0,
                );
                assert!(shifted_tris.iter().any(|t| corridor.intersects(t)));
            } else {
                assert!(
                    !unshifted,
                    "{label} {segments}-seg unshifted shell must clear (rim_gap={rim_gap_mm:.4} mm)"
                );
                assert!(
                    first_caught_shift.unwrap() <= 0.03,
                    "{label} {segments}-seg missed shifts up to 0.03 mm"
                );
                if segments == 32 {
                    assert_eq!(first_caught_shift, Some(0.015));
                }
            }

            times.sort_unstable();
            let p95_ns = times[(times.len() * 95).div_ceil(100) - 1];
            println!(
                "round_tessellation {label} seg={segments} tris={tri_count} stl_bytes={stl_bytes_len} mf_bytes={mf_bytes_len} rim_gap_mm={rim_gap_mm:.4} unshifted_flagged={unshifted} min_caught_shift_mm={:?} p95_ns={p95_ns}",
                first_caught_shift
            );
        }
    }
}

#[test]
fn tessellation_study_rectangular_port_inset() {
    let outer = [88., 54., 32.];
    let wall = 2.4;
    let center = [27., 12.];
    let required = [11., 6.2];
    let corridor = corridor::Corridor::port("front_x_min", outer, wall, center, required);

    for segments in [16usize, 32, 64] {
        let mut times = Vec::new();
        let mut tri_count = 0usize;
        for (intrusion, expect_hit) in [(0.0, false), (0.005, false), (0.02, true), (0.05, true)] {
            let opening = [required[0] - 2.0 * intrusion, required[1]];
            let tris = build_independent_rect_port_shell(outer, wall, center, opening, segments);
            let stats = compute_mesh_stats(&tris);
            assert!(
                stats.manifold_edges_ok,
                "independent rect {segments}-seg shell not manifold: {stats:?}"
            );
            tri_count = stats.triangle_count;
            let stl = parse_stl_bytes(format_ascii_stl("port", &tris).as_bytes()).unwrap();
            let mf = parse_3mf_bytes(&build_3mf_bytes("port", &tris).unwrap()).unwrap();
            for parsed in [stl, mf] {
                let start = Instant::now();
                let hit = std::hint::black_box(parsed.iter().any(|tri| corridor.intersects(tri)));
                times.push(start.elapsed().as_nanos());
                assert_eq!(
                    hit, expect_hit,
                    "rect port seg={segments} intrusion={intrusion}"
                );
            }
        }
        times.sort_unstable();
        let p95_ns = times[(times.len() * 95).div_ceil(100) - 1];
        println!("rect_tessellation usb_c_11x6.2 seg={segments} tris={tri_count} p95_ns={p95_ns}");
    }
}

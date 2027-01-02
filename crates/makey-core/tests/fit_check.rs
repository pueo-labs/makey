//! Breaks a real exported case in many ways and expects the fit check to notice.
//!
//! The meshes in `fixtures/` come from `makey make` on `fixtures/fit.build.json`.
//! After changing the case, regenerate them: run `makey make` on that file and
//! `gzip -9n` its `base.stl` and `lid.stl`.
use makey_core::build::case::{self, Home, Layout};
use makey_core::build::design;
use makey_core::build::fit;
use makey_core::build::library::library;
use makey_core::cad::{ParsedMesh, Triangle, compute_mesh_stats, parse_stl_bytes};
use std::io::Read;

const BED: [f64; 3] = [180.0; 3];

fn mesh(gz: &[u8]) -> Vec<Triangle> {
    let mut raw = Vec::new();
    flate2::read::GzDecoder::new(gz)
        .read_to_end(&mut raw)
        .unwrap();
    parse_stl_bytes(&raw).unwrap()
}

fn sample() -> (Layout, Vec<Triangle>, Vec<Triangle>) {
    let file = serde_json::from_str(include_str!("fixtures/fit.build.json")).unwrap();
    let d = design::resolve(library(), &file).unwrap();
    (
        case::layout(&d).unwrap(),
        mesh(include_bytes!("fixtures/fit-base.stl.gz")),
        mesh(include_bytes!("fixtures/fit-lid.stl.gz")),
    )
}

fn codes(l: &Layout, base: &[Triangle], lid: &[Triangle], bed: [f64; 3]) -> Vec<&'static str> {
    let parsed = |t: &[Triangle]| ParsedMesh {
        stats: compute_mesh_stats(t),
        triangles: t.to_vec(),
    };
    let mut c: Vec<_> = fit::check(l, &parsed(base), &parsed(lid), bed)
        .into_iter()
        .map(|f| f.code)
        .collect();
    c.sort_unstable();
    c.dedup();
    c
}

/// A closed block of stray plastic.
fn block(center: [f64; 3], half: [f64; 3]) -> Vec<Triangle> {
    let v = |i: usize| -> [f64; 3] {
        std::array::from_fn(|k| center[k] + if i >> k & 1 == 1 { half[k] } else { -half[k] })
    };
    [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ]
    .iter()
    .flat_map(|q| {
        [
            Triangle {
                v: [v(q[0]), v(q[1]), v(q[2])],
            },
            Triangle {
                v: [v(q[0]), v(q[2]), v(q[3])],
            },
        ]
    })
    .collect()
}

fn with(mesh: &[Triangle], extra: Vec<Triangle>) -> Vec<Triangle> {
    mesh.iter().copied().chain(extra).collect()
}

#[test]
fn the_sample_case_fits() {
    let (l, base, lid) = sample();
    assert_eq!(codes(&l, &base, &lid, BED), Vec::<&str>::new());
}

fn has(c: Vec<&str>, want: &str) {
    assert!(c.contains(&want), "wanted {want}, got {c:?}");
}

#[test]
fn bad_meshes_and_covered_openings_are_caught() {
    let (l, base, lid) = sample();

    has(codes(&l, &base[1..], &lid, BED), "CASE_NOT_WATERTIGHT");
    has(codes(&l, &base, &lid, [60.0; 3]), "CASE_TOO_BIG_TO_PRINT");
    let bigger: Vec<Triangle> = base
        .iter()
        .map(|t| Triangle {
            v: t.v.map(|p| p.map(|x| x * 1.01)),
        })
        .collect();
    has(codes(&l, &bigger, &lid, BED), "CASE_WRONG_SIZE");

    // Plastic in front of the USB socket.
    let usb = block(
        [l.wall / 2.0, l.ports[0].at[0], l.ports[0].at[1]],
        [0.5, 1.0, 1.0],
    );
    has(codes(&l, &with(&base, usb), &lid, BED), "USB_BLOCKED");

    // A rib across each opening in the lid.
    for h in &l.lid_holes {
        let c = match h {
            case::LidHole::Round { at, .. } => *at,
            case::LidHole::Rect { min, max, .. } => {
                [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0]
            }
        };
        let rib = block([c[0], c[1], l.base_h + 1.0], [0.3, 1.0, 0.3]);
        has(codes(&l, &base, &with(&lid, rib), BED), "OPENING_BLOCKED");
    }
}

#[test]
fn plastic_in_or_in_front_of_any_component_is_caught() {
    let (l, base, lid) = sample();
    // A turned component is covered by several boxes; one of them is enough.
    let mut seen = std::collections::BTreeSet::new();
    for e in &l.envelopes {
        if !seen.insert((&e.owner, &e.what)) {
            continue;
        }
        let mid: [f64; 3] = std::array::from_fn(|k| (e.min[k] + e.max[k]) / 2.0);
        let speck = block(mid, [0.2; 3]);
        has(codes(&l, &with(&base, speck), &lid, BED), "CASE_COLLISION");
        let (base2, lid2) = match e.home {
            Home::Base => (
                with(&base, block([mid[0], mid[1], e.max[2] + 0.5], [0.2; 3])),
                lid.clone(),
            ),
            Home::Lid => (
                base.clone(),
                with(&lid, block([mid[0], mid[1], e.min[2] - 0.5], [0.2; 3])),
            ),
        };
        has(codes(&l, &base2, &lid2, BED), "CASE_CANNOT_ASSEMBLE");
    }
}

#[test]
fn missing_posts_and_blocked_screw_holes_are_caught() {
    let (l, base, lid) = sample();
    for i in 0..l.mounts.len() {
        // A post printed 3 mm from where the board's hole is.
        let mut moved = l.clone();
        moved.mounts[i].at[0] += 3.0;
        has(codes(&moved, &base, &lid, BED), "MOUNT_NO_SUPPORT");
        // A screw hole that closed up.
        let m = &l.mounts[i];
        if m.screw {
            let (dir, in_base) = match m.home {
                Home::Base => (-1.0, true),
                Home::Lid => (1.0, false),
            };
            let plug = block([m.at[0], m.at[1], m.seat_z + dir * 2.0], [0.4, 0.4, 0.4]);
            let (b, t) = if in_base {
                (with(&base, plug), lid.clone())
            } else {
                (base.clone(), with(&lid, plug))
            };
            has(codes(&l, &b, &t, BED), "MOUNT_NO_SCREW_HOLE");
        }
    }
}

#[test]
fn parts_in_the_same_place_are_caught() {
    let (l, base, lid) = sample();
    let mut crowded = l.clone();
    let other = crowded
        .envelopes
        .iter()
        .position(|e| e.owner != crowded.envelopes[0].owner)
        .unwrap();
    crowded.envelopes[other].min = crowded.envelopes[0].min;
    crowded.envelopes[other].max = crowded.envelopes[0].max;
    has(codes(&crowded, &base, &lid, BED), "PARTS_OVERLAP");
}

#[test]
fn a_missing_board_frame_is_found() {
    let (mut l, base, lid) = sample();
    let c = l.envelopes[0].max;
    let fence = [c[0] + 0.3, 20.0, 2.0, c[0] + 1.9, 22.0, 7.0];
    l.fences.push(fence);
    assert!(codes(&l, &base, &lid, BED).contains(&"BOARD_LOOSE"));
    let mid = std::array::from_fn(|i| (fence[i] + fence[i + 3]) / 2.0);
    let half = std::array::from_fn(|i| (fence[i + 3] - fence[i]) / 2.0);
    let held = with(&base, block(mid, half));
    assert!(!codes(&l, &held, &lid, BED).contains(&"BOARD_LOOSE"));
}

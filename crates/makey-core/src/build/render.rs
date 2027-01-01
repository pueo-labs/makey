//! Small software renderer: an exploded picture of the case with its parts, so
//! people and agents can look at a design before printing it.
use super::case::{Home, Layout};
use crate::cad::Triangle;
use crate::error::MakeyResult;

type Rgb = [f64; 3];
const SS: usize = 2;

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<Rgb>,
    z: Vec<f64>,
}

impl Canvas {
    fn tri(&mut self, p: [[f64; 3]; 3], color: Rgb) {
        let area =
            (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1]);
        if area.abs() < 1e-9 {
            return;
        }
        let lo = |i: usize| p[0][i].min(p[1][i]).min(p[2][i]).floor().max(0.0) as usize;
        let hi = |i: usize, m: usize| {
            (p[0][i].max(p[1][i]).max(p[2][i]).ceil().max(0.0) as usize).min(m.saturating_sub(1))
        };
        for y in lo(1)..=hi(1, self.h) {
            for x in lo(0)..=hi(0, self.w) {
                let (fx, fy) = (x as f64 + 0.5, y as f64 + 0.5);
                let e = |a: [f64; 3], b: [f64; 3]| {
                    ((b[0] - a[0]) * (fy - a[1]) - (fx - a[0]) * (b[1] - a[1])) / area
                };
                let (u, v, w) = (e(p[1], p[2]), e(p[2], p[0]), e(p[0], p[1]));
                if u < 0.0 || v < 0.0 || w < 0.0 {
                    continue;
                }
                let z = u * p[0][2] + v * p[1][2] + w * p[2][2];
                let i = y * self.w + x;
                if z > self.z[i] {
                    self.z[i] = z;
                    self.px[i] = color;
                }
            }
        }
    }
}

fn box_tris(a: [f64; 3], b: [f64; 3]) -> Vec<Triangle> {
    let v = |i: usize| {
        [
            if i & 1 == 0 { a[0] } else { b[0] },
            if i & 2 == 0 { a[1] } else { b[1] },
            if i & 4 == 0 { a[2] } else { b[2] },
        ]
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

/// Exploded three-quarter view as PNG bytes.
pub fn exploded_png(l: &Layout, base: &[Triangle], lid: &[Triangle]) -> MakeyResult<Vec<u8>> {
    // Base, its parts, the lid's parts, and the lid, from bottom to top.
    let height = |home: Home| {
        let z = l.envelopes.iter().filter(|e| e.home == home);
        let (lo, hi) = z.fold((f64::MAX, f64::MIN), |(lo, hi), e| {
            (lo.min(e.min[2]), hi.max(e.max[2]))
        });
        if hi > lo { [lo, hi] } else { [l.base_h; 2] }
    };
    let gap = 22.0;
    let (low, high) = (height(Home::Base), height(Home::Lid));
    let low_lift = l.base_h + gap - low[0];
    let high_lift = (low[1] + low_lift + gap - high[0]).max(0.0);
    let lift = high[1] + high_lift + gap - l.base_h;
    let mut scene: Vec<(Triangle, Rgb)> = Vec::new();
    let shift = |t: &Triangle, dz: f64| Triangle {
        v: t.v.map(|p| [p[0], p[1], p[2] + dz]),
    };
    scene.extend(base.iter().map(|t| (*t, [0.42, 0.55, 0.68])));
    scene.extend(lid.iter().map(|t| (shift(t, lift), [0.85, 0.72, 0.45])));
    for e in &l.envelopes {
        let color = if e.what == "PCB" {
            [0.16, 0.42, 0.30]
        } else {
            [0.78, 0.78, 0.80]
        };
        let dz = if e.home == Home::Lid {
            high_lift
        } else {
            low_lift
        };
        scene.extend(box_tris(e.min, e.max).iter().map(|t| (shift(t, dz), color)));
    }
    let (w, h) = (900 * SS, 760 * SS);
    let (ca, sa) = (-0.62_f64).sin_cos();
    let (cb, sb) = (0.55_f64.cos(), 0.55_f64.sin());
    let view = |p: [f64; 3]| {
        let (x, y) = (p[0] * sa - p[1] * ca, p[0] * ca + p[1] * sa);
        [x, -(p[2] * cb + y * sb), p[2] * sb - y * cb]
    };
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for (t, _) in &scene {
        for p in t.v.map(view) {
            for i in 0..2 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
    }
    let m = 24.0 * SS as f64;
    let s = ((w as f64 - 2.0 * m) / (hi[0] - lo[0])).min((h as f64 - 2.0 * m) / (hi[1] - lo[1]));
    let off = [
        (w as f64 - s * (hi[0] - lo[0])) / 2.0,
        (h as f64 - s * (hi[1] - lo[1])) / 2.0,
    ];
    let mut c = Canvas {
        w,
        h,
        px: vec![[0.97, 0.97, 0.96]; w * h],
        z: vec![f64::MIN; w * h],
    };
    for (t, color) in &scene {
        let p = t.v.map(view);
        let (a, b): ([f64; 3], [f64; 3]) = (
            std::array::from_fn(|i| p[1][i] - p[0][i]),
            std::array::from_fn(|i| p[2][i] - p[0][i]),
        );
        let n = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
        let light = ((n[0] * -0.35 + n[1] * -0.6 + n[2] * 0.72) / len).abs();
        let k = 0.45 + 0.6 * light;
        c.tri(
            p.map(|q| {
                [
                    (q[0] - lo[0]) * s + off[0],
                    (q[1] - lo[1]) * s + off[1],
                    q[2],
                ]
            }),
            color.map(|v| (v * k).min(1.0)),
        );
    }
    let (ow, oh) = (w / SS, h / SS);
    let mut rgb = Vec::with_capacity(ow * oh * 3);
    for y in 0..oh {
        for x in 0..ow {
            let mut sum = [0.0; 3];
            for i in 0..SS * SS {
                let px = c.px[(y * SS + i / SS) * w + x * SS + i % SS];
                sum = std::array::from_fn(|k| sum[k] + px[k]);
            }
            rgb.extend(sum.map(|v| (v / (SS * SS) as f64 * 255.0) as u8));
        }
    }
    png(ow as u32, oh as u32, &rgb)
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |mut c, &b| {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 == 1 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        c
    })
}

fn png(w: u32, h: u32, rgb: &[u8]) -> MakeyResult<Vec<u8>> {
    let stride = w as usize * 3;
    let mut raw = Vec::with_capacity(rgb.len() + h as usize);
    for row in rgb.chunks(stride) {
        // "Sub" filter: flat areas become zeros and compress well.
        raw.push(1);
        raw.extend((0..stride).map(|i| row[i].wrapping_sub(if i >= 3 { row[i - 3] } else { 0 })));
    }
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    std::io::Write::write_all(&mut enc, &raw)?;
    let data = enc.finish()?;
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    for (kind, body) in [(b"IHDR", &ihdr), (b"IDAT", &data), (b"IEND", &Vec::new())] {
        out.extend((body.len() as u32).to_be_bytes());
        let mut chunk = kind.to_vec();
        chunk.extend(body);
        out.extend(&chunk);
        out.extend(crc32(&chunk).to_be_bytes());
    }
    Ok(out)
}

/// A 128x64 one-bit screen, enlarged, as PNG bytes.
pub fn screen_png(bits: &[u8]) -> MakeyResult<Vec<u8>> {
    const K: usize = 4;
    let mut rgb = Vec::with_capacity(128 * 64 * K * K * 3);
    for y in 0..64 * K {
        for x in 0..128 * K {
            let (px, py) = (x / K, y / K);
            let on = bits
                .get(py * 16 + px / 8)
                .is_some_and(|b| b & (0x80 >> (px % 8)) != 0);
            rgb.extend(if on { [225, 240, 255] } else { [10, 14, 20] });
        }
    }
    png((128 * K) as u32, (64 * K) as u32, &rgb)
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let v = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(v >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub(crate) fn envelope_triangles(min: [f64; 3], max: [f64; 3]) -> Vec<Triangle> {
    box_tris(min, max)
}

//! Triangle contact with a plug or button corridor, restricted to the face wall.
use super::Triangle;

type Point = [f64; 3];

pub(crate) struct Corridor {
    axes: [usize; 3],
    surface: f64,
    sign: f64,
    center: [f64; 2],
    half: [f64; 2],
    wall: f64,
    round: bool,
}

impl Corridor {
    pub(crate) fn port(
        face: &str,
        outer: Point,
        wall: f64,
        center: [f64; 2],
        size: [f64; 2],
    ) -> Self {
        let (axes, surface, sign) = match face {
            "front_x_min" => ([1, 2, 0], 0., 1.),
            "back_x_max" => ([1, 2, 0], outer[0], -1.),
            "left_y_min" => ([0, 2, 1], 0., 1.),
            "right_y_max" => ([0, 2, 1], outer[1], -1.),
            "top_z_max" => ([0, 1, 2], outer[2], -1.),
            _ => unreachable!("face checked before verifying connector mesh"),
        };
        // Allow for coordinate rounding. Keep even very small required spans positive.
        let half = size.map(|s| s * 0.5 - 0.01_f64.min(s * 0.05));
        Self {
            axes,
            surface,
            sign,
            center,
            half,
            wall,
            round: false,
        }
    }
    pub(crate) fn button(outer: Point, wall: f64, center: [f64; 2], diameter: f64) -> Self {
        // The OpenSCAD exporter inscribes a 32-sided polygon. Check its inradius,
        // with the same rounding allowance as the rectangular openings.
        let inner = diameter * (std::f64::consts::PI / 32.).cos();
        Self {
            round: true,
            ..Self::port("top_z_max", outer, wall, center, [inner; 2])
        }
    }
    pub(crate) fn intersects(&self, tri: &Triangle) -> bool {
        let [u, v, d] = self.axes;
        let points = tri.v.map(|p| {
            [
                p[u] - self.center[0],
                p[v] - self.center[1],
                (p[d] - self.surface) * self.sign,
            ]
        });
        for (axis, &r) in self.half.iter().enumerate() {
            if points.iter().all(|p| p[axis] > r) || points.iter().all(|p| p[axis] < -r) {
                return false;
            }
        }
        if points.iter().all(|p| p[2] < 0.) || points.iter().all(|p| p[2] > self.wall) {
            return false;
        }
        if points.iter().all(|p| (0.0..=self.wall).contains(&p[2])) {
            return self.overlaps(&points);
        }
        let mut first = [[0.; 3]; 5];
        let mut second = first;
        let n = clip(&points, 0., 1., &mut first);
        let n = clip(&first[..n], self.wall, -1., &mut second);
        n > 0 && self.overlaps(&second[..n])
    }

    fn overlaps(&self, poly: &[Point]) -> bool {
        // The clipped projection is convex. Retest the face axes after clipping.
        let [w, h] = self.half;
        if poly.iter().all(|p| p[0] > w)
            || poly.iter().all(|p| p[0] < -w)
            || poly.iter().all(|p| p[1] > h)
            || poly.iter().all(|p| p[1] < -h)
        {
            return false;
        }
        let (mut positive, mut negative) = (false, false);
        let mut prev = poly[poly.len() - 1];
        for &p in poly {
            let [x, y, _] = prev;
            let (dx, dy) = (p[0] - x, p[1] - y);
            prev = p;
            if self.round {
                // The closest point is on an edge unless the polygon contains the center.
                let side = x * dy - y * dx;
                positive |= side > 0.;
                negative |= side < 0.;
                let len = dx * dx + dy * dy;
                let t = if len == 0. {
                    0.
                } else {
                    (-(x * dx + y * dy) / len).clamp(0., 1.)
                };
                if (x + t * dx).powi(2) + (y + t * dy).powi(2) <= w * w {
                    return true;
                }
            } else {
                // Remaining separating axes are the polygon edge normals.
                let limit = w * dy.abs() + h * dx.abs();
                if poly.iter().all(|q| q[0] * dy - q[1] * dx > limit)
                    || poly.iter().all(|q| q[0] * dy - q[1] * dx < -limit)
                {
                    return false;
                }
            }
        }
        !self.round || positive != negative
    }
}

// A half-space adds at most one vertex to a convex polygon. Two parallel
// cuts on a triangle therefore need at most five slots, including tangencies.
fn clip(input: &[Point], depth: f64, sign: f64, out: &mut [Point; 5]) -> usize {
    let Some(&last) = input.last() else { return 0 };
    let mut prev = last;
    let mut n = 0;
    for &p in input {
        if (prev[2] < depth && p[2] > depth) || (prev[2] > depth && p[2] < depth) {
            let t = (depth - prev[2]) / (p[2] - prev[2]);
            out[n] = [
                prev[0] + t * (p[0] - prev[0]),
                prev[1] + t * (p[1] - prev[1]),
                depth,
            ];
            n += 1;
        }
        if (p[2] - depth) * sign >= 0. {
            out[n] = p;
            n += 1
        }
        prev = p;
    }
    n
}

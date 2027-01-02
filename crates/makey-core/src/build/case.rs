//! Places parts in a two-part case and writes the parameters for `case.py`.
use super::carrier;
use super::design::{Design, Placed};
use super::library::{Opening, Part};
use crate::error::{MakeyError, MakeyResult};
use serde::Serialize;
use serde_json::{Value, json};

pub const CASE_PY: &str = include_str!("../../templates/case.py");
pub const PCB_MM: f64 = 1.6;
pub const LID_MM: f64 = 2.6;
/// Female 2.54 mm header (8.5) plus the male header's plastic spacer (2.5).
pub const SOCKET_STACK_MM: f64 = 11.0;
const FLOOR_GAP: f64 = 5.0;
pub const POST_OD: f64 = 4.4;
/// Thread-forming pilot for an M2 screw in printed plastic.
pub const PILOT: f64 = 1.6;
const CORNER: f64 = 6.4;
/// Keeps parts clear of the lid screw posts in the corners.
const Y_MARGIN: f64 = CORNER + 0.6;
/// A STEMMA QT plug and its first bend need this much room past the board edge.
const PLUG_ROOM: f64 = 9.0;
const CABLE_GAP: f64 = 4.0;
/// Least plastic left between two openings in a wall.
const RIB: f64 = 2.0;
/// Between a Raspberry Pi and parts beside its header.
const HEADER_ROOM: f64 = 4.0;
const PANEL_BUTTON: [f64; 2] = [20.0, 20.0];
const PANEL_BUTTON_DEPTH: f64 = 20.0;
/// USB-C plug overmold limit is 12.35 x 6.5 mm (USB Type-C specification).
pub const USB_PLUG: [f64; 2] = [12.4, 6.6];
const USB_CUT: [f64; 2] = [13.4, 7.6];
/// Pilot and post for the M2.5 stand-offs that hold a board above a Raspberry Pi.
const STANDOFF_PILOT: f64 = 2.1;
const STANDOFF_POST: f64 = 5.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Home {
    Base,
    Lid,
}

/// A solid that must fit: a PCB, a tall component or a panel part's body.
#[derive(Debug, Clone, Serialize)]
pub struct Envelope {
    pub owner: String,
    pub what: String,
    pub home: Home,
    pub min: [f64; 3],
    pub max: [f64; 3],
}

#[derive(Debug, Clone, Serialize)]
pub struct Mount {
    pub owner: String,
    pub home: Home,
    pub at: [f64; 2],
    /// Height of the PCB face that rests on the post.
    pub seat_z: f64,
    pub screw: bool,
    /// Hole for the thread, and the post around it.
    pub pilot: f64,
    pub post: f64,
}

/// An opening in a side wall that a plug passes through.
#[derive(Debug, Clone, Serialize)]
pub struct PortCut {
    pub name: String,
    pub side: String,
    /// Centre along the wall, and its height.
    pub at: [f64; 2],
    pub cut: [f64; 2],
    /// What has to get through.
    pub plug: [f64; 2],
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum LidHole {
    Round {
        owner: String,
        at: [f64; 2],
        clear: f64,
        cut: f64,
    },
    Rect {
        owner: String,
        min: [f64; 2],
        max: [f64; 2],
        margin: f64,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct Layout {
    pub outer: [f64; 3],
    pub wall: f64,
    pub base_h: f64,
    pub envelopes: Vec<Envelope>,
    pub mounts: Vec<Mount>,
    pub lid_holes: Vec<LidHole>,
    pub ports: Vec<PortCut>,
    /// Low walls around a board that has no screw holes.
    pub fences: Vec<[f64; 6]>,
    pub cable_exits: Vec<[f64; 6]>,
    pub vents: Vec<[f64; 6]>,
    /// STEMMA QT socket positions: (owner, home, x, y, z).
    pub sockets: Vec<(String, Home, [f64; 3])>,
    pub screws: usize,
    /// The one cable length that joins to this controller, if there is only one.
    pub first_cable: Option<u32>,
}

impl Layout {
    /// The hole in the wall for a port.
    fn port_box(&self, p: &PortCut) -> [f64; 6] {
        let [half, tall] = p.cut.map(|v| v / 2.0);
        let (z0, z1) = (p.at[1] - tall, p.at[1] + tall);
        let (a, b) = (p.at[0] - half, p.at[0] + half);
        let w = self.outer[0];
        match p.side.as_str() {
            "left" => [-0.5, a, z0, self.wall + 0.5, b, z1],
            "right" => [w - self.wall - 0.5, a, z0, w + 0.5, b, z1],
            _ => [a, -0.5, z0, b, self.wall + 0.5, z1],
        }
    }
}

struct Item<'a> {
    id: String,
    part: Option<&'a Part>,
    size: [f64; 2],
    /// left, right, bottom, top clearances.
    margin: [f64; 4],
    at: [f64; 2],
}

impl Item<'_> {
    fn full(&self) -> [f64; 2] {
        [
            self.size[0] + self.margin[0] + self.margin[1],
            self.size[1] + self.margin[2] + self.margin[3],
        ]
    }
}

fn margins(part: &Part, flip: bool) -> [f64; 4] {
    let mut m = [1.5; 4];
    for q in &part.qt {
        let i = match (q.side.as_str(), flip) {
            ("left", false) | ("right", true) => 0,
            ("right", false) | ("left", true) => 1,
            ("bottom", _) => 2,
            _ => 3,
        };
        m[i] = PLUG_ROOM;
    }
    m
}

fn flipped(p: &Part) -> bool {
    p.face == "bottom"
}

fn item(p: &Placed) -> Option<Item<'_>> {
    let (size, margin) = match p.part.mount.as_str() {
        "panel" => (PANEL_BUTTON, [1.5; 4]),
        "lid" | "base" => (p.part.size_mm?, margins(&p.part, flipped(&p.part))),
        _ => return None,
    };
    Some(Item {
        id: p.id.clone(),
        part: Some(&p.part),
        size,
        margin,
        at: [0.0; 2],
    })
}

/// Rows from the top of the lid down, each row centred.
fn pack_lid(items: &mut [Item], limit: f64) -> [f64; 2] {
    let mut rows: Vec<(Vec<usize>, f64, f64)> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let [w, h] = it.full();
        match rows.last_mut() {
            Some((ids, rw, rh)) if *rw + w <= limit + 1e-6 => {
                ids.push(i);
                *rw += w;
                *rh = rh.max(h);
            }
            _ => rows.push((vec![i], w, h)),
        }
    }
    let width = rows.iter().map(|r| r.1).fold(0.0, f64::max);
    let height: f64 = rows.iter().map(|r| r.2).sum();
    let mut y = height;
    for (ids, rw, rh) in rows {
        y -= rh;
        let mut x = (width - rw) / 2.0;
        for i in ids {
            let [w, h] = items[i].full();
            items[i].at = [
                x + items[i].margin[0],
                y + (rh - h) / 2.0 + items[i].margin[2],
            ];
            x += w;
        }
    }
    [width, height]
}

/// Columns to the right of the controller, which stays against the left wall.
fn pack_base(items: &mut [Item], limit: f64) -> [f64; 2] {
    let (mut x, mut y, mut col, mut height) = (0.0, 0.0, 0.0_f64, 0.0_f64);
    for (i, it) in items.iter_mut().enumerate() {
        let [w, h] = it.full();
        if i == 1 || (i > 1 && y + h > limit + 1e-6) {
            x += col;
            y = 0.0;
            col = 0.0;
        }
        it.at = [x + it.margin[0], y + it.margin[2]];
        y += h;
        col = col.max(w);
        height = height.max(y);
    }
    [x + col, height]
}

pub fn layout(d: &Design) -> MakeyResult<Layout> {
    let t = d.case.wall_mm;
    let board_size = d
        .board
        .size_mm
        .ok_or_else(|| MakeyError::InvalidInput(format!("board '{}' has no size", d.board.id)))?;
    let plan = d.carrier.then(|| carrier::plan(d));
    let mut base: Vec<Item> = vec![Item {
        id: "controller".into(),
        part: None,
        size: plan.as_ref().map_or(board_size, |c| c.size),
        margin: match d.board.is_pi() {
            // Sockets reach 3 mm past the right edge, the memory card 2.6 mm
            // past the left one.
            true => [3.0, 3.5, 0.0, 0.0],
            false => [1.5, 3.0, 0.0, 0.0],
        },
        at: [0.0; 2],
    }];
    if d.board.is_pi() {
        base[0].size[0] = board_size[0];
    }
    let mut lid = Vec::new();
    for p in &d.parts {
        match (p.part.mount.as_str(), item(p)) {
            ("base", Some(i)) => base.push(i),
            (_, Some(i)) => lid.push(i),
            _ => {}
        }
    }
    // Displays read best at the top.
    lid.sort_by_key(|i| i.part.is_none_or(|p| p.kind != "display"));

    // Try every sensible row width and column height; keep the most compact.
    let mut widths: Vec<f64> = vec![0.0];
    for a in 0..lid.len() {
        let mut sum = 0.0;
        for i in &lid[a..] {
            sum += i.full()[0];
            widths.push(sum);
        }
    }
    let mut heights: Vec<f64> = vec![base[0].full()[1]];
    for a in 1..base.len() {
        let mut sum = 0.0;
        for i in &base[a..] {
            sum += i.full()[1];
            heights.push(sum);
        }
    }
    let score = |w: f64, h: f64| {
        let (w, h) = (w + 2.0 * t, h + 2.0 * (t + Y_MARGIN));
        let aspect = (w / h).max(h / w);
        w * h * (1.0 + 0.3 * (aspect - 1.7).max(0.0))
    };
    // A board with sockets on its right edge needs the wall right beside it, so
    // everything else goes above it instead of to its right.
    let pi = d.board.is_pi();
    let column = base[0].full();
    if pi {
        widths.retain(|w| *w <= column[0]);
        heights.truncate(1);
    }
    let pack_base = |base: &mut [Item], limit: f64| -> [f64; 2] {
        if !pi {
            return pack_base(base, limit);
        }
        let (first, rest) = base.split_at_mut(1);
        first[0].at = [first[0].margin[0], first[0].margin[2]];
        if rest.is_empty() {
            return column;
        }
        let size = pack_lid(rest, column[0]);
        for i in rest {
            i.at[0] += (column[0] - size[0]) / 2.0;
            i.at[1] += column[1] + HEADER_ROOM;
        }
        [column[0], column[1] + HEADER_ROOM + size[1]]
    };
    let mut best = (f64::MAX, 0.0, 0.0);
    for &wl in &widths {
        let l = pack_lid(&mut lid, wl);
        for &hl in &heights {
            let b = pack_base(&mut base, hl);
            let s = score(l[0].max(b[0]), l[1].max(b[1]));
            if s < best.0 - 1e-6 {
                best = (s, wl, hl);
            }
        }
    }
    let l = pack_lid(&mut lid, best.1);
    let b = pack_base(&mut base, best.2);
    let outside = d
        .parts
        .iter()
        .filter(|p| p.part.mount == "external")
        .count();
    // Deep enough for one cable opening per outside part.
    let (iw, ih) = (l[0].max(b[0]), l[1].max(b[1]).max(outside as f64 * 13.0));
    for i in &mut lid {
        i.at[0] += t + (iw - l[0]) / 2.0;
        i.at[1] += t + Y_MARGIN + (ih - l[1]) / 2.0;
    }
    for i in &mut base {
        i.at[0] += t;
        // Sockets on the lower edge must stay near the wall.
        i.at[1] += t + Y_MARGIN + if pi { 0.0 } else { (ih - b[1]) / 2.0 };
    }
    let (w, depth) = (iw + 2.0 * t, ih + 2.0 * (t + Y_MARGIN));

    let mut out = Layout {
        outer: [w, depth, 0.0],
        wall: t,
        base_h: 0.0,
        envelopes: vec![],
        mounts: vec![],
        lid_holes: vec![],
        ports: vec![],
        fences: vec![],
        cable_exits: vec![],
        vents: vec![],
        sockets: vec![],
        screws: 4,
        first_cable: d.board.is_pi().then_some(150),
    };

    // Controller, on a carrier or straight on posts.
    let c_at = base[0].at;
    let mut board_at = c_at;
    let mut board_z = t + FLOOR_GAP;
    if pi {
        raspberry_pi(&mut out, d, plan.as_ref(), board_at, board_z);
    } else if let Some(c) = &plan {
        push_box(
            &mut out,
            "carrier",
            "PCB",
            Home::Base,
            c_at,
            c.size,
            board_z,
        );
        for h in &c.holes {
            out.mounts
                .push(mount("carrier", Home::Base, add(c_at, *h), board_z, true));
        }
        for b in &c.tall {
            let (x, y) = (c_at[0], c_at[1]);
            out.envelopes.push(Envelope {
                owner: "carrier".into(),
                what: b.name.clone(),
                home: Home::Base,
                min: [x + b.rect[0], y + b.rect[1], board_z + PCB_MM],
                max: [x + b.rect[2], y + b.rect[3], board_z + PCB_MM + b.tall_mm],
            });
        }
        board_at = add(c_at, c.board_at);
        board_z += PCB_MM + SOCKET_STACK_MM;
    } else {
        for h in &d.board.holes {
            out.mounts.push(mount(
                "controller",
                Home::Base,
                add(board_at, [h[0], h[1]]),
                board_z,
                true,
            ));
        }
        if d.board.holes.is_empty() {
            cradle(&mut out, board_at, board_size, board_z);
        }
    }
    push_part(
        &mut out,
        "controller",
        &d.board,
        Home::Base,
        false,
        board_at,
        board_size,
        board_z,
    );
    if let Some(usb) = &d.board.usb {
        out.ports.push(PortCut {
            name: "USB-C".into(),
            side: "left".into(),
            at: [board_at[1] + usb.at[1], board_z + PCB_MM + 1.6],
            cut: USB_CUT,
            plug: USB_PLUG,
        });
    }
    for p in &d.board.ports {
        let along = usize::from(p.side != "bottom");
        out.ports.push(PortCut {
            name: p.name.clone(),
            side: p.side.clone(),
            at: [board_at[along] + p.at, board_z + PCB_MM + p.up],
            cut: p.cut,
            plug: p.cut.map(|v| v - 1.0),
        });
    }

    // Other base parts.
    for i in &base[1..] {
        let p = i.part.expect("base items after the controller have a part");
        let flip = flipped(p);
        let down = if flip { "top" } else { "bottom" };
        let under = p
            .tall
            .iter()
            .filter(|b| b.side == down)
            .map(|b| b.tall_mm + 1.0)
            .fold(FLOOR_GAP, f64::max);
        let z = t + under;
        push_part(&mut out, &i.id, p, Home::Base, flip, i.at, i.size, z);
        let mx = |x: f64| if flip { i.size[0] - x } else { x };
        for h in &p.holes {
            out.mounts.push(mount(
                &i.id,
                Home::Base,
                add(i.at, [mx(h[0]), h[1]]),
                z,
                true,
            ));
        }
        if p.holes.len() == 2 {
            // Screws along one edge only: rest the other edge on plain posts.
            let y = i.size[1] - p.holes[0][1];
            for h in &p.holes {
                out.mounts
                    .push(mount(&i.id, Home::Base, add(i.at, [mx(h[0]), y]), z, false));
            }
        }
    }
    // Lid parts are placed below z = 0 first; the lid height follows from them.
    for i in &lid {
        let p = i.part.expect("lid items have a part");
        if p.mount == "panel" {
            let c = add(i.at, [i.size[0] / 2.0, i.size[1] / 2.0]);
            out.envelopes.push(Envelope {
                owner: i.id.clone(),
                what: "button body".into(),
                home: Home::Lid,
                min: [c[0] - 8.0, c[1] - 8.0, out.base_h - PANEL_BUTTON_DEPTH],
                max: [c[0] + 8.0, c[1] + 8.0, out.base_h],
            });
            if let Some(Opening::Round { diameter_mm, .. }) = p.opening {
                out.lid_holes.push(LidHole::Round {
                    owner: i.id.clone(),
                    at: c,
                    clear: diameter_mm - 0.3,
                    cut: diameter_mm,
                });
            }
            continue;
        }
        let flip = flipped(p);
        let z = out.base_h - p.standoff_mm - PCB_MM;
        push_part(&mut out, &i.id, p, Home::Lid, flip, i.at, i.size, z);
        let map = |q: [f64; 2]| add(i.at, [if flip { i.size[0] - q[0] } else { q[0] }, q[1]]);
        for h in &p.holes {
            out.mounts.push(mount(
                &i.id,
                Home::Lid,
                map([h[0], h[1]]),
                out.base_h - p.standoff_mm,
                true,
            ));
        }
        match &p.opening {
            Some(Opening::Rect { min, max }) => {
                let (a, b) = (map(*min), map(*max));
                out.lid_holes.push(LidHole::Rect {
                    owner: i.id.clone(),
                    min: [a[0].min(b[0]), a[1]],
                    max: [a[0].max(b[0]), b[1]],
                    margin: 0.6,
                });
            }
            Some(Opening::Round {
                at: Some(at),
                diameter_mm,
            }) => out.lid_holes.push(LidHole::Round {
                owner: i.id.clone(),
                at: map(*at),
                clear: diameter_mm - 0.3,
                cut: *diameter_mm,
            }),
            _ => {}
        }
    }
    // Only parts directly above one another need their heights added up.
    let side = 3.0;
    let over = |a: &Envelope, b: &Envelope| {
        (0..2).all(|k| a.min[k] < b.max[k] + side && b.min[k] < a.max[k] + side)
    };
    let (mut low, mut high): (Vec<_>, Vec<_>) =
        out.envelopes.iter().partition(|e| e.home == Home::Base);
    low.sort_by(|a, b| b.max[2].total_cmp(&a.max[2]));
    high.sort_by(|a, b| a.min[2].total_cmp(&b.min[2]));
    let mut need = low.first().map_or(0.0, |e| e.max[2] + CABLE_GAP);
    need = need.max(high.first().map_or(0.0, |e| t + CABLE_GAP - e.min[2]));
    for a in &low {
        for b in high.iter().filter(|b| over(a, b)) {
            need = need.max(a.max[2] + CABLE_GAP - b.min[2]);
        }
    }
    out.base_h = (need * 2.0).ceil() / 2.0;
    out.outer[2] = out.base_h + LID_MM;
    for e in out.envelopes.iter_mut().filter(|e| e.home == Home::Lid) {
        e.min[2] += out.base_h;
        e.max[2] += out.base_h;
    }
    for m in out.mounts.iter_mut().filter(|m| m.home == Home::Lid) {
        m.seat_z += out.base_h;
    }
    for s in out.sockets.iter_mut().filter(|s| s.1 == Home::Lid) {
        s.2[2] += out.base_h;
    }
    out.screws += out
        .mounts
        .iter()
        .filter(|m| m.screw && m.pilot == PILOT)
        .count();

    // Wires to parts outside the case leave through the right wall.
    for n in 0..outside {
        let y = depth / 2.0 + (n as f64 - (outside as f64 - 1.0) / 2.0) * 13.0;
        let z = out.base_h - 8.0;
        out.cable_exits
            .push([w - t - 0.5, y - 4.5, z - 2.5, w + 0.5, y + 4.5, z + 2.5]);
    }
    if pi {
        // High in the long walls, clear of the sockets.
        let top = out.base_h - 3.0;
        for n in -5..=5 {
            let x = w / 2.0 + f64::from(n) * 6.0;
            for (y0, y1) in [(-0.5, t + 0.5), (depth - t - 0.5, depth + 0.5)] {
                out.vents.push([x - 1.0, y0, top - 7.0, x + 1.0, y1, top]);
            }
        }
    }
    for i in base[1..].iter().filter(|i| i.part.is_some_and(|p| p.vent)) {
        let mid = i.at[0] + i.size[0] / 2.0;
        for n in -2..=2 {
            let x = (mid + f64::from(n) * 5.0).clamp(t + CORNER + 2.0, w - t - CORNER - 2.0);
            for (y0, y1) in [(-0.5, t + 0.5), (depth - t - 0.5, depth + 0.5)] {
                out.vents
                    .push([x - 1.0, y0, t + 4.0, x + 1.0, y1, t + 16.0]);
            }
        }
    }
    // A slot close to another opening would leave a sliver that snaps.
    let solid: Vec<[f64; 6]> = out
        .ports
        .iter()
        .map(|p| out.port_box(p))
        .chain(out.cable_exits.iter().copied())
        .collect();
    out.vents.retain(|v| {
        !solid
            .iter()
            .any(|s| (0..3).all(|k| v[k] < s[k + 3] + RIB && s[k] < v[k + 3] + RIB))
    });
    let mut kept: Vec<[f64; 6]> = Vec::new();
    for v in std::mem::take(&mut out.vents) {
        if !kept
            .iter()
            .any(|s| (0..3).all(|k| v[k] < s[k + 3] + RIB && s[k] < v[k + 3] + RIB))
        {
            kept.push(v);
        }
    }
    out.vents = kept;

    Ok(out)
}

fn add(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn mount(owner: &str, home: Home, at: [f64; 2], seat_z: f64, screw: bool) -> Mount {
    Mount {
        owner: owner.into(),
        home,
        at,
        seat_z,
        screw,
        pilot: PILOT,
        post: POST_OD,
    }
}

/// A Raspberry Pi on posts, with what sits on its header: a custom board on
/// stand-offs, or the loose sockets of a cable.
fn raspberry_pi(out: &mut Layout, d: &Design, plan: Option<&carrier::Plan>, at: [f64; 2], z: f64) {
    for h in &d.board.holes {
        let mut m = mount("controller", Home::Base, add(at, [h[0], h[1]]), z, true);
        if plan.is_some() {
            (m.pilot, m.post) = (STANDOFF_PILOT, STANDOFF_POST);
        }
        out.mounts.push(m);
    }
    let Some(c) = plan else {
        if let Some(q) = d.board.qt.first().filter(|_| has_cables(d)) {
            let c = add(at, q.at);
            out.envelopes.push(Envelope {
                owner: "controller".into(),
                what: "cable sockets".into(),
                home: Home::Base,
                min: [c[0] - 4.0, c[1] - 2.6, z + PCB_MM + 8.6],
                max: [c[0] + 4.0, c[1] + 2.6, z + PCB_MM + 20.0],
            });
        }
        return;
    };
    let hat_z = z + PCB_MM + d.board.hat_gap_mm;
    push_box(out, "carrier", "PCB", Home::Base, at, c.size, hat_z);
    for b in &c.tall {
        out.envelopes.push(Envelope {
            owner: "carrier".into(),
            what: b.name.clone(),
            home: Home::Base,
            min: [at[0] + b.rect[0], at[1] + b.rect[1], hat_z + PCB_MM],
            max: [
                at[0] + b.rect[2],
                at[1] + b.rect[3],
                hat_z + PCB_MM + b.tall_mm,
            ],
        });
    }
}

/// Some part joins with a STEMMA QT cable.
pub fn has_cables(d: &Design) -> bool {
    d.parts.iter().any(|p| !p.part.qt.is_empty())
}

/// Four posts to sit on and a low wall at each corner. Foam tape holds it down.
fn cradle(out: &mut Layout, at: [f64; 2], size: [f64; 2], z: f64) {
    const GAP: f64 = 0.25;
    const THICK: f64 = 1.6;
    const LONG: f64 = 2.0;
    let (x0, y0) = (at[0] - GAP, at[1] - GAP);
    let (x1, y1) = (at[0] + size[0] + GAP, at[1] + size[1] + GAP);
    let (low, high) = (out.wall - 0.5, z + 1.0);
    for (px, py) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let post = |k: usize, far: i32| at[k] + if far == 1 { size[k] - 2.3 } else { 2.3 };
        out.mounts.push(mount(
            "controller",
            Home::Base,
            [post(0, px), post(1, py)],
            z,
            false,
        ));
        let (ya, yb) = if py == 0 {
            (y0, y0 + LONG)
        } else {
            (y1 - LONG, y1)
        };
        // The left ones grow out of the case wall, clear of the USB opening.
        out.fences.push(if px == 0 {
            [out.wall - 0.5, ya, low, x0, yb, high]
        } else {
            [x1, ya, low, x1 + THICK, yb, high]
        });
        let (ya, yb) = if py == 0 {
            (y0 - THICK, y0)
        } else {
            (y1, y1 + THICK)
        };
        let (xa, xb) = if px == 0 {
            (x0 + 1.0, x0 + 5.0)
        } else {
            (x1 - 5.0, x1 - 1.0)
        };
        out.fences.push([xa, ya, low, xb, yb, high]);
    }
}

#[allow(clippy::too_many_arguments)]
fn push_box(
    out: &mut Layout,
    owner: &str,
    what: &str,
    home: Home,
    at: [f64; 2],
    size: [f64; 2],
    z: f64,
) {
    out.envelopes.push(Envelope {
        owner: owner.into(),
        what: what.into(),
        home,
        min: [at[0], at[1], z],
        max: [at[0] + size[0], at[1] + size[1], z + PCB_MM],
    });
}

#[allow(clippy::too_many_arguments)]
fn push_part(
    out: &mut Layout,
    owner: &str,
    p: &Part,
    home: Home,
    flip: bool,
    at: [f64; 2],
    size: [f64; 2],
    z: f64,
) {
    push_box(out, owner, "PCB", home, at, size, z);
    for b in &p.tall {
        let (x0, x1) = if flip {
            (size[0] - b.rect[2], size[0] - b.rect[0])
        } else {
            (b.rect[0], b.rect[2])
        };
        let up = (b.side == "top") != flip;
        let (z0, z1) = if up {
            (z + PCB_MM, z + PCB_MM + b.tall_mm)
        } else {
            (z - b.tall_mm, z)
        };
        out.envelopes.push(Envelope {
            owner: owner.into(),
            what: b.name.clone(),
            home,
            min: [at[0] + x0, at[1] + b.rect[1], z0],
            max: [at[0] + x1, at[1] + b.rect[3], z1],
        });
    }
    for q in &p.qt {
        let x = if flip { size[0] - q.at[0] } else { q.at[0] };
        out.sockets
            .push((owner.into(), home, [at[0] + x, at[1] + q.at[1], z]));
    }
}

/// The features `case.py` needs, and nothing else.
pub fn case_json(name: &str, l: &Layout) -> Value {
    let r = |v: f64| (v * 1000.0).round() / 1000.0;
    let rb = |b: &[f64; 6]| b.map(r);
    let [w, d, _] = l.outer;
    let c = l.wall + CORNER / 2.0;
    let corners: Vec<Value> = [[c, c], [w - c, c], [c, d - c], [w - c, d - c]]
        .iter()
        .map(|p| json!({"x": r(p[0]), "y": r(p[1]), "size": CORNER, "pilot": PILOT, "depth": 8.0}))
        .collect();
    let mut cuts: Vec<Value> = l
        .ports
        .iter()
        .map(|p| json!({"what": p.name, "box": rb(&l.port_box(p))}))
        .collect();
    cuts.extend(
        l.cable_exits
            .iter()
            .map(|b| json!({"what": "cable exit", "box": rb(b)})),
    );
    cuts.extend(
        l.vents
            .iter()
            .map(|b| json!({"what": "vent", "box": rb(b)})),
    );
    let posts = |home: Home| l.mounts.iter().filter(move |m| m.home == home);
    json!({
        "name": name,
        "units": "mm",
        "outer": l.outer.map(r), "wall": l.wall, "lid": LID_MM, "base_h": r(l.base_h),
        "corner_radius": 3.0, "lid_screw_hole": 2.4,
        "corner_posts": corners,
        "base_posts": posts(Home::Base).map(|m| json!({
            "for": m.owner, "x": r(m.at[0]), "y": r(m.at[1]), "top": r(m.seat_z), "od": m.post,
            "pilot": if m.screw { m.pilot } else { 0.0 }, "depth": FLOOR_GAP,
        })).collect::<Vec<_>>(),
        "lid_posts": posts(Home::Lid).map(|m| {
            let length = l.base_h - m.seat_z;
            json!({"for": m.owner, "x": r(m.at[0]), "y": r(m.at[1]), "length": r(length), "od": POST_OD,
                   "pilot": PILOT, "depth": r((length + LID_MM - 1.0).min(6.0))})
        }).collect::<Vec<_>>(),
        "fences": l.fences.iter().map(rb).collect::<Vec<_>>(),
        "openings": l.lid_holes.iter().map(|h| match h {
            LidHole::Round { owner, at, cut, .. } => json!({"for": owner, "shape": "round", "x": r(at[0]), "y": r(at[1]), "d": cut}),
            LidHole::Rect { owner, min, max, margin } => json!({"for": owner, "shape": "rect",
                "x0": r(min[0] - margin), "y0": r(min[1] - margin), "x1": r(max[0] + margin), "y1": r(max[1] + margin)}),
        }).collect::<Vec<_>>(),
        "wall_cuts": cuts,
    })
}

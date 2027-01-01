//! A hand-solderable carrier PCB: sockets for the controller and labelled
//! connectors for every part that needs wires. Writes KiCad files; KiCad and a
//! router do the rest.
use super::design::{Design, Placed};
use super::library::TallBox;
use crate::schema::sha256_bytes;
use crate::temp::sanitize_comment_text;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

pub const ROUTE_PY: &str = include_str!("../../templates/route.py");
const P: f64 = 2.54;
const BOARD_Y: f64 = 2.0;
const HOLE: f64 = 2.2;
const SIGNAL_MM: f64 = 0.35;

#[derive(Debug, Clone)]
pub struct Pad {
    pub number: String,
    pub name: String,
    /// Offset from pad 1, y up.
    pub at: [f64; 2],
    pub net: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Comp {
    pub reference: String,
    pub value: String,
    pub footprint: String,
    pub at: [f64; 2],
    pub pads: Vec<Pad>,
    drill: f64,
    pad_mm: f64,
    /// Body rectangle relative to pad 1, drawn on the silkscreen.
    body: [f64; 4],
    /// Courtyards relative to pad 1.
    yards: Vec<[f64; 4]>,
    /// What to buy or why it is there.
    pub note: String,
}

impl Comp {
    /// What to ask a shop for.
    pub fn part_name(&self) -> String {
        match self.reference.chars().next() {
            Some('U' | 'J') => self.note.clone(),
            Some('R') => "330 ohm resistor, 1/4 W".into(),
            Some('C') => "470 uF electrolytic capacitor, 10 V or more, at most 10 mm wide".into(),
            _ => format!("{} diode", self.value),
        }
    }
    pub fn reference_note(&self) -> String {
        match self.reference.chars().next() {
            Some('U') => "(controller sockets, U1)".into(),
            Some('J') => format!("({}, for {})", self.reference, self.value),
            _ => format!("({}: {})", self.reference, self.note),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub size: [f64; 2],
    pub board_at: [f64; 2],
    pub holes: Vec<[f64; 2]>,
    pub tall: Vec<TallBox>,
    pub comps: Vec<Comp>,
    pub hole_mm: f64,
    /// Width of 5 V, LED and ground tracks.
    pub power_mm: f64,
    /// Sits on a Raspberry Pi's header instead of under the controller.
    pub on_top: bool,
}

fn tall(name: &str, rect: [f64; 4], h: f64) -> TallBox {
    TallBox {
        name: name.into(),
        side: "top".into(),
        rect,
        tall_mm: h,
    }
}

/// Net on the connector pin of a wired part.
fn net_for(p: &Placed, pin: &str) -> String {
    match pin {
        "GND" => "GND".into(),
        "5V" if p.part.driver == "neopixel" => "LED_5V".into(),
        "5V" => "+5V".into(),
        _ if p.part.driver == "neopixel" => format!("{}_DATA", p.id.to_uppercase()),
        _ => gpio_net(p),
    }
}

fn gpio_net(p: &Placed) -> String {
    format!("{}_SIG", p.id.to_uppercase())
}

/// KiCad gives every unused pin a net of its own, and its schematic check
/// expects the board to use the same name.
fn board_net(c: &Comp, p: &Pad) -> String {
    p.net.clone().unwrap_or_else(|| {
        format!(
            "unconnected-({}-{}-Pad{})",
            c.reference,
            p.name.replace('/', "{slash}"),
            p.number
        )
    })
}

fn two_pin(r: &str, value: &str, kind: &str, at: [f64; 2], nets: [&str; 2], note: &str) -> Comp {
    let (pitch, drill, pad, body, yard, names) = match kind {
        "CapRadial_D10_P5" => (
            5.0,
            1.0,
            2.0,
            [-2.5, -5.0, 7.5, 5.0],
            [-2.8, -5.3, 7.8, 5.3],
            ["+", "-"],
        ),
        "Diode_DO41" => (
            10.16,
            1.1,
            2.2,
            [2.5, -1.35, 7.66, 1.35],
            [-1.4, -1.6, 11.56, 1.6],
            ["K", "A"],
        ),
        _ => (
            10.16,
            0.9,
            1.8,
            [1.9, -1.25, 8.26, 1.25],
            [-1.2, -1.5, 11.36, 1.5],
            ["1", "2"],
        ),
    };
    Comp {
        reference: r.into(),
        value: value.into(),
        footprint: kind.into(),
        at,
        pads: (0..2)
            .map(|i| Pad {
                number: (i + 1).to_string(),
                name: names[i].into(),
                at: [pitch * i as f64, 0.0],
                net: Some(nets[i].into()),
            })
            .collect(),
        drill,
        pad_mm: pad,
        body,
        yards: vec![yard],
        note: note.into(),
    }
}

pub fn plan(d: &Design) -> Plan {
    if d.board.is_pi() {
        return plan_on_top(d);
    }
    let wired: Vec<&Placed> = d.parts.iter().filter(|p| p.part.wired.is_some()).collect();
    let leds: Vec<&Placed> = wired
        .iter()
        .copied()
        .filter(|p| p.part.driver == "neopixel")
        .collect();
    let [bw, bh] = d.board.size_mm.unwrap_or([50.8, 22.86]);
    let width = if leds.is_empty() { bw + 4.0 } else { bw + 20.0 };
    let strip_end = bw - 4.0;

    // Controller sockets; pad 1 of the footprint is the first header pin.
    let mut nets: BTreeMap<(String, u32), String> = BTreeMap::new();
    for p in &wired {
        for (pin, at) in &p.wires {
            let n = match pin.as_str() {
                "GND" => "GND".to_string(),
                "5V" => "+5V".to_string(),
                _ => gpio_net(p),
            };
            nets.insert((at.header.clone(), at.pin), n);
        }
    }
    let first = d.board.pins.first().map_or([0.0; 2], |p| p.at);
    let pads: Vec<Pad> = d
        .board
        .pins
        .iter()
        .map(|p| Pad {
            number: format!("{}{}", if p.header == "JP1" { "A" } else { "B" }, p.pin),
            name: if p.net.is_empty() {
                "NC".into()
            } else {
                p.net.clone()
            },
            at: [p.at[0] - first[0], p.at[1] - first[1]],
            net: nets.get(&(p.header.clone(), p.pin)).cloned(),
        })
        .collect();
    let mut yards = Vec::new();
    for h in ["A", "B"] {
        let xs: Vec<&Pad> = pads.iter().filter(|p| p.number.starts_with(h)).collect();
        let lo = xs.iter().map(|p| p.at[0]).fold(f64::MAX, f64::min);
        let hi = xs.iter().map(|p| p.at[0]).fold(f64::MIN, f64::max);
        let y = xs.first().map_or(0.0, |p| p.at[1]);
        yards.push([lo - 1.5, y - 1.5, hi + 1.5, y + 1.5]);
    }
    let mut comps = vec![Comp {
        reference: "U1".into(),
        value: d.board.id.clone(),
        footprint: "Feather_Sockets".into(),
        at: [first[0], BOARD_Y + first[1]],
        pads,
        drill: 1.0,
        pad_mm: 1.7,
        body: [-first[0] + 0.3, -first[1], bw - first[0], bh - first[1]],
        yards,
        note: "one 16-pin and one 12-pin female header, 2.54 mm".into(),
    }];

    let mut boxes = Vec::new();
    let mut x = 8.0;
    let mut y = BOARD_Y + bh + 5.0;
    for (i, p) in wired.iter().enumerate() {
        let pins = p
            .part
            .wired
            .as_ref()
            .map(|w| w.pins.clone())
            .unwrap_or_default();
        let w = P * (pins.len() - 1) as f64;
        if x + w > strip_end && x > 8.0 {
            x = 8.0;
            y += 9.0;
        }
        comps.push(Comp {
            reference: format!("J{}", i + 1),
            value: p.id.clone(),
            footprint: format!("Wires_1x{:02}", pins.len()),
            at: [x, y],
            pads: pins
                .iter()
                .enumerate()
                .map(|(k, pin)| Pad {
                    number: (k + 1).to_string(),
                    name: pin.clone(),
                    at: [P * k as f64, 0.0],
                    net: Some(net_for(p, pin)),
                })
                .collect(),
            drill: 1.0,
            pad_mm: 1.7,
            body: [-1.27, -1.27, w + 1.27, 1.27],
            yards: vec![[-1.5, -1.5, w + 1.5, 1.5]],
            note: format!(
                "{}-pin male header, or solder the wires directly",
                pins.len()
            ),
        });
        boxes.push(tall(
            &format!("J{} plug", i + 1),
            [x - 1.3, y - 1.3, x + w + 1.3, y + 1.3],
            15.0,
        ));
        x += w + 6.5;
    }
    let mut height = y + 6.0;
    if !leds.is_empty() {
        let lx = bw + 4.0;
        comps.push(two_pin(
            "C1",
            "470uF 10V",
            "CapRadial_D10_P5",
            [lx + 2.6, 13.0],
            ["LED_5V", "GND"],
            "the stripe is minus",
        ));
        boxes.push(tall("C1", [lx, 7.8, lx + 10.4, 18.2], 17.0));
        comps.push(two_pin(
            "D1",
            "1N4001",
            "Diode_DO41",
            [lx, 21.5],
            ["LED_5V", "+5V"],
            "lowers the LED supply to about 4.3 V so 3.3 V data is valid; the band goes to K",
        ));
        for (i, p) in leds.iter().enumerate() {
            comps.push(two_pin(
                &format!("R{}", i + 1),
                "330",
                "Resistor_Axial",
                [lx, 25.5 + 4.0 * i as f64],
                [&gpio_net(p), &net_for(p, "SIG")],
                "protects the first LED's data input",
            ));
        }
        height = height.max(25.5 + 4.0 * (leds.len() - 1) as f64 + 8.0);
    }
    boxes.push(tall(
        "sockets",
        [first[0] - 40.0, BOARD_Y, first[0] + 1.4, BOARD_Y + 2.6],
        8.5,
    ));
    let height = (height * 2.0).ceil() / 2.0;
    Plan {
        size: [width, height],
        board_at: [0.0, BOARD_Y],
        holes: vec![
            [3.5, BOARD_Y + 6.5],
            [3.5, height - 3.5],
            [width - 3.5, 3.5],
            [width - 3.5, height - 3.5],
        ],
        tall: boxes,
        comps,
        hole_mm: HOLE,
        power_mm: 0.9,
        on_top: false,
    }
}

/// A block of parts to place on a board that sits on a Raspberry Pi.
struct Block {
    size: [f64; 2],
    comps: Vec<Comp>,
    /// Height above the board, over the whole block.
    tall: Option<(String, f64)>,
}

/// A board for the 40-pin header. It uses the Raspberry Pi's own coordinates, so
/// its mounting holes and header line up by construction. It fills the space
/// below the header first and grows past it only if it must.
fn plan_on_top(d: &Design) -> Plan {
    const EDGE: f64 = 1.5;
    let wired: Vec<&Placed> = d.parts.iter().filter(|p| p.part.wired.is_some()).collect();
    let [bw, bh] = [65.0, d.board.size_mm.map_or(56.0, |s| s[1])];
    let row = d.board.holes.iter().map(|h| h[1]).fold(0.0, f64::max);
    let joined = super::case::has_cables(d);
    let pin_net = |p: &super::library::HeaderPin| -> Option<String> {
        match p.role.as_str() {
            "GND" => Some("GND".into()),
            "5V" => wired
                .iter()
                .any(|w| w.wires.contains_key("5V"))
                .then(|| "+5V".into()),
            "3V3" => joined.then(|| "+3V3".into()),
            "GPIO" if joined && matches!(p.net.as_str(), "SDA" | "SCL") => Some(p.net.clone()),
            _ => wired
                .iter()
                .find(|w| w.wires.get("SIG").is_some_and(|s| s.pin == p.pin))
                .map(|w| gpio_net(w)),
        }
    };
    let first = d.board.pins.first().map_or([0.0; 2], |p| p.at);
    let mut comps = vec![Comp {
        reference: "U1".into(),
        value: d.board.id.clone(),
        footprint: "Pi_Header".into(),
        at: first,
        pads: d
            .board
            .pins
            .iter()
            .map(|p| Pad {
                number: p.pin.to_string(),
                name: p.net.clone(),
                at: [p.at[0] - first[0], p.at[1] - first[1]],
                net: pin_net(p),
            })
            .collect(),
        drill: 1.0,
        pad_mm: 1.7,
        body: [-1.4, -1.4, 19.0 * P + 1.4, P + 1.4],
        yards: vec![[-1.6, -1.6, 19.0 * P + 1.6, P + 1.6]],
        note: "2x20 female header, fitted underneath".into(),
    }];

    let connector =
        |reference: String, value: String, pins: Vec<(String, String)>, note: String| {
            let w = P * (pins.len() - 1) as f64;
            // Room for the name above and the pin labels below.
            let size = [w + 5.6, 8.6];
            Block {
                size,
                tall: Some((format!("{reference} plug"), 15.0)),
                comps: vec![Comp {
                    reference,
                    value,
                    footprint: format!("Wires_1x{:02}", pins.len()),
                    at: [2.8, 4.2],
                    pads: pins
                        .into_iter()
                        .enumerate()
                        .map(|(k, (name, net))| Pad {
                            number: (k + 1).to_string(),
                            name,
                            at: [P * k as f64, 0.0],
                            net: Some(net),
                        })
                        .collect(),
                    drill: 1.0,
                    pad_mm: 1.7,
                    body: [-1.27, -1.27, w + 1.27, 1.27],
                    yards: vec![[-1.5, -1.5, w + 1.5, 1.5]],
                    note,
                }],
            }
        };
    let mut blocks: Vec<Block> = Vec::new();
    for (i, p) in wired.iter().enumerate() {
        let pins = p.part.wired.as_ref().map_or(&[][..], |w| &w.pins);
        blocks.push(connector(
            format!("J{}", i + 1),
            p.id.clone(),
            pins.iter()
                .map(|pin| (pin.clone(), net_for(p, pin)))
                .collect(),
            format!(
                "{}-pin male header, or solder the wires directly",
                pins.len()
            ),
        ));
    }
    if joined {
        blocks.push(connector(
            format!("J{}", wired.len() + 1),
            "cable parts".into(),
            [
                ("3V", "+3V3"),
                ("GND", "GND"),
                ("SDA", "SDA"),
                ("SCL", "SCL"),
            ]
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .to_vec(),
            "4-pin male header for the plug-in cable".into(),
        ));
    }
    let leds: Vec<&&Placed> = wired
        .iter()
        .filter(|p| p.part.driver == "neopixel")
        .collect();
    if !leds.is_empty() {
        blocks.push(Block {
            size: [11.6, 12.0],
            tall: Some(("C1".into(), 17.0)),
            comps: vec![two_pin(
                "C1",
                "470uF 10V",
                "CapRadial_D10_P5",
                [3.3, 5.8],
                ["LED_5V", "GND"],
                "the stripe is minus",
            )],
        });
        let mut small = vec![two_pin(
            "D1",
            "1N4001",
            "Diode_DO41",
            [1.9, 2.2],
            ["LED_5V", "+5V"],
            "lowers the LED supply to about 4.3 V so 3.3 V data is valid; the band goes to K",
        )];
        for (i, p) in leds.iter().enumerate() {
            small.push(two_pin(
                &format!("R{}", i + 1),
                "330",
                "Resistor_Axial",
                [1.9, 7.0 + 4.0 * i as f64],
                [&gpio_net(p), &net_for(p, "SIG")],
                "protects the first LED's data input",
            ));
        }
        blocks.push(Block {
            size: [14.4, 9.0 + 4.0 * (leds.len() - 1) as f64],
            tall: None,
            comps: small,
        });
    }

    // Shelves from the header down, then from the header up.
    let (low, high) = (7.0, row - 4.4);
    let mut tall_boxes = Vec::new();
    let (mut x, mut y, mut shelf) = (EDGE, high, 0.0_f64);
    let mut up = row + 4.4;
    let mut above = false;
    let mut top = bh;
    for b in blocks {
        let [w, h] = b.size;
        if x + w > bw - EDGE {
            x = EDGE;
            if above {
                up += shelf;
            } else {
                y -= shelf;
            }
            shelf = 0.0;
        }
        if !above && y - h < low {
            (above, x, shelf) = (true, EDGE, 0.0);
        }
        let at = [x, if above { up } else { y - h }];
        if above {
            top = top.max(up + h + 1.0);
        }
        shelf = shelf.max(h);
        x += w;
        if let Some((name, t)) = b.tall {
            tall_boxes.push(tall(
                &name,
                [at[0] + 1.0, at[1] + 1.0, at[0] + w - 1.0, at[1] + h - 1.0],
                t,
            ));
        }
        comps.extend(b.comps.into_iter().map(|mut c| {
            c.at = [c.at[0] + at[0], c.at[1] + at[1]];
            c
        }));
    }
    if d.board.hat_gap_mm > 12.0 {
        // The tall header's pins come right through the board.
        tall_boxes.push(tall("header pins", [7.1, row - 2.6, 57.9, row + 2.6], 8.5));
    }
    Plan {
        size: [bw, (top * 2.0).ceil() / 2.0],
        board_at: [0.0; 2],
        holes: d.board.holes.iter().map(|h| [h[0], h[1]]).collect(),
        tall: tall_boxes,
        comps,
        hole_mm: 2.7,
        // Passes between two header pins. IPC-2221 gives 1.2 A for a 10 C rise
        // in 35 um copper; the LED diode allows 1 A.
        power_mm: 0.4,
        on_top: true,
    }
}

fn uid(key: &str) -> String {
    let h = sha256_bytes(key.as_bytes());
    let h = h.trim_start_matches("sha256:");
    format!(
        "{}-{}-4{}-a{}-{}",
        &h[0..8],
        &h[8..12],
        &h[13..16],
        &h[17..20],
        &h[20..32]
    )
}

fn q(s: &str) -> String {
    format!("\"{}\"", sanitize_comment_text(s).replace(['"', '\\'], "'"))
}

fn n(v: f64) -> String {
    let v = (v * 10000.0).round() / 10000.0;
    format!("{}", if v == 0.0 { 0.0 } else { v })
}

pub struct Files {
    pub files: Vec<(String, String)>,
}

/// Every connection the finished board must have: pad -> net.
pub fn expected_nets(plan: &Plan) -> BTreeMap<String, String> {
    plan.comps
        .iter()
        .flat_map(|c| {
            c.pads.iter().filter_map(move |p| {
                Some((format!("{}.{}", c.reference, p.number), p.net.clone()?))
            })
        })
        .collect()
}

pub fn kicad_files(d: &Design, plan: &Plan) -> Files {
    let name = "carrier";
    let mut files = vec![
        (format!("{name}.kicad_sch"), schematic(d, plan)),
        (format!("{name}.kicad_pcb"), board(d, plan)),
        (format!("{name}.kicad_pro"), project(name, plan.power_mm)),
        (format!("{name}.kicad_dru"), rules(plan.power_mm)),
        (
            "fp-lib-table".into(),
            "(fp_lib_table\n  (version 7)\n  (lib (name \"makey\")(type \"KiCad\")(uri \"${KIPRJMOD}/makey.pretty\")(options \"\")(descr \"\"))\n)\n".into(),
        ),
        (
            "sym-lib-table".into(),
            "(sym_lib_table\n  (version 7)\n  (lib (name \"makey\")(type \"KiCad\")(uri \"${KIPRJMOD}/makey.kicad_sym\")(options \"\")(descr \"\"))\n)\n".into(),
        ),
        ("route.py".into(), ROUTE_PY.into()),
    ];
    let mut syms = String::from(
        "(kicad_symbol_lib (version 20231120) (generator \"makey\") (generator_version \"8.0\")\n",
    );
    let mut seen = BTreeSet::new();
    for c in &plan.comps {
        if seen.insert(c.footprint.clone()) {
            syms.push_str(&symbol(c, false));
            files.push((
                format!("makey.pretty/{}.kicad_mod", c.footprint),
                footprint(c, None, 0.0, 0.0, d),
            ));
        }
    }
    syms.push_str(")\n");
    files.push(("makey.kicad_sym".into(), syms));
    files.push((
        "makey.pretty/Hole_M2.kicad_mod".into(),
        hole("H", None, plan.hole_mm, d),
    ));
    Files { files }
}

fn symbol(c: &Comp, embedded: bool) -> String {
    let id = &c.footprint;
    let full = if embedded {
        format!("makey:{id}")
    } else {
        id.clone()
    };
    let bottom = -(P * (c.pads.len() as f64 - 1.0) + P);
    let prefix: String = c
        .reference
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    let mut s = format!(
        "  (symbol {} (pin_names (offset 1.016)) (exclude_from_sim no) (in_bom yes) (on_board yes)\n    (property \"Reference\" {} (at 0 {} 0) (effects (font (size 1.27 1.27))))\n    (property \"Value\" {} (at 0 {} 0) (effects (font (size 1.27 1.27))))\n    (property \"Footprint\" \"makey:{id}\" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))\n    (property \"Datasheet\" \"\" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))\n    (property \"Description\" \"\" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))\n    (symbol \"{id}_0_1\" (rectangle (start -5.08 {P}) (end 7.62 {}) (stroke (width 0.254) (type default)) (fill (type background))))\n    (symbol \"{id}_1_1\"\n",
        q(&full),
        q(&prefix),
        n(P * 2.0),
        q(id),
        n(bottom - P),
        n(bottom)
    );
    for (i, p) in c.pads.iter().enumerate() {
        // Names shared by every use of this symbol must not depend on one part.
        let _ = writeln!(
            s,
            "      (pin passive line (at -7.62 {} 0) (length 2.54) (name {} (effects (font (size 1.27 1.27)))) (number {} (effects (font (size 1.27 1.27)))))",
            n(-P * i as f64),
            q(if c.footprint.starts_with("Wires") {
                "~"
            } else {
                &p.name
            }),
            q(&p.number)
        );
    }
    s.push_str("    )\n  )\n");
    s
}

fn schematic(d: &Design, plan: &Plan) -> String {
    let root = uid(&format!("{}/sheet", d.slug));
    let mut s = format!(
        "(kicad_sch (version 20231120) (generator \"makey\") (generator_version \"8.0\")\n  (uuid \"{root}\")\n  (paper \"A4\")\n  (title_block (title {}))\n  (lib_symbols\n",
        q(&d.name)
    );
    let mut seen = BTreeSet::new();
    for c in &plan.comps {
        if seen.insert(&c.footprint) {
            s.push_str(&symbol(c, true));
        }
    }
    s.push_str("  )\n");
    let (mut col, mut y) = (0, 30.48);
    for c in &plan.comps {
        let tall = P * (c.pads.len() as f64 + 5.0);
        if c.reference == "U1" {
            y = 30.48;
        } else if col == 0 || y + tall > 190.0 {
            col += 1;
            y = 30.48;
        }
        let x = 50.8 + 63.5 * f64::from(col);
        let key = format!("{}/{}", d.slug, c.reference);
        let _ = writeln!(
            s,
            "  (symbol (lib_id \"makey:{fp}\") (at {} {} 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no)\n    (uuid \"{}\")\n    (property \"Reference\" {r} (at {} {} 0) (effects (font (size 1.27 1.27))))\n    (property \"Value\" {v} (at {} {} 0) (effects (font (size 1.27 1.27))))\n    (property \"Footprint\" \"makey:{fp}\" (at {} {} 0) (effects (font (size 1.27 1.27)) hide))\n    (property \"Datasheet\" \"\" (at {} {} 0) (effects (font (size 1.27 1.27)) hide))\n    (property \"Description\" \"\" (at {} {} 0) (effects (font (size 1.27 1.27)) hide))",
            n(x),
            n(y),
            uid(&key),
            n(x),
            n(y - 7.62),
            n(x),
            n(y - 5.08),
            n(x),
            n(y),
            n(x),
            n(y),
            n(x),
            n(y),
            fp = c.footprint,
            r = q(&c.reference),
            v = q(&c.value),
        );
        for p in &c.pads {
            let _ = writeln!(
                s,
                "    (pin {} (uuid \"{}\"))",
                q(&p.number),
                uid(&format!("{key}/pin{}", p.number))
            );
        }
        let _ = writeln!(
            s,
            "    (instances (project \"carrier\" (path \"/{root}\" (reference {}) (unit 1))))\n  )",
            q(&c.reference)
        );
        for (i, p) in c.pads.iter().enumerate() {
            let (px, py) = (x - 7.62, y + P * i as f64);
            let k = format!("{key}/w{i}");
            match &p.net {
                Some(net) => {
                    let _ = writeln!(
                        s,
                        "  (wire (pts (xy {} {}) (xy {} {})) (stroke (width 0) (type default)) (uuid \"{}\"))\n  (global_label {} (shape passive) (at {} {} 180) (fields_autoplaced yes) (effects (font (size 1.27 1.27)) (justify right)) (uuid \"{}\"))",
                        n(px),
                        n(py),
                        n(px - P),
                        n(py),
                        uid(&k),
                        q(net),
                        n(px - P),
                        n(py),
                        uid(&format!("{k}l"))
                    );
                }
                None => {
                    let _ = writeln!(
                        s,
                        "  (no_connect (at {} {}) (uuid \"{}\"))",
                        n(px),
                        n(py),
                        uid(&k)
                    );
                }
            }
        }
        y += tall;
    }
    s.push_str("  (sheet_instances (path \"/\" (page \"1\")))\n)\n");
    s
}

fn text(kind: &str, t: &str, x: f64, y: f64, layer: &str, size: f64, key: &str) -> String {
    format!(
        "    ({kind} {} (at {} {} 0) (layer \"{layer}\") (uuid \"{}\") (effects (font (size {size} {size}) (thickness {}))))\n",
        q(t),
        n(x),
        n(y),
        uid(key),
        n(size * 0.15)
    )
}

fn rect(r: [f64; 4], layer: &str, w: f64, key: &str) -> String {
    format!(
        "    (fp_rect (start {} {}) (end {} {}) (stroke (width {w}) (type solid)) (fill none) (layer \"{layer}\") (uuid \"{}\"))\n",
        n(r[0]),
        n(-r[1]),
        n(r[2]),
        n(-r[3]),
        uid(key)
    )
}

/// As a library file when `nets` is None, otherwise placed on the board.
fn footprint(
    c: &Comp,
    nets: Option<&BTreeMap<String, usize>>,
    ox: f64,
    oy: f64,
    d: &Design,
) -> String {
    let placed = nets.is_some();
    let key = format!("{}/{}/fp{placed}", d.slug, c.reference);
    let mut s = if placed {
        format!(
            "  (footprint \"makey:{}\" (layer \"F.Cu\") (uuid \"{}\") (at {} {})\n    (path \"/{}\") (sheetname \"/\") (sheetfile \"carrier.kicad_sch\")\n",
            c.footprint,
            uid(&key),
            n(ox),
            n(oy),
            uid(&format!("{}/{}", d.slug, c.reference))
        )
    } else {
        format!(
            "(footprint \"{}\" (version 20240108) (generator \"makey\") (layer \"F.Cu\")\n",
            c.footprint
        )
    };
    let ref_at = match c.footprint.as_str() {
        "Feather_Sockets" => [-14.0, 10.2],
        "Pi_Header" => [24.1, -2.4],
        "CapRadial_D10_P5" => [2.5, 2.6],
        "Diode_DO41" | "Resistor_Axial" => [5.08, 0.0],
        _ => [(c.body[0] + c.body[2]) / 2.0, 2.2],
    };
    let wires = c.footprint.starts_with("Wires");
    let _ = write!(
        s,
        "    (property \"Reference\" {} (at {} {} 0) (layer \"{}\") (uuid \"{}\") (effects (font (size 0.9 0.9) (thickness 0.14))))\n    (property \"Value\" {} (at {} {} 0) (layer \"F.Fab\") (uuid \"{}\") (effects (font (size 0.9 0.9) (thickness 0.14))))\n    (property \"Footprint\" \"makey:{}\" (at 0 0 0) (layer \"F.Fab\") hide (uuid \"{}\") (effects (font (size 1 1))))\n    (property \"Datasheet\" \"\" (at 0 0 0) (layer \"F.Fab\") hide (uuid \"{}\") (effects (font (size 1 1))))\n    (property \"Description\" \"\" (at 0 0 0) (layer \"F.Fab\") hide (uuid \"{}\") (effects (font (size 1 1))))\n    (attr through_hole)\n",
        q(if placed { &c.reference } else { "REF**" }),
        n(ref_at[0]),
        n(-ref_at[1]),
        if wires { "F.Fab" } else { "F.SilkS" },
        uid(&format!("{key}r")),
        q(if placed { &c.value } else { &c.footprint }),
        n(ref_at[0]),
        n(-ref_at[1] + 1.2),
        uid(&format!("{key}v")),
        c.footprint,
        uid(&format!("{key}f")),
        uid(&format!("{key}d")),
        uid(&format!("{key}e")),
    );
    s.push_str(&rect(c.body, "F.SilkS", 0.12, &format!("{key}b")));
    for (i, y) in c.yards.iter().enumerate() {
        s.push_str(&rect(*y, "F.CrtYd", 0.05, &format!("{key}y{i}")));
    }
    for (i, p) in c.pads.iter().enumerate() {
        let net = nets.map_or(String::new(), |map| {
            let name = board_net(c, p);
            format!(" (net {} {})", map[&name], q(&name))
        });
        let shape = if i == 0 { "rect" } else { "circle" };
        let _ = writeln!(
            s,
            "    (pad {} thru_hole {shape} (at {} {}) (size {} {}) (drill {}) (layers \"*.Cu\" \"*.Mask\"){net} (uuid \"{}\"))",
            q(&p.number),
            n(p.at[0]),
            n(-p.at[1]),
            c.pad_mm,
            c.pad_mm,
            c.drill,
            uid(&format!("{key}p{}", p.number))
        );
    }
    s.push_str(if placed { "  )\n" } else { ")\n" });
    s
}

fn hole(reference: &str, at: Option<[f64; 2]>, size: f64, d: &Design) -> String {
    let key = format!("{}/{reference}/{}", d.slug, at.is_some());
    // Stand-offs are metal: keep copper out from under their 5 mm faces.
    let room = if size > HOLE { " (clearance 1.5)" } else { "" };
    let head = match at {
        Some([x, y]) => format!(
            "  (footprint \"makey:Hole_M2\" (layer \"F.Cu\") (uuid \"{}\") (at {} {})\n",
            uid(&key),
            n(x),
            n(y)
        ),
        None => {
            "(footprint \"Hole_M2\" (version 20240108) (generator \"makey\") (layer \"F.Cu\")\n"
                .into()
        }
    };
    format!(
        "{head}    (property \"Reference\" {} (at 0 0 0) (layer \"F.Fab\") (uuid \"{}\") (effects (font (size 0.9 0.9) (thickness 0.14))))\n    (property \"Value\" \"Hole_M2\" (at 0 1.5 0) (layer \"F.Fab\") (uuid \"{}\") (effects (font (size 0.9 0.9) (thickness 0.14))))\n    (attr board_only exclude_from_pos_files exclude_from_bom)\n{}    (pad \"\" np_thru_hole circle (at 0 0) (size {size} {size}) (drill {size}){room} (layers \"*.Cu\" \"*.Mask\") (uuid \"{}\"))\n{}",
        q(if at.is_some() { reference } else { "REF**" }),
        uid(&format!("{key}r")),
        uid(&format!("{key}v")),
        rect(
            [-size, -size, size, size],
            "F.CrtYd",
            0.05,
            &format!("{key}y")
        ),
        uid(&format!("{key}p")),
        if at.is_some() { "  )\n" } else { ")\n" }
    )
}

/// The name printed beside a connector.
pub fn board_label(id: &str) -> String {
    id.chars().take(12).collect()
}

fn board(d: &Design, plan: &Plan) -> String {
    let (ox, oy) = (50.0, 50.0);
    let [w, h] = plan.size;
    let map = |p: [f64; 2]| [ox + p[0], oy + h - p[1]];
    let names: BTreeSet<String> = plan
        .comps
        .iter()
        .flat_map(|c| c.pads.iter().map(|p| board_net(c, p)))
        .collect();
    let nets: BTreeMap<String, usize> = names
        .iter()
        .enumerate()
        .map(|(i, s)| (s.clone(), i + 1))
        .collect();
    let mut s = format!(
        "(kicad_pcb (version 20240108) (generator \"makey\") (generator_version \"8.0\")\n  (general (thickness 1.6) (legacy_teardrops no))\n  (paper \"A4\")\n  (title_block (title {}))\n  (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (36 \"B.SilkS\" user \"B.Silkscreen\") (37 \"F.SilkS\" user \"F.Silkscreen\") (38 \"B.Mask\" user) (39 \"F.Mask\" user) (44 \"Edge.Cuts\" user) (46 \"B.CrtYd\" user \"B.Courtyard\") (47 \"F.CrtYd\" user \"F.Courtyard\") (48 \"B.Fab\" user) (49 \"F.Fab\" user))\n  (setup (pad_to_mask_clearance 0) (allow_soldermask_bridges_in_footprints no))\n  (net 0 \"\")\n",
        q(&d.name)
    );
    for (name, i) in &nets {
        let _ = writeln!(s, "  (net {i} {})", q(name));
    }
    for c in &plan.comps {
        let [x, y] = map(c.at);
        s.push_str(&footprint(c, Some(&nets), x, y, d));
        if c.footprint.starts_with("Wires") {
            let mid = (c.body[0] + c.body[2]) / 2.0;
            let label = board_label(&c.value);
            s.push_str(&text(
                "gr_text",
                &label,
                x + mid,
                y - 2.3,
                "F.SilkS",
                0.9,
                &format!("{}/{}/label", d.slug, c.reference),
            ));
            for p in &c.pads {
                s.push_str(&text(
                    "gr_text",
                    &p.name,
                    x + p.at[0],
                    y + 2.1,
                    "F.SilkS",
                    0.8,
                    &format!("{}/{}/{}", d.slug, c.reference, p.number),
                ));
            }
        }
        if c.footprint == "Diode_DO41" {
            s.push_str(&text(
                "gr_text",
                "K",
                x,
                y - 2.0,
                "F.SilkS",
                0.8,
                &format!("{}/K", d.slug),
            ));
        }
        if c.footprint == "CapRadial_D10_P5" {
            s.push_str(&text(
                "gr_text",
                "+",
                x,
                y - 2.0,
                "F.SilkS",
                1.0,
                &format!("{}/plus", d.slug),
            ));
        }
    }
    for (i, p) in plan.holes.iter().enumerate() {
        s.push_str(&hole(
            &format!("H{}", i + 1),
            Some(map(*p)),
            plan.hole_mm,
            d,
        ));
    }
    if plan.on_top {
        let [x, y] = map(plan.comps[0].at);
        s.push_str(&text(
            "gr_text",
            "1",
            x,
            y + 2.3,
            "F.SilkS",
            0.9,
            &format!("{}/one", d.slug),
        ));
    } else {
        s.push_str(&text(
            "gr_text",
            "USB",
            ox + 9.0,
            oy + h - BOARD_Y - 11.4,
            "F.SilkS",
            1.2,
            &format!("{}/usb", d.slug),
        ));
    }
    let _ = write!(
        s,
        "  (gr_rect (start {ox} {oy}) (end {} {}) (stroke (width 0.1) (type default)) (fill none) (layer \"Edge.Cuts\") (uuid \"{}\"))\n)\n",
        n(ox + w),
        n(oy + h),
        uid(&format!("{}/edge", d.slug))
    );
    s
}

/// The router thins a track that does not fit and says nothing. These rules make
/// KiCad's check fail instead.
fn rules(power_mm: f64) -> String {
    let rule = |name: &str, when: &str, min: f64| {
        format!(
            "(rule {name}\n  (condition \"{when}\")\n  (constraint track_width (min {min:.2}mm)))\n"
        )
    };
    format!(
        "(version 1)\n{}{}",
        rule("signal_width", "!A.hasNetclass('Power')", SIGNAL_MM - 0.01),
        rule("power_width", "A.hasNetclass('Power')", power_mm - 0.01)
    )
}

fn project(name: &str, power_mm: f64) -> String {
    let class = |n: &str, track: f64| {
        json!({"name": n, "clearance": 0.2, "track_width": track, "via_diameter": 0.8, "via_drill": 0.4,
               "microvia_diameter": 0.3, "microvia_drill": 0.1, "diff_pair_width": 0.2, "diff_pair_gap": 0.25})
    };
    let v = json!({
        "board": {"design_settings": {"rules": {
            "min_clearance": 0.2, "min_track_width": 0.2, "min_copper_edge_clearance": 0.4,
            "min_hole_clearance": 0.25, "min_hole_to_hole": 0.25, "min_through_hole_diameter": 0.3,
            "min_via_diameter": 0.6, "min_via_annular_width": 0.13}}},
        "meta": {"filename": format!("{name}.kicad_pro"), "version": 1},
        "net_settings": {
            "classes": [class("Default", SIGNAL_MM), class("Power", power_mm)],
            "meta": {"version": 3},
            "netclass_patterns": [
                {"netclass": "Power", "pattern": "GND"},
                {"netclass": "Power", "pattern": "+5V"},
                {"netclass": "Power", "pattern": "LED_5V"}
            ]
        },
        "schematic": {"legacy_lib_dir": "", "legacy_lib_list": []},
        "sheets": [], "text_variables": {}
    });
    serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
}

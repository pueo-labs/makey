//! Resolves a `makey.build.json` into addresses, pins, power and cables.
use super::library::{HeaderPin, Library, Part};
use crate::error::{MakeyError, MakeyResult};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A plain USB 2.0 port supplies 500 mA.
const USB_PORT_MA: f64 = 500.0;
/// What a phone charger supplies. Used when a computer port is not enough.
const CHARGER_MA: f64 = 1000.0;
/// Rating of the AP2112K regulator that feeds the 3.3 V parts on both boards.
const REGULATOR_MA: f64 = 600.0;
/// 1N4001 average rectified current limit, which feeds the LED strip.
const LED_DIODE_MA: f64 = 1000.0;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BuildFile {
    pub name: String,
    /// What the thing should do, in the maker's words.
    pub idea: String,
    #[serde(default = "auto")]
    pub board: String,
    #[serde(default)]
    pub parts: Vec<PartUse>,
    /// How many to make. Each copy gets a number, which the program can read.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub copies: u32,
    #[serde(default)]
    pub case: CaseOptions,
    /// "auto" makes a carrier PCB only when something needs wiring to pins.
    #[serde(default = "auto")]
    pub carrier: String,
    /// Set when the program uses Wi-Fi or Bluetooth, which need more current.
    #[serde(default)]
    pub wireless: bool,
    /// Shown in the guide: where to put it and what each control does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub how_to_use: Vec<String>,
}

fn one() -> u32 {
    1
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes a reference
fn is_one(n: &u32) -> bool {
    *n == 1
}

fn auto() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PartUse {
    /// Name used in code, labels and the guide, e.g. "screen".
    pub id: String,
    pub part: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct CaseOptions {
    pub wall_mm: f64,
    /// Printable volume of the target printer.
    pub printer_mm: [f64; 3],
}

impl Default for CaseOptions {
    fn default() -> Self {
        Self {
            wall_mm: 2.4,
            printer_mm: [180.0, 180.0, 180.0],
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Placed {
    pub id: String,
    pub count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address_change: Option<String>,
    /// Part pin name -> board pin.
    pub wires: BTreeMap<String, HeaderPin>,
    pub part: Part,
}

#[derive(Debug, Clone, Serialize)]
pub struct Power {
    pub budget_ma: f64,
    pub total_ma: f64,
    /// 0..=255 brightness cap that keeps LED strips inside the budget.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub led_brightness_cap: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Design {
    pub name: String,
    pub slug: String,
    pub idea: String,
    pub board: Part,
    pub parts: Vec<Placed>,
    pub copies: u32,
    pub carrier: bool,
    pub wireless: bool,
    pub how_to_use: Vec<String>,
    pub power: Power,
    pub notes: Vec<String>,
    pub case: CaseOptions,
}

fn bad(msg: impl Into<String>) -> MakeyError {
    MakeyError::InvalidInput(msg.into())
}

fn valid_id(id: &str) -> bool {
    id.len() <= 24
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// C++ keywords and names already used by the generated firmware.
const RESERVED_IDS: &[&str] = &[
    "app",
    "auto",
    "bool",
    "case",
    "char",
    "class",
    "const",
    "delay",
    "do",
    "double",
    "else",
    "enum",
    "false",
    "float",
    "for",
    "hardware",
    "unit",
    "if",
    "int",
    "long",
    "loop",
    "main",
    "new",
    "random",
    "return",
    "setup",
    "short",
    "signed",
    "static",
    "struct",
    "switch",
    "this",
    "tone",
    "true",
    "union",
    "unsigned",
    "void",
    "while",
    "yield",
    "abs",
    "min",
    "max",
    "round",
    "sin",
    "cos",
    "tan",
    "log",
    "exp",
    "index",
    "time",
    "signal",
    "read",
    "write",
    "remove",
    "select",
    "delete",
    "default",
    "register",
    "volatile",
    "using",
    "namespace",
    "template",
    "public",
    "private",
    "protected",
    "operator",
    "friend",
    "virtual",
    "inline",
    "extern",
    "goto",
    "break",
    "continue",
    "sizeof",
    "typedef",
    "try",
    "catch",
    "throw",
    "byte",
    "word",
    "map",
    "pow",
    "sqrt",
    "clock",
    "wait",
    "sleep",
    "system",
    "exit",
    "abort",
    "link",
    "stat",
    "access",
    "pause",
    "alarm",
    "and",
    "or",
    "not",
    "xor",
    "y0",
    "y1",
    "yn",
    "j0",
    "j1",
    "jn",
    "gamma",
    "daylight",
    "timezone",
    "div",
    "labs",
    "free",
];

pub fn slugify(name: &str) -> String {
    let mut s = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    let s: String = s.trim_matches('-').chars().take(48).collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() { "build".into() } else { s }
}

pub fn resolve(lib: &Library, b: &BuildFile) -> MakeyResult<Design> {
    if b.name.trim().is_empty() || b.name.len() > 80 || b.name.chars().any(char::is_control) {
        return Err(bad("name must be 1 to 80 printable characters"));
    }
    if b.how_to_use.len() > 12 || b.how_to_use.iter().any(|l| l.len() > 400) {
        return Err(bad("how_to_use takes up to 12 lines of 400 characters"));
    }
    if b.idea.len() > 2000 {
        return Err(bad("idea must be at most 2000 characters"));
    }
    if b.parts.len() > 12 || (b.parts.is_empty() && !b.wireless) {
        return Err(bad(
            "parts must list 1 to 12 entries; run `makey parts`. Only a wireless device can have none",
        ));
    }
    if !(1..=50).contains(&b.copies) {
        return Err(bad("copies must be 1 to 50"));
    }
    if b.board.starts_with("pi-") {
        super::software::check_names(&b.parts)?;
    }
    if !(1.6..=5.0).contains(&b.case.wall_mm) {
        return Err(bad("case.wall_mm must be between 1.6 and 5.0"));
    }
    if b.case
        .printer_mm
        .iter()
        .any(|v| !(80.0..=1000.0).contains(v))
    {
        return Err(bad("case.printer_mm values must be between 80 and 1000"));
    }
    let mut seen = BTreeSet::new();
    for p in &b.parts {
        if !valid_id(&p.id) || RESERVED_IDS.contains(&p.id.as_str()) {
            return Err(bad(format!(
                "part id '{}' must be lowercase letters, digits or _, start with a letter, and not be a C++ word",
                p.id
            )));
        }
        if !seen.insert(&p.id) {
            return Err(bad(format!("part id '{}' is used twice", p.id)));
        }
        let part = lib.part(&p.part)?;
        match (p.count, part.max_ma_each) {
            (None, Some(_)) => {
                return Err(bad(format!("'{}' needs \"count\": how many LEDs", p.id)));
            }
            (Some(_), None) => {
                return Err(bad(format!(
                    "'{}' does not take a count; list it again with another id instead",
                    p.id
                )));
            }
            (Some(n), _) if !(1..=300).contains(&n) => {
                return Err(bad(format!("'{}' count must be 1 to 300", p.id)));
            }
            _ => {}
        }
    }
    if b.board != "auto" {
        return resolve_on(lib, b, lib.board(&b.board)?);
    }
    // Prefer no address soldering, then stock, then price.
    let mut best: Option<((usize, bool, u64), Design)> = None;
    let mut errors = Vec::new();
    // A Raspberry Pi is a choice, not a default: it costs more and needs Linux.
    for board in lib.boards.iter().filter(|b| !b.is_pi()) {
        match resolve_on(lib, b, board) {
            Ok(d) => {
                let prod = board.product.as_ref();
                let key = (
                    d.parts
                        .iter()
                        .filter(|p| p.address_change.is_some())
                        .count(),
                    prod.is_none_or(|p| p.in_stock == Some(false)),
                    prod.map_or(u64::MAX, |p| (p.price_usd * 100.0) as u64),
                );
                if best.as_ref().is_none_or(|(k, _)| key < *k) {
                    best = Some((key, d));
                }
            }
            Err(MakeyError::InvalidInput(e)) => errors.push(format!("{}: {e}", board.id)),
            Err(e) => return Err(e),
        }
    }
    best.map(|(_, d)| d)
        .ok_or_else(|| bad(format!("no board fits. {}", errors.join(" | "))))
}

fn resolve_on(lib: &Library, b: &BuildFile, board: &Part) -> MakeyResult<Design> {
    let mut notes = Vec::new();
    for u in &b.parts {
        let p = lib.part(&u.part)?;
        if board.qt.is_empty() && !p.i2c.is_empty() {
            return Err(bad(format!(
                "{} has no STEMMA QT socket for '{}'",
                board.id, u.id
            )));
        }
        if board.qt.is_empty() && p.wired.is_some() {
            return Err(bad(format!(
                "'{}' needs wires, and Makey has no carrier board for {} yet",
                u.id, board.id
            )));
        }
    }
    let mut placed: Vec<Placed> = b
        .parts
        .iter()
        .map(|u| {
            Ok(Placed {
                id: u.id.clone(),
                count: u.count.unwrap_or(1),
                address: None,
                address_change: None,
                wires: BTreeMap::new(),
                part: lib.part(&u.part)?.clone(),
            })
        })
        .collect::<MakeyResult<_>>()?;

    assign_addresses(board, &mut placed)?;
    assign_pins(board, &mut placed)?;
    let power = plan_power(board, &placed, b.wireless, &mut notes)?;

    let wired = placed.iter().any(|p| p.part.wired.is_some());
    let carrier = match b.carrier.as_str() {
        "auto" => wired,
        "none" => false,
        "yes" if wired => true,
        "yes" => {
            return Err(bad(
                "carrier \"yes\" has nothing to carry: every part uses a STEMMA QT cable. Remove it or use \"auto\"",
            ));
        }
        other => {
            return Err(bad(format!("carrier '{other}' must be auto, none or yes")));
        }
    };
    if wired && !carrier {
        notes.push("No carrier PCB: wires are soldered straight to the board pins. An LED strip needs a 1N4001 diode in its 5V wire, with the band towards the LEDs, and a 330 ohm resistor in its data wire.".into());
    }
    if placed.iter().any(|p| p.part.driver == "sht4x") {
        notes.push("The controller warms the air inside the case, so room temperature will read high. Calibrate it against a known thermometer or treat it as a trend.".into());
    }
    if placed
        .iter()
        .any(|p| matches!(p.part.driver.as_str(), "veml7700" | "ltr390"))
    {
        notes.push("A light or UV sensor behind a hole in the lid sees only part of the sky or room, perhaps half. Compare its readings with each other, and choose thresholds with the lid on.".into());
    }
    for p in &placed {
        if matches!(p.part.driver.as_str(), "vl53l1x" | "apds9960") {
            notes.push(format!(
                "'{}' looks straight out of the lid. Stand the box on its side, or fix it to a wall, so the lid faces what it should notice.",
                p.id
            ));
        }
    }
    let outside: Vec<&str> = placed
        .iter()
        .filter(|p| p.part.mount == "external")
        .map(|p| p.id.as_str())
        .collect();
    if !outside.is_empty() {
        notes.push(format!(
            "Outside the case, on wires, with no holder of its own: {}.",
            outside.join(", ")
        ));
    }
    if placed.iter().any(|p| p.part.driver == "drv2605") {
        notes.push("The haptic part needs a small vibration motor soldered to its two motor pads. It is not in the priced list.".into());
    }
    if b.copies > 1 {
        notes.push(format!(
            "Makes {} copies. Number them 0 to {} once, as step 3 of the guide shows.",
            b.copies,
            b.copies - 1
        ));
    }
    for p in board
        .product
        .iter()
        .chain(placed.iter().filter_map(|p| p.part.product.as_ref()))
    {
        if p.in_stock == Some(false) {
            notes.push(format!("{} was out of stock on {}.", p.name, p.checked));
        }
    }
    notes.dedup();
    Ok(Design {
        name: b.name.trim().to_string(),
        slug: slugify(&b.name),
        idea: b.idea.trim().to_string(),
        board: board.clone(),
        parts: placed,
        copies: b.copies,
        carrier,
        wireless: b.wireless,
        how_to_use: b.how_to_use.clone(),
        power,
        notes,
        case: b.case.clone(),
    })
}

fn assign_addresses(board: &Part, placed: &mut [Placed]) -> MakeyResult<()> {
    let mut used: BTreeMap<String, String> = board.onboard_i2c.clone();
    // Parts with the fewest choices pick first.
    let mut order: Vec<usize> = (0..placed.len())
        .filter(|&i| !placed[i].part.i2c.is_empty())
        .collect();
    order.sort_by_key(|&i| (placed[i].part.i2c.len(), i));
    for i in order {
        let p = &placed[i];
        let Some(addr) = p.part.i2c.iter().find(|a| !used.contains_key(*a)).cloned() else {
            let clash: Vec<String> = p
                .part
                .i2c
                .iter()
                .map(|a| format!("{a} is taken by {}", used[a]))
                .collect();
            return Err(bad(format!(
                "I2C_ADDRESS_CONFLICT: '{}' has no free address ({}). Use a different part or board",
                p.id,
                clash.join(", ")
            )));
        };
        let change = (addr != p.part.i2c[0]).then(|| {
            format!(
                "Change the I2C address from {} to {addr}: {}. {} is already used by {}.",
                p.part.i2c[0], p.part.i2c_how, p.part.i2c[0], used[&p.part.i2c[0]]
            )
        });
        used.insert(addr.clone(), p.id.clone());
        placed[i].address = Some(addr);
        placed[i].address_change = change;
    }
    Ok(())
}

fn assign_pins(board: &Part, placed: &mut [Placed]) -> MakeyResult<()> {
    // On a Raspberry Pi each wire gets a pin of its own while there are enough, since
    // only one socket fits on a pin. Ground pin 6 is left for the plug-in cable.
    let mut given: BTreeMap<&str, usize> = BTreeMap::new();
    let mut role = |r: &'static str| {
        let all: Vec<&HeaderPin> = board
            .pins
            .iter()
            .filter(|p| p.role == r && !(board.is_pi() && r == "GND" && p.pin == 6))
            .collect();
        let n = given.entry(r).or_default();
        let pin = all.get(if board.is_pi() {
            *n % all.len().max(1)
        } else {
            0
        });
        *n += 1;
        pin.map(|p| (*p).clone())
    };
    // SPI and UART pins last so they stay free for later additions.
    let late = [
        "MISO", "MOSI", "SCK", "TX", "RX", "TX/IO8", "RX/IO7", "A5_IO4", "CE0", "CE1",
    ];
    let mut free: Vec<&HeaderPin> = board
        .pins
        .iter()
        .filter(|p| p.role == "GPIO" && !matches!(p.net.as_str(), "SDA" | "SCL"))
        .filter(|p| {
            p.gpio
                .is_some_and(|g| !board.strapping.contains(&g) && !board.led_pins.contains(&g))
        })
        .collect();
    free.sort_by_key(|p| (late.contains(&p.net.as_str()), p.header != "JP3", p.pin));
    for p in placed.iter_mut() {
        let Some(w) = p.part.wired.clone() else {
            continue;
        };
        for pin in &w.pins {
            let board_pin = match pin.as_str() {
                "GND" => role("GND"),
                "5V" => role("5V"),
                // Raspberry Pi LEDs are driven by the SPI data pin, which needs no
                // special rights and works on every model.
                _ if board.is_pi() && p.part.driver == "neopixel" => free
                    .iter()
                    .position(|f| f.net == "MOSI")
                    .map(|i| free.remove(i).clone()),
                _ => free
                    .iter()
                    // Input-only pins have no pull-ups and cannot drive anything.
                    .position(|f| !board.input_only.contains(&f.gpio.unwrap_or(0)))
                    .map(|i| free.remove(i).clone()),
            }
            .ok_or_else(|| {
                bad(format!(
                    "PINS_EXHAUSTED: no free pin on {} for '{}' {pin}",
                    board.id, p.id
                ))
            })?;
            p.wires.insert(pin.clone(), board_pin);
        }
    }
    Ok(())
}

fn plan_power(
    board: &Part,
    placed: &[Placed],
    wireless: bool,
    notes: &mut Vec<String>,
) -> MakeyResult<Power> {
    // A Raspberry Pi has its own regulators and a bigger supply; the limit that
    // matters for parts is what its 3.3 V pins can give.
    let (rail, rail_used) = if board.is_pi() {
        (board.rail_ma, 0.0)
    } else {
        (
            REGULATOR_MA,
            board.max_ma + if wireless { board.wireless_ma } else { 0.0 },
        )
    };
    let uses_5v = |p: &Placed| p.wires.contains_key("5V");
    let sum = |on_5v: bool| -> f64 {
        placed
            .iter()
            .filter(|p| uses_5v(p) == on_5v)
            .map(|p| p.part.max_ma)
            .sum()
    };
    let regulator = rail_used + sum(false);
    if regulator > rail {
        return Err(bad(format!(
            "POWER_BUDGET: parts may draw {regulator:.0} mA at once from a 3.3 V regulator good for {rail:.0} mA. Remove a part{}",
            if wireless {
                ", or do without wireless"
            } else {
                ""
            }
        )));
    }
    let fixed = regulator + sum(true) + if board.is_pi() { board.max_ma } else { 0.0 };
    let leds: f64 = placed
        .iter()
        .filter_map(|p| p.part.max_ma_each.map(|e| e * f64::from(p.count)))
        .sum();
    // Aim for a computer's USB port. Ask for a charger only if that would be
    // too little, or would leave the LEDs under a third of full brightness.
    let port_is_enough = !board.is_pi() && fixed + leds / 3.0 <= USB_PORT_MA;
    let budget = if board.is_pi() {
        board.supply_ma
    } else if port_is_enough {
        USB_PORT_MA
    } else {
        CHARGER_MA
    };
    if fixed > budget {
        return Err(bad(format!(
            "POWER_BUDGET: the board and parts may draw {fixed:.0} mA from a {budget:.0} mA supply"
        )));
    }
    if board.is_pi() {
        notes.push(format!(
            "Use the power supply made for this Raspberry Pi ({:.1} A).",
            budget / 1000.0
        ));
    } else if !port_is_enough {
        notes.push("Use a USB supply rated 1 A or more, such as a phone charger. A computer's USB port may not be enough.".into());
    }
    let room = (budget - fixed).min(LED_DIODE_MA);
    let mut cap = None;
    let mut led_draw = leds;
    if leds > 0.0 {
        let c = (room / leds * 255.0).clamp(0.0, 255.0).floor() as u8;
        if c < 13 {
            return Err(bad(format!(
                "POWER_BUDGET: {room:.0} mA is left for the LEDs, which is under 5% brightness. Use fewer LEDs"
            )));
        }
        if c < 255 {
            notes.push(format!(
                "LED brightness is capped at {}% in firmware so full white stays within {budget:.0} mA.",
                u32::from(c) * 100 / 255
            ));
        }
        led_draw = leds * f64::from(c) / 255.0;
        cap = Some(c);
    }
    Ok(Power {
        budget_ma: budget,
        total_ma: (fixed + led_draw).round(),
        led_brightness_cap: cap,
    })
}

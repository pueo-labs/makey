//! Parts library. Geometry and pin nets are generated from manufacturer board
//! files by `tools/catalog/build_catalog.py`; this module only reads them.
use crate::error::{MakeyError, MakeyResult};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

const PARTS_JSON: &str = include_str!("../../data/parts.json");

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Library {
    pub catalog_date: String,
    pub attribution: String,
    pub boards: Vec<Part>,
    pub parts: Vec<Part>,
    pub extras: BTreeMap<String, Product>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Product {
    pub maker: String,
    pub pid: u32,
    pub name: String,
    pub url: String,
    pub price_usd: f64,
    /// Empty when the shop's stock could not be read.
    #[serde(default)]
    pub in_stock: Option<bool>,
    pub checked: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Qt {
    pub at: [f64; 2],
    pub side: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TallBox {
    pub name: String,
    pub side: String,
    #[serde(rename = "box")]
    pub rect: [f64; 4],
    pub tall_mm: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Opening {
    Rect {
        min: [f64; 2],
        max: [f64; 2],
    },
    Round {
        #[serde(default)]
        at: Option<[f64; 2]>,
        diameter_mm: f64,
    },
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Wired {
    pub signal: String,
    pub pins: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HeaderPin {
    pub header: String,
    pub pin: u32,
    pub at: [f64; 2],
    pub net: String,
    pub role: String,
    pub gpio: Option<u8>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Usb {
    pub at: [f64; 2],
    #[serde(rename = "box")]
    pub rect: [f64; 4],
    pub side: String,
}

/// A socket on the board's edge that a cable reaches through the case wall.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Port {
    pub name: String,
    /// "left", "right" or "bottom", seen from above.
    pub side: String,
    /// Centre, measured along that edge.
    pub at: f64,
    /// Centre height above the top of the board.
    pub up: f64,
    /// Width and height of the opening.
    pub cut: [f64; 2],
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Source {
    pub repo: String,
    pub commit: String,
    pub file: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Part {
    pub id: String,
    pub kind: String,
    pub does: String,
    pub product: Option<Product>,
    pub max_ma: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_ma_each: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_product: Option<u32>,
    pub mount: String,
    pub face: String,
    pub standoff_mm: f64,
    pub i2c: Vec<String>,
    pub i2c_how: String,
    pub vent: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wired: Option<Wired>,
    pub driver: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_mm: Option<[f64; 2]>,
    pub holes: Vec<[f64; 3]>,
    pub qt: Vec<Qt>,
    pub tall: Vec<TallBox>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opening: Option<Opening>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    pub geometry_basis: String,
    // Boards only.
    pub pins: Vec<HeaderPin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usb: Option<Usb>,
    /// Used instead of `usb` by boards with sockets on several sides.
    pub ports: Vec<Port>,
    /// "pi" runs a Python program on Linux. Empty means an ESP32.
    pub family: String,
    /// What the recommended power supply gives, if it is not a plain USB port.
    pub supply_ma: f64,
    /// Extra products this board needs, by their name in `extras`.
    pub also: Vec<String>,
    /// Space between this board and one that sits on its header.
    pub hat_gap_mm: f64,
    /// What parts may take from the board's 3.3 V pins.
    pub rail_ma: f64,
    pub pio_board: String,
    pub qemu_machine: String,
    /// The emulator program: "qemu-esp" or "qemu-esp-riscv".
    pub emulator: String,
    pub mcu: String,
    pub input_only: Vec<u8>,
    pub strapping: Vec<u8>,
    /// Pins tied to an on-board LED, which would hold a button input low.
    pub led_pins: Vec<u8>,
    /// The module has extra memory, which the emulator must be told about.
    pub psram: bool,
    /// Extra current while the radio transmits.
    pub wireless_ma: f64,
    pub onboard_i2c: BTreeMap<String, String>,
}

pub fn library() -> &'static Library {
    static LIB: OnceLock<Library> = OnceLock::new();
    LIB.get_or_init(|| serde_json::from_str(PARTS_JSON).expect("embedded parts.json is valid"))
}

impl Part {
    pub fn is_pi(&self) -> bool {
        self.family == "pi"
    }
}

impl Library {
    pub fn part(&self, id: &str) -> MakeyResult<&Part> {
        self.parts.iter().find(|p| p.id == id).ok_or_else(|| {
            let known: Vec<&str> = self.parts.iter().map(|p| p.id.as_str()).collect();
            MakeyError::InvalidInput(format!(
                "unknown part '{id}'. Available parts: {}",
                known.join(", ")
            ))
        })
    }
    pub fn board(&self, id: &str) -> MakeyResult<&Part> {
        self.boards.iter().find(|p| p.id == id).ok_or_else(|| {
            let known: Vec<&str> = self.boards.iter().map(|p| p.id.as_str()).collect();
            MakeyError::InvalidInput(format!(
                "unknown board '{id}'. Use \"auto\" or one of: {}",
                known.join(", ")
            ))
        })
    }
}

/// Compact listing for people and agents choosing parts.
pub fn list_parts(query: Option<&str>) -> serde_json::Value {
    let lib = library();
    let words: Vec<String> = query
        .unwrap_or("")
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let row = |p: &Part| {
        let prod = p.product.as_ref();
        serde_json::json!({
            "part": p.id, "kind": p.kind, "does": p.does,
            "connects": if p.mount == "external" { "wires to GPIO pins (soldering); sits outside the case" } else if p.wired.is_some() { "wires to GPIO pins (soldering)" } else { "STEMMA QT cable (no soldering)" },
            "price_usd": prod.map(|x| x.price_usd), "in_stock": prod.map(|x| x.in_stock),
            "product": prod.map(|x| x.name.as_str()), "url": prod.map(|x| x.url.as_str()),
        })
    };
    let hit = |p: &&Part| {
        let hay = format!("{} {} {} {}", p.id, p.kind, p.does, p.driver).to_lowercase();
        words.is_empty() || words.iter().any(|w| hay.contains(w.as_str()))
    };
    let found = lib.parts.iter().any(|p| hit(&p));
    serde_json::json!({
        "nothing_matched": !found,
        "catalog_date": lib.catalog_date,
        "parts": lib.parts.iter().filter(|p| !found || hit(p)).map(row).collect::<Vec<_>>(),
        "boards": lib.boards.iter().map(|b| serde_json::json!({
            "board": b.id, "mcu": b.mcu, "price_usd": b.product.as_ref().map(|x| x.price_usd),
            "in_stock": b.product.as_ref().map(|x| x.in_stock),
        })).collect::<Vec<_>>(),
        "note": "Prices and stock are a snapshot from catalog_date. Check the links before ordering.",
    })
}

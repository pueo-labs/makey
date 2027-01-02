//! Generates and checks the Python program for a Raspberry Pi, the counterpart
//! of `firmware.rs`. `app.py` belongs to the maker and is only written while it
//! is still the untouched starter; everything else is regenerated.
use super::design::{Design, PartUse, Placed};
use super::make::{Check, FirmwareResult, Status, failed, no_tool, pick_screens, write};
use super::{firmware, render, toolchain};
use crate::error::{MakeyError, MakeyResult};
use crate::temp::ScopedTempDir;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::time::Duration;

struct Driver {
    id: &'static str,
    class: &'static str,
    source: &'static str,
    /// Python package, and the module it provides.
    library: (&'static str, &'static str),
}

macro_rules! driver {
    ($id:literal, $class:literal, $package:literal, $module:literal) => {
        Driver {
            id: $id,
            class: $class,
            source: include_str!(concat!("../../templates/pi/makey_parts/", $id, ".py")),
            library: ($package, $module),
        }
    };
}

const DRIVERS: &[Driver] = &[
    driver!(
        "ssd1306",
        "ScreenPart",
        "adafruit-circuitpython-ssd1306",
        "adafruit_ssd1306"
    ),
    driver!(
        "seesaw_encoder",
        "KnobPart",
        "adafruit-circuitpython-seesaw",
        "adafruit_seesaw"
    ),
    driver!(
        "veml7700",
        "LightPart",
        "adafruit-circuitpython-veml7700",
        "adafruit_veml7700"
    ),
    driver!(
        "apds9960",
        "GesturePart",
        "adafruit-circuitpython-apds9960",
        "adafruit_apds9960"
    ),
    driver!(
        "vl53l1x",
        "DistancePart",
        "adafruit-circuitpython-vl53l1x",
        "adafruit_vl53l1x"
    ),
    driver!(
        "ltr390",
        "UvPart",
        "adafruit-circuitpython-ltr390",
        "adafruit_ltr390"
    ),
    driver!(
        "sht4x",
        "ClimatePart",
        "adafruit-circuitpython-sht4x",
        "adafruit_sht4x"
    ),
    driver!(
        "scd4x",
        "Co2Part",
        "adafruit-circuitpython-scd4x",
        "adafruit_scd4x"
    ),
    driver!(
        "ds3231",
        "ClockPart",
        "adafruit-circuitpython-ds3231",
        "adafruit_ds3231"
    ),
    driver!(
        "lsm6dsox",
        "MotionPart",
        "adafruit-circuitpython-lsm6ds",
        "adafruit_lsm6ds"
    ),
    driver!(
        "lis3dh",
        "TiltPart",
        "adafruit-circuitpython-lis3dh",
        "adafruit_lis3dh"
    ),
    driver!(
        "drv2605",
        "HapticPart",
        "adafruit-circuitpython-drv2605",
        "adafruit_drv2605"
    ),
    driver!("button", "ButtonPart", "gpiozero", "gpiozero"),
    driver!("pir", "PresencePart", "gpiozero", "gpiozero"),
    driver!("buzzer", "BuzzerPart", "gpiozero", "gpiozero"),
    // Raspberry Pi OS supplies spidev itself.
    driver!("neopixel", "LedsPart", "", "spidev"),
];

const SHARED: &[(&str, &str)] = &[
    (
        "__init__",
        include_str!("../../templates/pi/makey_parts/__init__.py"),
    ),
    (
        "common",
        include_str!("../../templates/pi/makey_parts/common.py"),
    ),
    (
        "runner",
        include_str!("../../templates/pi/makey_parts/runner.py"),
    ),
];
const FONT: &str = include_str!("../../templates/pi/makey_parts/font.py");
const MAIN: &str = include_str!("../../templates/pi/main.py");
const INSTALL: &str = include_str!("../../templates/pi/install.sh");
/// Written by `scripts/pi-lock.py`: exact versions, what each needs, checksums.
const PACKAGES: &str = include_str!("../../templates/pi/packages.json");
const HARNESS: &str = include_str!("../../templates/pi_check/harness.py");

/// What `from hardware import *` brings in besides the parts.
const OFFERED: &[&str] = &[
    "SIMULATED",
    "load_setting",
    "millis",
    "number",
    "save_setting",
    "sim_at",
    "sim_snapshot",
    "sim_wave",
];

/// Names a part cannot have in a Python program, besides those `design.rs`
/// refuses: words of the language, and things `app.py` is likely to use, which
/// a part of that name would replace.
const RESERVED_IDS: &[&str] = &[
    // The language.
    "and",
    "as",
    "assert",
    "async",
    "await",
    "break",
    "class",
    "continue",
    "def",
    "del",
    "elif",
    "else",
    "except",
    "finally",
    "for",
    "from",
    "global",
    "if",
    "import",
    "in",
    "is",
    "lambda",
    "nonlocal",
    "not",
    "or",
    "pass",
    "raise",
    "return",
    "try",
    "while",
    "with",
    "yield",
    // Built in.
    "abs",
    "all",
    "any",
    "bin",
    "bool",
    "bytes",
    "callable",
    "chr",
    "dict",
    "dir",
    "divmod",
    "enumerate",
    "eval",
    "exec",
    "exit",
    "filter",
    "float",
    "format",
    "getattr",
    "hasattr",
    "hash",
    "hex",
    "id",
    "input",
    "int",
    "isinstance",
    "iter",
    "len",
    "list",
    "map",
    "max",
    "min",
    "next",
    "object",
    "open",
    "ord",
    "pow",
    "print",
    "quit",
    "range",
    "repr",
    "reversed",
    "round",
    "set",
    "setattr",
    "slice",
    "sorted",
    "str",
    "sum",
    "super",
    "tuple",
    "type",
    "zip",
    // Modules people import.
    "datetime",
    "json",
    "math",
    "os",
    "random",
    "sys",
    "threading",
    "time",
    // Makey's own.
    "app",
    "app_loop",
    "app_setup",
    "app_simulate",
    "hardware",
    "load_setting",
    "main",
    "makey_parts",
    "millis",
    "number",
    "save_setting",
    "sim_at",
    "sim_snapshot",
    "sim_wave",
    "status_lines",
    "unit",
];

#[derive(Deserialize)]
struct Package {
    version: String,
    needs: Vec<String>,
    sha256: Vec<String>,
}

pub struct Software {
    /// Path below the project folder, and contents. Without `app.py`.
    pub files: Vec<(String, String)>,
    pub app_py: String,
}

fn driver(id: &str) -> &'static Driver {
    DRIVERS
        .iter()
        .find(|d| d.id == id)
        .expect("every catalog part has a driver")
}

/// Text that is safe inside a "string" or a comment: one line, no quotes.
fn plain(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '"' | '\\' => ' ',
            c if c.is_ascii_graphic() || c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect()
}

fn gpio(p: &Placed) -> u8 {
    p.wires.get("SIG").and_then(|w| w.gpio).unwrap_or(0)
}

fn place(p: &Placed) -> String {
    p.address
        .clone()
        .unwrap_or_else(|| format!("GPIO{}", gpio(p)))
}

fn constructor(d: &Design, p: &Placed) -> String {
    let class = driver(&p.part.driver).class;
    let addr = p.address.as_deref().unwrap_or("0");
    let args = match p.part.driver.as_str() {
        "ssd1306" => format!("\"{}\", {addr}", p.id),
        "neopixel" => format!(
            "count={}, cap={}",
            p.count,
            d.power.led_brightness_cap.unwrap_or(255)
        ),
        _ if p.part.wired.is_some() => gpio(p).to_string(),
        _ => addr.to_string(),
    };
    format!("{class}({args})")
}

struct Uses {
    i2c: bool,
    spi: bool,
    gpio: bool,
    screen: bool,
}

fn uses(d: &Design) -> Uses {
    let has = |f: &dyn Fn(&Placed) -> bool| d.parts.iter().any(f);
    Uses {
        i2c: has(&|p| p.address.is_some()),
        spi: has(&|p| p.part.driver == "neopixel"),
        gpio: has(&|p| p.part.wired.is_some() && p.part.driver != "neopixel"),
        screen: has(&|p| p.part.driver == "ssd1306"),
    }
}

/// The packages the parts need and everything those need, with checksums.
fn requirements(d: &Design) -> String {
    let lock: BTreeMap<String, Package> =
        serde_json::from_str(PACKAGES).expect("embedded packages.json is valid");
    let u = uses(d);
    let mut todo: Vec<&str> = d
        .parts
        .iter()
        .map(|p| driver(&p.part.driver).library.0)
        .filter(|l| !l.is_empty())
        .collect();
    if u.i2c {
        todo.push("smbus2");
    }
    if u.screen {
        todo.push("pillow");
    }
    let mut wanted = BTreeSet::new();
    while let Some(name) = todo.pop() {
        if wanted.insert(name) {
            todo.extend(lock[name].needs.iter().map(String::as_str));
        }
    }
    if wanted.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "# Generated by `makey make`. Put packages of your own in my-requirements.txt.\n# Exact versions with checksums, for 64-bit Raspberry Pi OS (Debian 13, Python 3.13).\n",
    );
    for name in wanted {
        let p = &lock[name];
        let _ = write!(out, "{name}=={}", p.version);
        for h in &p.sha256 {
            let _ = write!(out, " \\\n    --hash=sha256:{h}");
        }
        out.push('\n');
    }
    out
}

fn hardware_py(d: &Design) -> String {
    let mut s = String::from(
        "\"\"\"Generated by `makey make`. Edit app.py instead; this file is overwritten.\n\nEvery part by name. Its fields are described in makey_parts.\n\"\"\"\nfrom makey_parts import common\n",
    );
    let _ = writeln!(
        s,
        "from makey_parts.common import (\n    {},\n)",
        OFFERED.join(",\n    ")
    );
    let used: BTreeSet<&str> = d.parts.iter().map(|p| p.part.driver.as_str()).collect();
    for id in used {
        let _ = writeln!(s, "from makey_parts.{id} import {}", driver(id).class);
    }
    let _ = write!(s, "\ncommon.project = \"{}\"\n", d.slug);
    if !d.parts.is_empty() {
        s.push('\n');
    }
    for p in &d.parts {
        let _ = writeln!(s, "{} = {}  # {}", p.id, constructor(d, p), p.part.does);
    }
    if d.copies > 1 {
        let _ = write!(
            s,
            "\n# This copy's number, 0 to {}, or -1 until it is set with\n# bash install.sh --unit 3. It survives power loss.\nUNITS = {}\nunit = common.read_unit(UNITS)\nprint(f\"MAKEY UNIT {{unit}}\" if unit >= 0 else \"MAKEY UNIT not set. Type: bash install.sh --unit 0\")\n",
            d.copies - 1,
            d.copies
        );
    }
    s.push_str("\n# Name, where it is connected, part.\nPARTS = [\n");
    for p in &d.parts {
        let _ = writeln!(s, "    (\"{}\", \"{}\", {}),", p.id, place(p), p.id);
    }
    s.push_str("]\n\n__all__ = [\n");
    let units: &[&str] = if d.copies > 1 {
        &["UNITS", "unit"]
    } else {
        &[]
    };
    for name in OFFERED
        .iter()
        .chain(units)
        .copied()
        .chain(d.parts.iter().map(|p| p.id.as_str()))
    {
        let _ = writeln!(s, "    \"{name}\",");
    }
    s.push_str("]\n");
    s
}

fn install_sh(d: &Design) -> String {
    let u = uses(d);
    let yes = |b: bool| if b { "yes" } else { "no" };
    let mut s = INSTALL
        .replace("@SLUG@", &d.slug)
        .replace("@I2C@", yes(u.i2c))
        .replace("@SPI@", yes(u.spi))
        .replace("@GPIO@", yes(u.gpio))
        // The Pi 5 makes its SPI clock in a separate chip with a fixed speed.
        .replace("@STEADY_SPI@", yes(u.spi && d.board.id != "pi-5"));
    s = if d.copies > 1 {
        s.replace("#@unit ", "# ")
    } else {
        s.lines()
            .filter(|l| !l.starts_with("#@unit"))
            .flat_map(|l| [l, "\n"])
            .collect()
    };
    s
}

/// Every file of the program. `design.rs` has already refused unusable names.
pub fn generate(d: &Design) -> Software {
    let mut files = vec![
        ("software/main.py".to_string(), MAIN.to_string()),
        ("software/hardware.py".into(), hardware_py(d)),
        ("software/requirements.txt".into(), requirements(d)),
        ("software/install.sh".into(), install_sh(d)),
        (
            "software/.gitignore".into(),
            ".venv/\n__pycache__/\n.starter\n.test-run.log\n".into(),
        ),
    ];
    let mut module = |name: &str, text: &str| {
        files.push((format!("software/makey_parts/{name}.py"), text.into()));
    };
    for (name, text) in SHARED {
        module(name, text);
    }
    if uses(d).screen {
        module("font", FONT);
    }
    let used: BTreeSet<&str> = d.parts.iter().map(|p| p.part.driver.as_str()).collect();
    for id in used {
        module(id, driver(id).source);
    }
    Software {
        files,
        app_py: starter_app(d),
    }
}

/// A working first version: shows every reading and reacts to every input.
fn starter_app(d: &Design) -> String {
    let mut s = format!(
        "# {}\n# Idea: {}\n#\n# This file is yours; `makey make` never overwrites it. Parts are ready to use by\n# name and already updated before each app_loop(). Their fields are described in\n# makey_parts. Never wait in here with time.sleep(); compare millis() instead.\n",
        plain(&d.name).trim(),
        plain(&d.idea).trim()
    );
    let of = |drv: &'static str| d.parts.iter().filter(move |p| p.part.driver == drv);
    let has = |drv: &'static str| of(drv).next().is_some();
    if has("neopixel") {
        s.push_str("import math\n\n");
    }
    s.push_str("from hardware import *\n\n");
    let mut lines: Vec<String> = Vec::new();
    for p in &d.parts {
        let id = &p.id;
        match p.part.driver.as_str() {
            "sht4x" => {
                lines.push(format!("number({id}.temperature_c, 1) + \" C\""));
                lines.push(format!("number({id}.humidity_pct) + \" %\""));
            }
            "scd4x" => lines.push(format!("f\"{{{id}.co2_ppm}} ppm\"")),
            "veml7700" => lines.push(format!("number({id}.lux) + \" lux\"")),
            "vl53l1x" => lines.push(format!("f\"{{{id}.mm}} mm\"")),
            "ltr390" => lines.push(format!("f\"UV {{{id}.raw}}\"")),
            "ds3231" => lines.push(format!("{id}.now.strftime(\"%H:%M\")")),
            "seesaw_encoder" => lines.push(format!("f\"knob {{{id}.position}}\"")),
            "pir" => lines.push(format!("\"someone\" if {id}.present else \"nobody\"")),
            "lsm6dsox" | "lis3dh" => lines.push(format!("\"tilt \" + number({id}.ax, 1)")),
            "apds9960" => lines.push("f\"swipe {last_swipe}\"".into()),
            _ => {}
        }
    }
    let clicks: Vec<String> = d
        .parts
        .iter()
        .filter(|p| matches!(p.part.driver.as_str(), "button" | "seesaw_encoder"))
        .map(|p| format!("{}.clicked", p.id))
        .collect();
    let screens: Vec<&Placed> = of("ssd1306").collect();
    let mut body = String::new();
    let mut globals: Vec<&str> = Vec::new();
    if !screens.is_empty() && has("apds9960") {
        globals.push("last_swipe");
        s.push_str("last_swipe = \"-\"\n");
        for p in of("apds9960") {
            let _ = writeln!(body, "    last_swipe = {id}.swipe or last_swipe", id = p.id);
        }
    }
    if !clicks.is_empty() {
        let _ = writeln!(body, "    clicked = {}", clicks.join(" or "));
        let mut acts: Vec<String> = of("buzzer")
            .map(|p| format!("{}.beep(1200, 60)", p.id))
            .collect();
        acts.extend(of("drv2605").map(|p| format!("{}.play(1)", p.id)));
        if !screens.is_empty() {
            acts.push("page += 1".into());
        }
        if acts.is_empty() {
            acts.push("print(\"clicked\")".into());
        }
        let _ = writeln!(body, "    if clicked:\n        {}", acts.join("\n        "));
    }
    if !screens.is_empty() {
        if lines.is_empty() {
            lines.push("\"hello\"".into());
        }
        s.push_str("page = 0\ndrawn = 0\n");
        globals.extend(["page", "drawn"]);
        if clicks.is_empty() {
            body.push_str("    page = millis() // 3000\n");
        }
        body.push_str(
            "    if millis() - drawn > 200:\n        drawn = millis()\n        lines = [\n",
        );
        for l in &lines {
            let _ = writeln!(body, "            {l},");
        }
        body.push_str("        ]\n        value = lines[page % len(lines)]\n");
        let title: String = plain(&d.name).trim().chars().take(21).collect();
        for p in &screens {
            let _ = write!(
                body,
                "        {id}.clear()\n        {id}.centered(\"{title}\", 2, 1)\n        {id}.centered(value, 28, 2 if len(value) > 7 else 3)\n        {id}.show()\n",
                id = p.id
            );
        }
    }
    if let Some(p) = of("neopixel").next() {
        s.push_str("lit = 0\n");
        globals.push("lit");
        let _ = write!(
            body,
            "    if millis() - lit > 30:\n        lit = millis()\n        {id}.brightness(0.3 + 0.3 * math.sin(millis() / 900))\n        {id}.fill(40, 160, 255)\n        {id}.show()\n",
            id = p.id
        );
    }
    if !s.ends_with("\n\n") {
        s.push('\n');
    }
    s.push_str("\ndef app_setup():\n    pass\n\n\ndef app_loop():\n");
    if !globals.is_empty() {
        let _ = writeln!(s, "    global {}", globals.join(", "));
    }
    s.push_str(if body.is_empty() { "    pass\n" } else { &body });
    s
}

/// Refuses part names that would break a Python program.
pub fn check_names(parts: &[PartUse]) -> MakeyResult<()> {
    match parts.iter().find(|p| RESERVED_IDS.contains(&p.id.as_str())) {
        Some(p) => Err(MakeyError::InvalidInput(format!(
            "part id '{}' already means something in Python. Choose another name",
            p.id
        ))),
        None => Ok(()),
    }
}

/// Writes the program. `app.py` belongs to the person: it is only replaced while
/// it is still exactly the starter Makey wrote.
pub fn write_sources(d: &Design, root: &Path) -> MakeyResult<()> {
    for p in ["software", "software/makey_parts"] {
        if fs::symlink_metadata(root.join(p)).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(MakeyError::InvalidInput(format!(
                "{p} must be a plain folder, not a link"
            )));
        }
    }
    let sw = generate(d);
    for (path, text) in &sw.files {
        write(&root.join(path), text.as_bytes())?;
    }
    let dir = root.join("software");
    // Drivers of parts that have been taken out of the design.
    for name in DRIVERS.iter().map(|d| d.id).chain(["font"]) {
        let path = format!("software/makey_parts/{name}.py");
        if !sw.files.iter().any(|f| f.0 == path) && root.join(&path).is_file() {
            fs::remove_file(root.join(&path))?;
        }
    }
    let (app, starter) = (dir.join("app.py"), dir.join(".starter"));
    let untouched = match (fs::read(&app), fs::read(&starter)) {
        (Ok(now), Ok(first)) => now == first,
        (Ok(_), Err(_)) => false,
        (Err(_), _) => true,
    };
    if untouched {
        write(&app, sw.app_py.as_bytes())?;
        write(&starter, sw.app_py.as_bytes())?;
    }
    Ok(())
}

/// What the parts of this design offer, for someone writing `app.py`.
pub fn part_docs(d: &Design) -> String {
    let used: BTreeSet<&str> = d.parts.iter().map(|p| p.part.driver.as_str()).collect();
    let mut s = hardware_py(d);
    for id in used {
        let _ = write!(s, "\n# --- makey_parts/{id}.py\n{}", driver(id).source);
    }
    s
}

/// Checks the program in `software/` and runs it with made-up readings. Works
/// offline. Neither check involves a Raspberry Pi.
pub fn make_software(d: &Design, root: &Path, build: &Path) -> MakeyResult<FirmwareResult> {
    let mut out = FirmwareResult::default();
    let skip_boot = |why: &str| {
        Check::new(
            "firmware_boot",
            Status::Skipped,
            format!("Program test run: {why}"),
        )
    };
    let Some(python) = toolchain::find("pi-python") else {
        for (id, what) in [
            ("firmware_build", "Program check"),
            ("firmware_boot", "Program test run"),
        ] {
            out.checks
                .push(no_tool(id, what, "the Raspberry Pi test environment"));
        }
        return Ok(out);
    };
    let folder = root.join("software").canonicalize()?;
    let folder = folder
        .to_str()
        .ok_or_else(|| MakeyError::InvalidInput("the project path must be plain text".into()))?;
    let scratch = ScopedTempDir::new("makey-pi")?;
    let run = |mode: &str, extra: &str, seconds: u64| {
        toolchain::run_clean(
            &python,
            &["-I", "-B", "-c", HARNESS, mode, folder, ".", extra],
            scratch.path(),
            Duration::from_secs(seconds),
        )
    };

    let u = uses(d);
    let mut modules: BTreeSet<&str> = d
        .parts
        .iter()
        .map(|p| driver(&p.part.driver).library.1)
        .collect();
    for (name, used) in [
        ("PIL", u.screen),
        ("smbus2", u.i2c),
        ("gpiozero", u.gpio),
        ("lgpio", u.gpio),
    ] {
        if used {
            modules.insert(name);
        }
    }
    let r = run("lint", &serde_json::to_string(&modules)?, 120);
    let found = r
        .output
        .lines()
        .rev()
        .find_map(|l| serde_json::from_str::<Vec<String>>(l).ok())
        .filter(|_| r.ok);
    match found {
        Some(p) if p.is_empty() => out.checks.push(Check::new(
            "firmware_build",
            Status::Pass,
            format!(
                "The program for {} is valid Python 3.13, and every name and part field in it exists.",
                d.board.id
            ),
        )),
        problem => {
            let mut details = problem.unwrap_or_else(|| failed(&r, "checking the program"));
            details.truncate(20);
            out.checks.push(
                Check::new(
                    "firmware_build",
                    Status::Fail,
                    "The program has mistakes that would stop it",
                )
                .with(details),
            );
            out.checks.push(skip_boot("fix the program first"));
            return Ok(out);
        }
    }

    let r = run("run", "", 180);
    let quiet: Vec<&str> = r
        .output
        .lines()
        .filter(|l| !l.contains("MAKEY SCREEN") && !l.trim().is_empty())
        .collect();
    write(
        &build.join("firmware/emulator.log"),
        quiet.join("\n").as_bytes(),
    )?;
    let names: Vec<String> = d.parts.iter().map(|p| p.id.clone()).collect();
    let mut problems = super::make::judge_boot(&r.output, &names);
    if r.timed_out {
        problems.insert(0, "the program did not finish its test run in time".into());
    } else if !r.ok {
        problems.insert(0, "the program stopped with an error".into());
    }
    if r.output.contains("ModuleNotFoundError") {
        problems.push("The test run has only Python and Pillow. Import other packages inside `if not SIMULATED:`.".into());
    }
    if r.output.contains("PermissionError") {
        problems.push("The test run has no network and sees only the software folder. Expect that with `if not SIMULATED:` or try/except OSError.".into());
    }
    // Only the first line: the program itself could print this later.
    let confined = r.output.lines().next() == Some("MAKEY CONFINED yes");
    out.checks.push(if problems.is_empty() {
        Check::new(
            "firmware_boot",
            Status::Pass,
            format!(
                "Your program runs on this computer with made-up readings{} and keeps running. The code that talks to real parts was not run.{}",
                if names.is_empty() { "" } else { ", starts every part" },
                if confined { "" } else { " It ran with all your own rights, because this system could not limit it." }
            ),
        )
    } else {
        let tail = quiet.len().saturating_sub(12);
        problems.extend(
            quiet[tail..]
                .iter()
                .map(|l| l.chars().take(300).collect::<String>()),
        );
        Check::new(
            "firmware_boot",
            Status::Fail,
            "The program did not run properly with made-up readings",
        )
        .with(problems)
    });
    for (i, (name, bits)) in pick_screens(firmware::screens(&r.output))
        .iter()
        .enumerate()
    {
        let png = render::screen_png(bits)?;
        write(&build.join(format!("firmware/screen-{}.png", i + 1)), &png)?;
        out.screens.push((name.clone(), png));
    }
    Ok(out)
}

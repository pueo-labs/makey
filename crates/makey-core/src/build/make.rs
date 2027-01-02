//! Runs the whole build: writes every file, then has real tools check them.
//! A check that could not run is reported as skipped, never as passed.
use super::carrier;
use super::case::{self, Layout};
use super::design::{self, BuildFile, Design};
use super::fit;
use super::guide::{self, Cable, GuideInput, Shopping};
use super::library::library;
use super::render;
use super::toolchain::{self, Run};
use super::{BUILD_FILENAME, firmware, software};
use crate::cad::{self, ParsedMesh, Triangle};
use crate::error::{MakeyError, MakeyResult};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pass,
    Fail,
    Skipped,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub status: Status,
    pub summary: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<String>,
}

impl Check {
    pub(super) fn new(id: &'static str, status: Status, summary: impl Into<String>) -> Self {
        Self {
            id,
            status,
            summary: summary.into(),
            details: vec![],
        }
    }
    pub(super) fn with(mut self, details: Vec<String>) -> Self {
        self.details = details;
        self
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub skip_case: bool,
    pub skip_firmware: bool,
    pub skip_carrier: bool,
    /// Say on stderr when each stage finishes.
    pub progress: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub name: String,
    pub status: Status,
    /// True only when every related check ran and passed.
    pub ready: BTreeMap<&'static str, bool>,
    pub checks: Vec<Check>,
    pub notes: Vec<String>,
    pub power_ma: f64,
    pub case_mm: [f64; 3],
    pub cables: Vec<Cable>,
    pub shopping: Shopping,
    pub files: BTreeMap<&'static str, String>,
    /// Pictures of the screen from the test run: name and file.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub screens: Vec<(String, String)>,
    pub not_checked: Vec<&'static str>,
}

/// As many as `makey_view` offers.
const MAX_SCREENS: usize = 8;

const NOT_CHECKED: &[&str] = &[
    "No physical build has been made or tested.",
    "Sensor accuracy, radio, heat and long-term reliability are not checked.",
    "The emulator runs your code with made-up readings; real parts are tested in step 3 of the guide.",
];

pub fn load(root: &Path) -> MakeyResult<BuildFile> {
    let path = root.join(BUILD_FILENAME);
    if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(MakeyError::InvalidInput(format!(
            "{BUILD_FILENAME} must be a plain file, not a link"
        )));
    }
    let text = fs::read_to_string(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            MakeyError::NotFound(format!("{} (create one with `makey new`)", path.display()))
        }
        _ => e.into(),
    })?;
    if text.len() > 256 * 1024 {
        return Err(MakeyError::InvalidInput(format!(
            "{BUILD_FILENAME} is over 256 KiB"
        )));
    }
    serde_json::from_str(&text)
        .map_err(|e| MakeyError::InvalidInput(format!("{BUILD_FILENAME}: {e}")))
}

/// Writes a new build file. Never overwrites one.
pub fn new_project(
    root: &Path,
    name: &str,
    idea: &str,
    with: &[String],
    board: &str,
    copies: u32,
) -> MakeyResult<PathBuf> {
    let bad = |m: String| MakeyError::InvalidInput(m);
    let mut parts: Vec<design::PartUse> = Vec::new();
    for w in with {
        let (w, count) = match w.split_once(':') {
            Some((a, n)) => (
                a,
                Some(
                    n.parse::<u32>()
                        .map_err(|_| bad(format!("'{w}': the count must be a number")))?,
                ),
            ),
            None => (w.as_str(), None),
        };
        let (id, part) = match w.split_once('=') {
            Some((id, part)) => (id.to_string(), part),
            None => {
                // "oled-1.3" becomes "oled", then "oled2" if it is used twice.
                let stem: String = w.chars().take_while(char::is_ascii_lowercase).collect();
                let stem = if stem == "clock" { "rtc".into() } else { stem };
                let n = parts.iter().filter(|p| p.id.starts_with(&stem)).count();
                (
                    if n == 0 {
                        stem
                    } else {
                        format!("{stem}{}", n + 1)
                    },
                    w,
                )
            }
        };
        parts.push(design::PartUse {
            id,
            part: part.to_string(),
            count,
        });
    }
    let file = BuildFile {
        name: name.to_string(),
        idea: idea.to_string(),
        board: board.into(),
        // With no parts, the radio is all there is.
        wireless: parts.is_empty(),
        parts,
        copies,
        case: design::CaseOptions::default(),
        carrier: "auto".into(),
        how_to_use: Vec::new(),
    };
    let path = save(root, &file, false)?;
    // So that parts.h can be read before the first build.
    write_sources(&design::resolve(library(), &file)?, root)?;
    Ok(path)
}

/// Checks that the design works, then saves it.
pub fn save(root: &Path, file: &BuildFile, replace: bool) -> MakeyResult<PathBuf> {
    preview(file)?;
    fs::create_dir_all(root)?;
    let path = root.join(BUILD_FILENAME);
    if path.exists() && !replace {
        return Err(MakeyError::InvalidInput(format!(
            "{} already exists; edit it instead",
            path.display()
        )));
    }
    let mut text = serde_json::to_vec_pretty(file)?;
    text.push(b'\n');
    write(&path, &text)?;
    Ok(path)
}

/// Design only: fast, offline and writes nothing.
pub fn preview(file: &BuildFile) -> MakeyResult<Value> {
    let d = design::resolve(library(), file)?;
    let l = case::layout(&d)?;
    let cables = guide::cables(&l).map_err(MakeyError::InvalidInput)?;
    let shopping = guide::shopping(&d, &l, &cables);
    let parts: Vec<Value> = d
        .parts
        .iter()
        .map(|p| {
            json!({"id": p.id, "part": p.part.id, "address": p.address, "do_first": p.address_change,
                   "pins": p.wires.iter().map(|(k, w)| (k.clone(), json!(w.net))).collect::<serde_json::Map<_, _>>()})
        })
        .collect();
    Ok(json!({
        "name": d.name, "board": d.board.id, "copies": d.copies, "parts": parts, "carrier_pcb": d.carrier, "power": d.power,
        "case_mm": l.outer.map(|v| (v * 10.0).round() / 10.0), "cables": cables, "notes": d.notes, "shopping": shopping,
    }))
}

pub(super) fn write(path: &Path, data: &[u8]) -> MakeyResult<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    if fs::read(path).is_ok_and(|old| old == data) {
        return Ok(()); // keeps timestamps, so the compiler can skip work
    }
    // A new name that must not exist yet, so a planted link is never followed.
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_extension(format!(
        "{}-{}.makey-tmp",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut f = fs::File::create_new(&tmp)?;
    let done = f
        .write_all(data)
        .and_then(|()| f.sync_all())
        .and_then(|()| fs::rename(&tmp, path));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(done?)
}

/// `build/` holds only generated files. Refuse to clear a folder that Makey
/// did not create. Results of skipped steps stay if the design is the same.
fn fresh_build_dir(root: &Path, file: &BuildFile, opts: Options) -> MakeyResult<PathBuf> {
    let dir = root.join("build");
    let marker = dir.join(".makey-generated");
    let design = serde_json::to_string(file)?;
    if let Ok(meta) = fs::symlink_metadata(&dir) {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(MakeyError::InvalidInput(
                "build must be a plain folder, not a link or file".into(),
            ));
        }
        if !marker.is_file() && fs::read_dir(&dir)?.next().is_some() {
            return Err(MakeyError::InvalidInput(
                "build/ already has files Makey did not create; move them first".into(),
            ));
        }
        let same = fs::read_to_string(&marker).is_ok_and(|m| m.lines().nth(1) == Some(&design));
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let keep = match entry.file_name().to_str() {
                Some("case" | "preview.png") => opts.skip_case,
                Some("firmware") => opts.skip_firmware,
                Some("carrier") => opts.skip_carrier,
                _ => false,
            };
            if keep && same {
                continue;
            }
            if entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
    }
    fs::create_dir_all(&dir)?;
    fs::write(
        &marker,
        format!("Everything in this folder is regenerated by `makey make`.\n{design}\n"),
    )?;
    Ok(dir)
}

/// The file that holds what the device does.
pub(super) fn your_code(d: &Design) -> &'static str {
    if d.board.is_pi() {
        "software/app.py"
    } else {
        "firmware/src/app.cpp"
    }
}

/// Writes the generated sources. `app.cpp` belongs to the person: it is only
/// replaced while it is still exactly the starter Makey wrote.
fn write_sources(d: &Design, root: &Path) -> MakeyResult<()> {
    if d.board.is_pi() {
        return software::write_sources(d, root);
    }
    let fw = firmware::generate(d);
    let dir = root.join("firmware");
    write(&dir.join("platformio.ini"), fw.platformio_ini.as_bytes())?;
    write(&dir.join("src/parts.h"), fw.parts_h.as_bytes())?;
    write(&dir.join("src/hardware.h"), fw.hardware_h.as_bytes())?;
    write(&dir.join("src/hardware.cpp"), fw.hardware_cpp.as_bytes())?;
    write(&dir.join(".gitignore"), b".pio/\n.starter\n")?;
    let (app, starter) = (dir.join("src/app.cpp"), dir.join(".starter"));
    let untouched = match (fs::read(&app), fs::read(&starter)) {
        (Ok(now), Ok(first)) => now == first,
        (Ok(_), Err(_)) => false,
        (Err(_), _) => true,
    };
    if untouched {
        write(&app, fw.app_cpp.as_bytes())?;
        write(&starter, fw.app_cpp.as_bytes())?;
    }
    Ok(())
}

pub(super) fn failed(r: &Run, what: &str) -> Vec<String> {
    let mut v = vec![if r.timed_out {
        format!("{what} took too long and was stopped")
    } else {
        format!("{what} reported an error")
    }];
    v.extend(r.tail(25).lines().map(str::to_string));
    v
}

/// One fault often repeats for every pin; the full list is in the report files.
fn shorten(mut v: Vec<String>) -> Vec<String> {
    const MAX: usize = 15;
    if v.len() > MAX {
        let more = v.len() - MAX;
        v.truncate(MAX);
        v.push(format!("and {more} more; see erc.json and drc.json"));
    }
    v
}

pub(super) fn no_tool(id: &'static str, what: &str, tool: &str) -> Check {
    Check::new(
        id,
        Status::Skipped,
        format!("{what}: {tool} is not installed. Run scripts/setup-tools.sh"),
    )
}

#[derive(Default)]
struct CaseResult {
    checks: Vec<Check>,
    meshes: Option<(ParsedMesh, ParsedMesh)>,
    print: Option<String>,
}

fn make_case(d: &Design, l: &Layout, dir: &Path) -> MakeyResult<CaseResult> {
    let mut out = CaseResult::default();
    let params = case::case_json(&d.name, l);
    write(&dir.join("case.json"), &serde_json::to_vec_pretty(&params)?)?;
    write(&dir.join("case.py"), case::CASE_PY.as_bytes())?;
    let Some(py) = toolchain::find("cad-python") else {
        out.checks
            .push(no_tool("case_fit", "Case model and fit", "build123d"));
        out.checks
            .push(no_tool("case_print", "Case printability", "build123d"));
        return Ok(out);
    };
    let r = toolchain::run(&py, &["case.py"], dir, Duration::from_secs(600), None);
    if !r.ok {
        out.checks.push(
            Check::new("case_fit", Status::Fail, "The case could not be modelled")
                .with(failed(&r, "build123d")),
        );
        out.checks.push(Check::new(
            "case_print",
            Status::Skipped,
            "Case printability: there is no case to slice",
        ));
        return Ok(out);
    }
    let base = cad::parse_mesh_file(&dir.join("base.stl"))?;
    let lid = cad::parse_mesh_file(&dir.join("lid.stl"))?;
    let findings = fit::check(l, &base, &lid, d.case.printer_mm);
    let clear: Vec<&str> = l
        .envelopes
        .iter()
        .filter(|e| e.what == "PCB")
        .map(|e| e.owner.as_str())
        .collect();
    out.checks.push(if findings.is_empty() {
        Check::new("case_fit", Status::Pass, format!(
            "The exported case is watertight, opens, and has room, posts and screw holes for: {}. Plugs reach every socket and nothing covers an opening.",
            clear.join(", ")
        ))
    } else {
        Check::new("case_fit", Status::Fail, "The case does not fit its parts")
            .with(findings.iter().map(|f| format!("{}: {}", f.code, f.detail)).collect())
    });
    out.meshes = Some((base, lid));

    let Some(slicer) = toolchain::find("prusa-slicer") else {
        out.checks
            .push(no_tool("case_print", "Case printability", "PrusaSlicer"));
        return Ok(out);
    };
    let [bx, by, _] = d.case.printer_mm;
    let shape = format!("0x0,{bx}x0,{bx}x{by},0x{by}");
    let center = format!("{},{}", bx / 2.0, by / 2.0);
    let slice = |stl: &str, gcode: &str| {
        let args = [
            "--export-gcode",
            "--layer-height",
            "0.2",
            "--first-layer-height",
            "0.2",
            "--nozzle-diameter",
            "0.4",
            "--filament-diameter",
            "1.75",
            "--filament-density",
            "1.24",
            "--temperature",
            "215",
            "--bed-temperature",
            "60",
            "--perimeters",
            "3",
            "--fill-density",
            "20%",
            "--bed-shape",
            &shape,
            "--center",
            &center,
            "--output",
            gcode,
            stl,
        ];
        toolchain::run(&slicer, &args, dir, Duration::from_secs(600), None)
    };
    let (a, b) = std::thread::scope(|s| {
        let a = s.spawn(|| slice("base.stl", "base.gcode"));
        let b = slice("lid_print.stl", "lid.gcode");
        (
            a.join().unwrap_or(Run {
                ok: false,
                output: "slicer thread stopped".into(),
                timed_out: false,
            }),
            b,
        )
    });
    let mut problems = Vec::new();
    let (mut grams, mut times) = (0.0, Vec::new());
    for (name, r, file) in [("base", &a, "base.gcode"), ("lid", &b, "lid.gcode")] {
        let text = fs::read_to_string(dir.join(file)).unwrap_or_default();
        // Generic settings for the check only: printing needs the user's own profile.
        let _ = fs::remove_file(dir.join(file));
        let value = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key))
                .map(|v| v.trim_start_matches([' ', '=']).trim().to_string())
        };
        let (g, t) = (
            value("; filament used [g]").and_then(|v| v.parse::<f64>().ok()),
            value("; estimated printing time (normal mode)"),
        );
        match (r.ok, g, t) {
            (true, Some(g), Some(t)) if g > 0.0 => {
                grams += g;
                times.push(format!("{name} {t}"));
            }
            _ => problems.extend(failed(r, &format!("slicing the {name}"))),
        }
        problems.extend(
            r.output
                .lines()
                .filter(|l| {
                    let l = l.to_lowercase();
                    l.contains("stability issue")
                        || l.contains("empty layer")
                        || l.contains("floating")
                })
                .map(|l| format!("{name}: {}", l.trim())),
        );
    }
    out.checks.push(if problems.is_empty() {
        let p = format!(
            "About {grams:.0} g of PLA; print time {}.",
            times.join(", ")
        );
        let c = Check::new(
            "case_print",
            Status::Pass,
            format!("Both case parts slice without supports. {p}"),
        );
        out.print = Some(p);
        c
    } else {
        Check::new(
            "case_print",
            Status::Fail,
            "The case has a printing problem",
        )
        .with(problems)
    });
    Ok(out)
}

#[derive(Default)]
pub struct FirmwareResult {
    pub checks: Vec<Check>,
    /// Name, PNG
    pub screens: Vec<(String, Vec<u8>)>,
}

/// Lays out every file as it sits in flash. `metadata` is PlatformIO's own list
/// of what it would write, because some boards bring their own bootloader.
pub fn flash_image(metadata: &str, app: &[u8]) -> MakeyResult<Vec<u8>> {
    let unreadable = || MakeyError::InvalidInput("PlatformIO's flash layout is unreadable".into());
    // Other output can come before the JSON line.
    let v: Value = metadata
        .lines()
        .rev()
        .find_map(|l| serde_json::from_str(l.trim()).ok())
        .ok_or_else(unreadable)?;
    let extra = &v["simulator"]["extra"];
    let offset = |v: &Value| {
        let hex = v.as_str()?.strip_prefix("0x")?;
        usize::from_str_radix(hex, 16).ok()
    };
    let mut parts = Vec::new();
    for f in extra["flash_images"].as_array().ok_or_else(unreadable)? {
        let path = f["path"].as_str().ok_or_else(unreadable)?;
        parts.push((
            offset(&f["offset"]).ok_or_else(unreadable)?,
            fs::read(path)?,
        ));
    }
    let at = offset(&extra["application_offset"]).ok_or_else(unreadable)?;
    parts.push((at, app.to_vec()));
    let mut img = vec![0xFF_u8; 8 * 1024 * 1024];
    for (at, data) in parts {
        let end = at.saturating_add(data.len());
        img.get_mut(at..end)
            .ok_or_else(|| MakeyError::InvalidInput("the program does not fit in flash".into()))?
            .copy_from_slice(&data);
    }
    Ok(img)
}

pub fn judge_boot(out: &str, parts: &[String]) -> Vec<String> {
    let mut problems = Vec::new();
    for bad in [
        "Guru Meditation",
        "abort() was called",
        "Rebooting...",
        "Stack canary",
        "assert failed",
    ] {
        if out.contains(bad) {
            problems.push(format!("the program crashed: {bad}"));
        }
    }
    match out.matches("MAKEY READY").count() {
        1 => {}
        0 => problems.push("the program never finished starting".into()),
        n => problems.push(format!("the program restarted {} times", n - 1)),
    }
    for p in parts {
        if !out
            .lines()
            .any(|l| l.trim().starts_with(&format!("MAKEY PART {p} ")) && l.trim().ends_with(" ok"))
        {
            problems.push(format!("'{p}' did not start"));
        }
    }
    let readings = out
        .lines()
        .filter(|l| {
            serde_json::from_str::<Value>(l.trim()).is_ok_and(|v| v.get("uptime_s").is_some())
        })
        .count();
    if readings < 3 {
        problems.push(format!(
            "only {readings} status lines; the main loop is stuck or slow"
        ));
    }
    problems
}

/// A library whose use means the radio is on.
pub fn uses_radio(code: &str) -> Option<&'static str> {
    const HEADERS: &[&str] = &["WiFi", "BLE", "esp_now", "Bluetooth", "esp_wifi", "NimBLE"];
    let includes: Vec<&str> = code
        .lines()
        .filter(|l| l.trim_start().starts_with('#') && l.contains("include"))
        .collect();
    HEADERS
        .iter()
        .find(|h| includes.iter().any(|l| l.contains(**h)))
        .copied()
}

fn make_firmware(d: &Design, root: &Path, build: &Path) -> MakeyResult<FirmwareResult> {
    let mut out = FirmwareResult::default();
    let dir = root.join("firmware");
    let Some(pio) = toolchain::find("pio") else {
        out.checks
            .push(no_tool("firmware_build", "Firmware build", "PlatformIO"));
        out.checks
            .push(no_tool("firmware_boot", "Firmware test run", "PlatformIO"));
        return Ok(out);
    };
    let mut code = String::new();
    for f in fs::read_dir(dir.join("src"))? {
        let path = f?.path();
        if path
            .extension()
            .is_some_and(|e| ["cpp", "h", "hpp", "c", "ino"].iter().any(|x| e == *x))
        {
            code += &fs::read_to_string(&path)?;
            code.push('\n');
        }
    }
    if let Some(word) = uses_radio(&code).filter(|_| !d.wireless) {
        out.checks.push(
            Check::new(
                "firmware_build",
                Status::Fail,
                "The program uses wireless but the design does not allow for it",
            )
            .with(vec![format!(
                "The program includes {word}. Add \"wireless\": true to {BUILD_FILENAME} so its current is counted."
            )]),
        );
        out.checks.push(Check::new(
            "firmware_boot",
            Status::Skipped,
            "Firmware test run: fix the design first",
        ));
        return Ok(out);
    }
    let skip_boot = |why: &str| {
        Check::new(
            "firmware_boot",
            Status::Skipped,
            format!("Firmware test run: {why}"),
        )
    };
    let compile = |env: &str| {
        toolchain::run(
            &pio,
            &["run", "-e", env],
            &dir,
            Duration::from_secs(3600),
            None,
        )
    };
    for (env, what) in [
        ("board", "the board firmware"),
        ("simulator", "the emulator version"),
    ] {
        let r = compile(env);
        if !r.ok {
            let errors: Vec<String> = r
                .output
                .lines()
                .filter(|l| l.contains("error:") || l.contains("undefined reference"))
                .take(20)
                .map(str::to_string)
                .collect();
            let details = if errors.is_empty() {
                failed(&r, &format!("compiling {what}"))
            } else {
                errors
            };
            out.checks.push(
                Check::new(
                    "firmware_build",
                    Status::Fail,
                    format!("Could not compile {what}"),
                )
                .with(details),
            );
            out.checks.push(skip_boot("there is nothing to run"));
            return Ok(out);
        }
        if env == "board" {
            write(
                &build.join("firmware/firmware.bin"),
                &fs::read(dir.join(".pio/build/board/firmware.bin"))?,
            )?;
        }
    }
    out.checks.push(Check::new(
        "firmware_build",
        Status::Pass,
        format!("Firmware compiles for {}.", d.board.id),
    ));
    let Some(qemu) = toolchain::find(&d.board.emulator) else {
        out.checks.push(no_tool(
            "firmware_boot",
            "Firmware test run",
            "the ESP32 emulator",
        ));
        return Ok(out);
    };
    let sim = dir.join(".pio/build/simulator");
    let layout = toolchain::run(
        &pio,
        &["project", "metadata", "-e", "simulator", "--json-output"],
        &dir,
        Duration::from_secs(600),
        None,
    );
    let app = fs::read(sim.join("firmware.bin"))?;
    write(&sim.join("flash.bin"), &flash_image(&layout.output, &app)?)?;
    let enough = |s: &str| {
        s.contains("Guru Meditation")
            || s.contains("Rebooting...")
            || (s.contains("MAKEY READY") && s.matches("{\"uptime_s\":").count() >= 10)
    };
    // The emulator's clock follows real time, so on a busy computer the chip's
    // watchdog would fire on a healthy program. A stuck program is still caught:
    // `judge_boot` needs regular status lines.
    let no_watchdog = format!(
        "driver=timer.{}.timg,property=wdt_disable,value=true",
        d.board.qemu_machine
    );
    let mut args = vec![
        "-nographic",
        "-no-reboot",
        "-machine",
        &d.board.qemu_machine,
        "-global",
        &no_watchdog,
        "-drive",
        "file=flash.bin,if=mtd,format=raw",
    ];
    if d.board.psram {
        args.extend(["-m", "4M"]);
    }
    let r = toolchain::run(&qemu, &args, &sim, Duration::from_secs(300), Some(&enough));
    write(
        &build.join("firmware/emulator.log"),
        r.output
            .lines()
            .filter(|l| !l.contains("MAKEY SCREEN"))
            .collect::<Vec<_>>()
            .join("\n")
            .as_bytes(),
    )?;
    let names: Vec<String> = d.parts.iter().map(|p| p.id.clone()).collect();
    let problems = judge_boot(&r.output, &names);
    out.checks.push(if problems.is_empty() {
        Check::new("firmware_boot", Status::Pass, if names.is_empty() {
            "Your program boots in Espressif's emulator and keeps running."
        } else {
            "Your program boots in Espressif's emulator, starts every part with made-up readings and keeps running."
        })
    } else {
        let mut details = problems;
        details.extend(
            r.output
                .lines()
                .filter(|l| !l.contains("MAKEY SCREEN") && !l.trim().is_empty())
                .rev()
                .take(12)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .map(|l| l.chars().take(300).collect()),
        );
        Check::new("firmware_boot", Status::Fail, "The firmware did not run properly in the emulator").with(details)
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

/// The pictures the program asked for by name, or else a spread over the run.
pub fn pick_screens(all: Vec<(String, Vec<u8>)>) -> Vec<(String, Vec<u8>)> {
    let named: Vec<_> = all
        .iter()
        .filter_map(|(id, bits)| Some((id.split_once('@')?.1.to_string(), bits.clone())))
        .take(MAX_SCREENS)
        .collect();
    if !named.is_empty() {
        return named;
    }
    let mut seen: Vec<(String, Vec<u8>)> = Vec::new();
    for (id, bits) in all {
        if seen.iter().all(|s| s.1 != bits) && bits.iter().any(|b| *b != 0) {
            seen.push((id, bits));
        }
    }
    let step = seen.len().div_ceil(4).max(1);
    seen.into_iter().step_by(step).collect()
}

fn violations(path: &Path) -> MakeyResult<Vec<String>> {
    let v: Value = serde_json::from_slice(&fs::read(path)?)?;
    let mut out = Vec::new();
    let mut take = |list: &Value| {
        for x in list.as_array().into_iter().flatten() {
            let items: Vec<&str> = x["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|i| i["description"].as_str())
                .collect();
            out.push(format!(
                "{} {}: {} [{}]",
                x["severity"].as_str().unwrap_or("?"),
                x["type"].as_str().unwrap_or("?"),
                x["description"].as_str().unwrap_or("?"),
                items.join("; ")
            ));
        }
    };
    for key in ["violations", "unconnected_items", "schematic_parity"] {
        take(&v[key]);
    }
    for sheet in v["sheets"].as_array().into_iter().flatten() {
        take(&sheet["violations"]);
    }
    Ok(out)
}

/// Compares the routed board, read back by KiCad, with what was designed.
pub fn compare_board(plan: &carrier::Plan, facts: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let near = |a: &Value, b: [f64; 2]| {
        (0..2).all(|i| a[i].as_f64().is_some_and(|v| (v - b[i]).abs() < 0.02))
    };
    if !near(&facts["size"], plan.size) {
        out.push(format!(
            "board is {} mm, planned {:?}",
            facts["size"], plan.size
        ));
    }
    for h in &plan.holes {
        if !facts["holes"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| near(x, *h)))
        {
            out.push(format!("no mounting hole at {h:?}"));
        }
    }
    let want = carrier::expected_nets(plan);
    for (pad, net) in &want {
        if facts["pads"][pad]["net"].as_str() != Some(net) {
            out.push(format!(
                "{pad} is on {}, planned {net}",
                facts["pads"][pad]["net"]
            ));
        }
    }
    for c in &plan.comps {
        for p in &c.pads {
            let key = format!("{}.{}", c.reference, p.number);
            if !near(
                &facts["pads"][&key]["at"],
                [c.at[0] + p.at[0], c.at[1] + p.at[1]],
            ) {
                out.push(format!("{key} is in the wrong place"));
            }
        }
    }
    out
}

fn make_carrier(d: &Design, dir: &Path) -> MakeyResult<Vec<Check>> {
    let plan = carrier::plan(d);
    for (name, text) in carrier::kicad_files(d, &plan).files {
        write(&dir.join(name), text.as_bytes())?;
    }
    let skip = |why: &str| {
        Ok(vec![Check::new(
            "carrier_board",
            Status::Skipped,
            format!("Carrier board: {why}"),
        )])
    };
    let (Some(kicad), Some(kpy)) = (
        toolchain::find("kicad-cli"),
        toolchain::find("kicad-python"),
    ) else {
        return skip("KiCad is not installed. Run scripts/setup-tools.sh");
    };
    let Some(router) = toolchain::find("freerouting") else {
        return skip("the router is not installed. Run scripts/setup-tools.sh");
    };
    let fail = |what: &str, details: Vec<String>| {
        Ok(vec![
            Check::new("carrier_board", Status::Fail, what).with(shorten(details)),
        ])
    };
    let t = Duration::from_secs(600);
    let pcb = "carrier.kicad_pcb";
    let r = toolchain::run(
        &kpy,
        &["route.py", "export", pcb, "carrier.dsn"],
        dir,
        t,
        None,
    );
    if !r.ok {
        return fail(
            "KiCad could not open the carrier board",
            failed(&r, "KiCad"),
        );
    }
    let r = toolchain::run(
        &router,
        &[
            "-de",
            "carrier.dsn",
            "-do",
            "carrier.ses",
            "-mp",
            "30",
            "-mt",
            "1",
        ],
        dir,
        t,
        None,
    );
    if !r.ok || !dir.join("carrier.ses").is_file() {
        return fail(
            "The carrier board could not be routed",
            failed(&r, "Freerouting"),
        );
    }
    let r = toolchain::run(
        &kpy,
        &["route.py", "import", pcb, "carrier.ses"],
        dir,
        t,
        None,
    );
    let facts: Option<Value> = r
        .output
        .lines()
        .find_map(|l| l.strip_prefix("FACTS "))
        .and_then(|l| serde_json::from_str(l).ok());
    let Some(facts) = facts.filter(|_| r.ok) else {
        return fail(
            "The routes could not be added to the board",
            failed(&r, "KiCad"),
        );
    };
    let mut problems = compare_board(&plan, &facts);
    let (erc, drc) = std::thread::scope(|s| {
        let a = s.spawn(|| {
            toolchain::run(
                &kicad,
                &[
                    "sch",
                    "erc",
                    "--severity-all",
                    "--format",
                    "json",
                    "-o",
                    "erc.json",
                    "carrier.kicad_sch",
                ],
                dir,
                t,
                None,
            )
        });
        let b = toolchain::run(
            &kicad,
            &[
                "pcb",
                "drc",
                "--severity-all",
                "--all-track-errors",
                "--schematic-parity",
                "--format",
                "json",
                "-o",
                "drc.json",
                pcb,
            ],
            dir,
            t,
            None,
        );
        (a.join(), b)
    });
    if !erc.is_ok_and(|r| r.ok) || !drc.ok {
        return fail(
            "KiCad could not check the carrier board",
            failed(&drc, "KiCad"),
        );
    }
    problems.extend(violations(&dir.join("erc.json"))?);
    problems.extend(violations(&dir.join("drc.json"))?);
    if !problems.is_empty() {
        return fail("The carrier board has design problems", problems);
    }
    let fab = dir.join("gerbers");
    fs::create_dir_all(&fab)?;
    // A picture shaped like the board. KiCad draws the board 0.965 x zoom x the
    // picture's height wide, whatever its size (measured).
    let tall = 1260.0 * plan.size[1] / plan.size[0] + 90.0;
    let picture_height = format!("{tall:.0}");
    let picture_zoom = format!("{:.3}", 1260.0 / (0.965 * tall));
    let steps: [&[&str]; 4] = [
        &[
            "pcb",
            "export",
            "gerbers",
            "--no-protel-ext",
            "-l",
            "F.Cu,B.Cu,F.Mask,B.Mask,F.SilkS,Edge.Cuts",
            "-o",
            "gerbers/",
            pcb,
        ],
        &[
            "pcb",
            "export",
            "drill",
            "--excellon-separate-th",
            "-o",
            "gerbers/",
            pcb,
        ],
        &[
            "pcb",
            "render",
            "-o",
            "carrier.png",
            "--width",
            "1400",
            "--zoom",
            &picture_zoom,
            "--height",
            &picture_height,
            pcb,
        ],
        &[
            "sch",
            "export",
            "pdf",
            "-o",
            "schematic.pdf",
            "carrier.kicad_sch",
        ],
    ];
    let runs: Vec<Run> = std::thread::scope(|s| {
        let h: Vec<_> = steps
            .iter()
            .map(|a| s.spawn(|| toolchain::run(&kicad, a, dir, t, None)))
            .collect();
        h.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    if let Some(r) = runs.iter().find(|r| !r.ok) {
        return fail(
            "The fabrication files could not be written",
            failed(r, "KiCad"),
        );
    }
    let mut names: Vec<String> = fs::read_dir(&fab)?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    for need in [
        "F_Cu",
        "B_Cu",
        "F_Mask",
        "B_Mask",
        "Edge_Cuts",
        "-PTH.drl",
        "-NPTH.drl",
    ] {
        if !names.iter().any(|n| n.contains(need)) {
            return fail(
                "The fabrication files are incomplete",
                vec![format!("missing {need}")],
            );
        }
    }
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default());
    for n in &names {
        zip.start_file(n, opts)
            .and_then(|()| Ok(zip.write_all(&fs::read(fab.join(n))?)?))
            .map_err(|e| MakeyError::Io(std::io::Error::other(e.to_string())))?;
    }
    let bytes = zip
        .finish()
        .map_err(|e| MakeyError::Io(std::io::Error::other(e.to_string())))?
        .into_inner();
    write(&dir.join("carrier-gerbers.zip"), &bytes)?;
    Ok(vec![Check::new(
        "carrier_board",
        Status::Pass,
        format!(
            "Carrier board ({:.0} x {:.0} mm) is fully routed. KiCad's electrical, design-rule and schematic-match checks found nothing, and every pad is on the planned connection.",
            plan.size[0], plan.size[1]
        ),
    )])
}

pub fn make(root: &Path, opts: Options) -> MakeyResult<Report> {
    let file = load(root)?;
    let root = root.canonicalize()?;
    let d = design::resolve(library(), &file)?;
    let l = case::layout(&d)?;
    let cables = guide::cables(&l).map_err(MakeyError::InvalidInput)?;
    let shopping = guide::shopping(&d, &l, &cables);
    // PlatformIO runs build scripts it finds in these folders, even if the
    // program never uses them.
    for p in ["firmware/lib", "firmware/boards", "firmware/variants"] {
        if fs::read_dir(root.join(p)).is_ok_and(|mut f| f.next().is_some()) {
            return Err(MakeyError::InvalidInput(format!(
                "{p} can hold scripts that run on your computer during a build. Put the code you need in firmware/src and remove {p}"
            )));
        }
    }
    for p in ["firmware", "firmware/src", "firmware/.pio"] {
        if fs::symlink_metadata(root.join(p)).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(MakeyError::InvalidInput(format!(
                "{p} must be a plain folder, not a link"
            )));
        }
    }
    write_sources(&d, &root)?;
    let build = fresh_build_dir(&root, &file, opts)?;
    let done = |what: &str| {
        if opts.progress {
            eprintln!("  finished: {what}");
        }
    };
    let not_asked = |id: &'static str, what: &str| {
        Check::new(
            id,
            Status::Skipped,
            format!("{what}: turned off for this run; any files are from an earlier one"),
        )
    };
    let (case_r, fw_r, carrier_r) = std::thread::scope(|s| {
        let c = s.spawn(|| {
            if opts.skip_case {
                return Ok(CaseResult {
                    checks: vec![
                        not_asked("case_fit", "Case model and fit"),
                        not_asked("case_print", "Case printability"),
                    ],
                    ..Default::default()
                });
            }
            let r = make_case(&d, &l, &build.join("case"));
            done("case");
            r
        });
        let f = s.spawn(|| {
            if opts.skip_firmware {
                return Ok(FirmwareResult {
                    checks: vec![
                        not_asked("firmware_build", "Firmware build"),
                        not_asked("firmware_boot", "Firmware test run"),
                    ],
                    ..Default::default()
                });
            }
            let r = if d.board.is_pi() {
                software::make_software(&d, &root, &build)
            } else {
                make_firmware(&d, &root, &build)
            };
            done("program");
            r
        });
        let p = s.spawn(|| match (d.carrier, opts.skip_carrier) {
            (false, _) => Ok(vec![]),
            (true, true) => Ok(vec![not_asked("carrier_board", "Carrier board")]),
            _ => {
                let r = make_carrier(&d, &build.join("carrier"));
                done("carrier board");
                r
            }
        });
        let gone = || MakeyError::InvalidInput("a build step stopped unexpectedly".into());
        (
            c.join().unwrap_or_else(|_| Err(gone())),
            f.join().unwrap_or_else(|_| Err(gone())),
            p.join().unwrap_or_else(|_| Err(gone())),
        )
    });
    let (case_r, fw_r, carrier_r) = (case_r?, fw_r?, carrier_r?);
    let mut checks = vec![Check::new(
        "design",
        Status::Pass,
        format!(
            "{} on {}, and the worst case draws {:.0} of {:.0} mA.",
            if d.parts.is_empty() {
                "The design works"
            } else {
                "Every part has its own address or pins"
            },
            d.board.id,
            d.power.total_ma,
            d.power.budget_ma
        ),
    )];
    checks.extend(case_r.checks);
    checks.extend(fw_r.checks);
    checks.extend(carrier_r);

    let mut files = BTreeMap::from([
        ("guide", "build/guide.html".to_string()),
        ("report", "build/report.json".to_string()),
        ("your_code", your_code(&d).to_string()),
    ]);
    let tris: Option<(&[Triangle], &[Triangle])> = case_r
        .meshes
        .as_ref()
        .map(|(b, l)| (b.triangles.as_slice(), l.triangles.as_slice()));
    if let Some((b, lid)) = tris {
        write(
            &build.join("preview.png"),
            &render::exploded_png(&l, b, lid)?,
        )?;
        files.insert("preview", "build/preview.png".into());
        files.insert("print_base", "build/case/base.stl".into());
        files.insert("print_lid", "build/case/lid_print.stl".into());
    }
    if build.join("carrier/carrier-gerbers.zip").is_file() {
        files.insert(
            "carrier_gerbers",
            "build/carrier/carrier-gerbers.zip".into(),
        );
        files.insert("carrier_picture", "build/carrier/carrier.png".into());
    }
    if !fw_r.screens.is_empty() {
        files.insert("screen", "build/firmware/screen-1.png".into());
    }
    let html = guide::html(&GuideInput {
        design: &d,
        layout: &l,
        cables: &cables,
        shopping: &shopping,
        checks: &checks,
        meshes: tris,
        screens: &fw_r.screens,
        case_picture: &fs::read(build.join("preview.png")).unwrap_or_default(),
        carrier_picture: fs::read(build.join("carrier/carrier.png")).ok().as_deref(),
        print_summary: case_r.print.as_deref(),
    });
    write(&build.join("guide.html"), html.as_bytes())?;

    let all = |ids: &[&str]| {
        ids.iter().all(|id| {
            checks
                .iter()
                .any(|c| c.id == *id && c.status == Status::Pass)
        })
    };
    let mut ready = BTreeMap::from([
        ("to_print", all(&["case_fit", "case_print"])),
        ("to_flash", all(&["firmware_build", "firmware_boot"])),
    ]);
    if d.carrier {
        // The case holds the carrier, so a board that does not fit is not ready.
        ready.insert("to_order_board", all(&["carrier_board", "case_fit"]));
    }
    let status = if checks.iter().any(|c| c.status == Status::Fail) {
        Status::Fail
    } else if checks.iter().any(|c| c.status == Status::Skipped) {
        Status::Skipped
    } else {
        Status::Pass
    };
    let report = Report {
        name: d.name.clone(),
        status,
        ready,
        checks,
        notes: d.notes.clone(),
        power_ma: d.power.total_ma,
        case_mm: l.outer,
        cables,
        shopping,
        files,
        screens: (1..)
            .zip(&fw_r.screens)
            .map(|(i, s)| (s.0.clone(), format!("build/firmware/screen-{i}.png")))
            .collect(),
        not_checked: NOT_CHECKED.to_vec(),
    };
    write(
        &build.join("report.json"),
        &serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(report)
}

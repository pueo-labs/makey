//! The Raspberry Pi side: what gets generated, and that it runs with made-up
//! readings. The real drivers are covered by `scripts/check-pi-drivers.sh`.
use makey_core::build::design::{self, Design};
use makey_core::build::library::library;
use makey_core::build::make::{FirmwareResult, Status};
use makey_core::build::{software, toolchain};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const BOARDS: [&str; 2] = ["pi-5", "pi-zero-2w"];

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("makey-pi-test-{}-{n}", std::process::id()));
        fs::create_dir_all(&p).unwrap();
        Folder(p)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn resolve(file: Value) -> Design {
    design::resolve(library(), &serde_json::from_value(file).unwrap()).unwrap()
}

fn device(board: &str, parts: &[(&str, &str)]) -> Design {
    let parts: Vec<Value> = parts
        .iter()
        .map(|(id, part)| {
            let mut p = json!({"id": id, "part": part});
            if *part == "leds" {
                p["count"] = json!(8);
            }
            p
        })
        .collect();
    resolve(json!({"name": "Test", "idea": "A test.", "board": board, "parts": parts}))
}

fn file(d: &Design, name: &str) -> String {
    let path = format!("software/{name}");
    let sw = software::generate(d);
    sw.files.into_iter().find(|f| f.0 == path).unwrap().1
}

/// True when the tools are there. CI sets MAKEY_REQUIRE_PI so that a missing tool
/// cannot pass for a passing test.
fn can_run() -> bool {
    let found = toolchain::find("pi-python").is_some();
    assert!(
        found || std::env::var_os("MAKEY_REQUIRE_PI").is_none(),
        "run scripts/setup-tools.sh pi"
    );
    if !found {
        eprintln!("skipped: run scripts/setup-tools.sh pi");
    }
    found
}

fn run(d: &Design, root: &Path, app: Option<&str>) -> FirmwareResult {
    software::write_sources(d, root).unwrap();
    if let Some(app) = app {
        fs::write(root.join("software/app.py"), app).unwrap();
    }
    software::make_software(d, root, &root.join("build")).unwrap()
}

fn passes(r: &FirmwareResult) {
    for c in &r.checks {
        assert!(c.status == Status::Pass, "{}: {:?}", c.summary, c.details);
    }
    assert_eq!(r.checks[0].id, "firmware_build");
    assert_eq!(r.checks[1].id, "firmware_boot");
}

/// The details of the check that failed.
fn fails(r: &FirmwareResult, id: &str) -> String {
    let c = r.checks.iter().find(|c| c.id == id).unwrap();
    assert!(c.status == Status::Fail, "{id} should fail: {}", c.summary);
    c.details.join("\n")
}

#[test]
fn every_part_has_a_driver_and_exact_packages_on_both_boards() {
    for board in BOARDS {
        for p in &library().parts {
            let d = device(board, &[("thing", &p.id)]);
            let hardware = file(&d, "hardware.py");
            assert!(hardware.contains("\nthing = "), "{}: {hardware}", p.id);
            assert!(file(&d, &format!("makey_parts/{}.py", p.driver)).contains("class "));
            let needs = file(&d, "requirements.txt");
            for line in needs.lines().filter(|l| !l.starts_with(['#', ' '])) {
                assert!(line.contains("=="), "{line}");
            }
            assert_eq!(
                needs.contains("--hash=sha256:"),
                p.driver != "neopixel",
                "{}",
                p.id
            );
            assert!(
                ![
                    "@SLUG@",
                    "@I2C@",
                    "@SPI@",
                    "@GPIO@",
                    "@STEADY_SPI@",
                    "@unit"
                ]
                .iter()
                .any(|blank| file(&d, "install.sh").contains(blank)),
                "a blank was left"
            );
        }
    }
}

#[test]
fn hardware_uses_the_pins_addresses_and_limits_of_the_design() {
    let d = device(
        "pi-5",
        &[("left", "oled-1.3"), ("press", "button"), ("glow", "leds")],
    );
    let h = file(&d, "hardware.py");
    let address = d.parts[0].address.as_deref().unwrap();
    assert!(
        h.contains(&format!("left = ScreenPart(\"left\", {address})")),
        "{h}"
    );
    let pin = d.parts[1].wires["SIG"].gpio.unwrap();
    assert!(h.contains(&format!("press = ButtonPart({pin})")), "{h}");
    assert!(
        h.contains(&format!("(\"press\", \"GPIO{pin}\", press)")),
        "{h}"
    );
    let cap = d.power.led_brightness_cap.unwrap();
    assert!(
        h.contains(&format!("glow = LedsPart(count=8, cap={cap})")),
        "{h}"
    );
    assert_eq!(d.parts[2].wires["SIG"].gpio, Some(10), "the SPI data pin");
}

#[test]
fn the_installer_turns_on_only_what_is_needed() {
    let has = |d: &Design, line: &str| file(d, "install.sh").lines().any(|l| l.starts_with(line));
    let leds = device("pi-zero-2w", &[("glow", "leds")]);
    assert!(has(&leds, "NEED_SPI=yes") && has(&leds, "NEED_I2C=no"));
    assert!(has(&leds, "STEADY_SPI=yes"));
    assert!(has(&device("pi-5", &[("glow", "leds")]), "STEADY_SPI=no"));
    let air = device("pi-5", &[("air", "co2")]);
    assert!(has(&air, "NEED_I2C=yes") && has(&air, "NEED_SPI=no") && has(&air, "NEED_GPIO=no"));
    assert!(!file(&air, "install.sh").contains("--unit 3"));
}

#[test]
fn several_copies_know_their_number() {
    let d = resolve(
        json!({"name": "Tag", "idea": "", "board": "pi-5", "copies": 4,
        "parts": [{"id": "press", "part": "button"}]}),
    );
    assert!(file(&d, "hardware.py").contains("UNITS = 4"));
    assert!(file(&d, "install.sh").contains("bash install.sh --unit 3"));
    if can_run() {
        let f = Folder::new();
        let app =
            "from hardware import *\n\ndef app_loop():\n    assert unit == 0 and UNITS == 4\n";
        passes(&run(&d, &f.0, Some(app)));
    }
}

#[test]
fn text_from_the_idea_cannot_escape_into_files() {
    let nasty = "x\"\"\"\nimport os\r\nos.system('a')\u{2028}b\u{85}$(touch c)`d`\\";
    let name = "x\"\"\" $(touch c)`d`\\ '; import os #";
    let d = resolve(json!({"name": name, "idea": nasty, "board": "pi-5",
        "parts": [{"id": "screen", "part": "oled-1.3"}]}));
    let sw = software::generate(&d);
    for line in sw.app_py.lines() {
        assert!(!line.trim_start().starts_with("import os"), "{line}");
        assert!(!line.trim_start().starts_with("os."), "{line}");
    }
    assert!(!sw.app_py.contains(['\\', '\r', '\u{2028}', '\u{85}', '\0']));
    assert!(!sw.app_py.contains("\"\"\""));
    for (path, text) in &sw.files {
        assert!(!text.contains("touch c"), "{path}");
        assert!(!text.contains("os.system"), "{path}");
    }
    if can_run() {
        let f = Folder::new();
        passes(&run(&d, &f.0, None));
    }
}

#[test]
fn names_that_mean_something_in_python_are_refused() {
    for id in ["lambda", "print", "datetime", "json", "number"] {
        let on = |board: &str| {
            let file = json!({"name": "T", "idea": "", "board": board, "parts": [{"id": id, "part": "button"}]});
            design::resolve(library(), &serde_json::from_value(file).unwrap())
        };
        let e = on("pi-5").unwrap_err().to_string();
        assert!(e.contains(id) && e.contains("Python"), "{e}");
        assert!(on("feather-esp32-s3").is_ok(), "{id} is fine in C++");
    }
}

#[test]
fn app_py_belongs_to_the_person() {
    let f = Folder::new();
    let app = f.0.join("software/app.py");
    software::write_sources(
        &device("pi-5", &[("air", "co2"), ("screen", "oled-1.3")]),
        &f.0,
    )
    .unwrap();
    assert!(fs::read_to_string(&app).unwrap().contains("air.co2_ppm"));
    let gone = f.0.join("software/makey_parts/scd4x.py");
    assert!(gone.exists());
    // Still the starter, so it follows the design.
    let d = device("pi-5", &[("press", "button")]);
    software::write_sources(&d, &f.0).unwrap();
    assert!(fs::read_to_string(&app).unwrap().contains("press.clicked"));
    assert!(!gone.exists(), "drivers of removed parts go away");
    // Edited, so it stays.
    fs::write(&app, "# mine\n").unwrap();
    software::write_sources(&device("pi-5", &[("air", "co2")]), &f.0).unwrap();
    assert_eq!(fs::read_to_string(&app).unwrap(), "# mine\n");
}

#[cfg(unix)]
#[test]
fn a_linked_folder_is_refused() {
    let (f, elsewhere) = (Folder::new(), Folder::new());
    std::os::unix::fs::symlink(&elsewhere.0, f.0.join("software")).unwrap();
    assert!(software::write_sources(&device("pi-5", &[("press", "button")]), &f.0).is_err());
    assert_eq!(fs::read_dir(&elsewhere.0).unwrap().count(), 0);
}

#[test]
fn starters_run_for_every_part() {
    if !can_run() {
        return;
    }
    // Every part, spread over both boards.
    let sets: [(&str, &[(&str, &str)]); 3] = [
        (
            "pi-5",
            &[
                ("screen", "oled-1.3"),
                ("light", "light"),
                ("wave", "gesture"),
                ("far", "distance"),
                ("sun", "uv"),
                ("air", "climate"),
                ("press", "button"),
            ],
        ),
        (
            "pi-zero-2w",
            &[
                ("gas", "co2"),
                ("hour", "clock"),
                ("move", "motion"),
                ("tip", "tilt"),
                ("buzz", "haptic"),
                ("dial", "knob"),
            ],
        ),
        (
            "pi-5",
            &[
                ("small", "oled-0.96"),
                ("glow", "leds"),
                ("someone", "presence"),
                ("beep", "buzzer"),
            ],
        ),
    ];
    let covered: Vec<&str> = sets.iter().flat_map(|s| s.1.iter().map(|p| p.1)).collect();
    for p in &library().parts {
        assert!(covered.contains(&p.id.as_str()), "{} is not covered", p.id);
    }
    for (board, parts) in sets {
        let f = Folder::new();
        let r = run(&device(board, parts), &f.0, None);
        passes(&r);
        let screens = parts.iter().any(|p| p.1.starts_with("oled"));
        assert_eq!(!r.screens.is_empty(), screens);
        let left: Vec<_> = fs::read_dir(f.0.join("software"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.contains("cache"))
            .collect();
        assert!(left.is_empty(), "the test run leaves nothing behind");
    }
}

#[test]
fn a_wireless_board_without_parts_runs() {
    if can_run() {
        let d = resolve(json!({"name": "Alone", "idea": "", "board": "pi-5",
            "wireless": true, "parts": []}));
        passes(&run(&d, &Folder::new().0, None));
    }
}

#[test]
fn a_story_plays_out_and_its_pictures_are_kept() {
    if !can_run() {
        return;
    }
    let d = device(
        "pi-5",
        &[
            ("screen", "oled-1.3"),
            ("dial", "knob"),
            ("seat", "distance"),
        ],
    );
    let app = r#"
from hardware import *

clicks = 0
saved = load_setting("clicks", 0)

def app_simulate(ms):
    seat.mm = 600 if ms < 9000 else 1800
    dial.clicked = sim_at(5000) or sim_at(7000)
    if sim_at(8000):
        sim_snapshot("two clicks")
    if sim_at(12000):
        assert clicks == 2, clicks
        sim_snapshot("away")

def app_loop():
    global clicks
    if dial.clicked:
        clicks += 1
        save_setting("clicks", clicks)
        assert load_setting("clicks", 0) == clicks
    screen.clear()
    screen.centered(clicks if seat.mm < 1000 else "away", 20, 3)
    screen.show()
"#;
    let f = Folder::new();
    let r = run(&d, &f.0, Some(app));
    passes(&r);
    let picture = |name: &str| &r.screens.iter().find(|s| s.0 == name).unwrap().1;
    assert!(picture("two-clicks").starts_with(b"\x89PNG"));
    assert_ne!(picture("two-clicks"), picture("away"));
    assert!(f.0.join("build/firmware/screen-1.png").is_file());
    assert!(f.0.join("build/firmware/emulator.log").is_file());
}

#[test]
fn mistakes_are_found_before_it_reaches_a_pi() {
    if !can_run() {
        return;
    }
    let d = device("pi-5", &[("air", "co2"), ("screen", "oled-1.3")]);
    let cases = [
        (
            "def app_loop():\n    if air.co2_ppm > 900\n        pass\n",
            "expected ':'",
        ),
        (
            "def app_loop():\n    print(air.co2)\n",
            "'air' has no 'co2'. It has: co2_ppm",
        ),
        (
            "def app_loop():\n    screen.centred(\"a\", 1)\n",
            "centered",
        ),
        (
            "def app_loop():\n    print(threshold)\n",
            "'threshold' is not defined",
        ),
        ("n = 0\ndef app_loop():\n    n += 1\n", "global n"),
        (
            "import numpy\ndef app_loop():\n    pass\n",
            "my-requirements.txt",
        ),
        ("def loop():\n    pass\n", "no app_loop()"),
    ];
    let f = Folder::new();
    for (app, expected) in cases {
        let r = run(&d, &f.0, Some(&format!("from hardware import *\n{app}")));
        let found = fails(&r, "firmware_build");
        assert!(found.contains(expected), "{expected}: {found}");
        assert!(found.contains("app.py:"), "{found}");
        assert!(r.checks[1].status == Status::Skipped);
    }
}

#[test]
fn a_program_that_stops_hangs_or_pries_fails_the_test_run() {
    if !can_run() {
        return;
    }
    let d = device("pi-5", &[("air", "co2")]);
    let f = Folder::new();
    let secret = f.0.join("secret.txt");
    fs::write(&secret, "hunter2").unwrap();
    let fail = |body: &str| {
        let app =
            format!("from hardware import *\nimport os, socket\n\ndef app_loop():\n    {body}\n");
        fails(&run(&d, &f.0, Some(&app)), "firmware_boot")
    };
    assert!(fail("1 / (millis() // 1000 - 5)").contains("ZeroDivisionError"));
    fail("raise SystemExit"); // stopping politely is still stopping

    // Your own environment is never passed on.
    let app = "from hardware import *\nimport os\n\ndef app_loop():\n    assert set(os.environ) <= {'PATH', 'LANG', 'HOME', 'TMPDIR', 'LC_CTYPE', 'PWD', 'SHLVL', '_', 'OLDPWD', 'GPIOZERO_PIN_FACTORY', 'LG_WD'}, set(os.environ)\n    open(os.path.expanduser('~/note'), 'w').close()\n";
    passes(&run(&d, &f.0, Some(app)));

    let log = fs::read_to_string(f.0.join("build/firmware/emulator.log")).unwrap();
    if !log.contains("MAKEY CONFINED yes") {
        eprintln!("skipped: this system cannot limit programs");
        return;
    }
    let pry = fail(&format!("print(open({secret:?}).read())"));
    assert!(
        pry.contains("PermissionError") && !pry.contains("hunter2"),
        "{pry}"
    );
    for change in [
        "os.chmod({}, 0o777)",
        "os.utime({}, (1, 1))",
        "os.setxattr({}, 'user.a', b'b')",
    ] {
        let change = change.replace("{}", &format!("{secret:?}"));
        assert!(fail(&change).contains("PermissionError"), "{change}");
    }
    assert!(fail("open('app.py', 'a')").contains("PermissionError"));
    assert!(fail("socket.create_connection(('127.0.0.1', 9))").contains("no network"));
}

//! The idea-to-build flow without external tools: planning rules, layout over
//! many random builds, generated files, and the boot and board judges.
use makey_core::build::case::{self, Home};
use makey_core::build::design::{self, BuildFile, Design};
use makey_core::build::{
    carrier, firmware, guide,
    library::{Part, library},
    make,
};
use serde_json::json;
use std::collections::BTreeSet;

fn file(board: &str, parts: &[(&str, &str, Option<u32>)]) -> BuildFile {
    let parts: Vec<_> = parts
        .iter()
        .map(|(id, part, n)| {
            let mut v = json!({"id": id, "part": part});
            if let Some(n) = n {
                v["count"] = json!(n);
            }
            v
        })
        .collect();
    serde_json::from_value(json!({"name": "Test", "idea": "", "board": board, "parts": parts}))
        .unwrap()
}

fn design(board: &str, parts: &[(&str, &str, Option<u32>)]) -> Result<Design, String> {
    design::resolve(library(), &file(board, parts)).map_err(|e| e.to_string())
}

/// Controllers that parts can be joined to.
fn hubs() -> impl Iterator<Item = &'static Part> {
    library().boards.iter().filter(|b| !b.qt.is_empty())
}

/// Every rule a layout must keep, checked from the outside.
fn check_layout(d: &Design) {
    let l = case::layout(d).unwrap();
    let eps = 1e-6;
    for (i, a) in l.envelopes.iter().enumerate() {
        for k in 0..2 {
            // The USB socket reaches into its own opening.
            let usb = k == 0 && a.what.starts_with("USB");
            assert!(usb || a.min[k] >= l.wall - eps, "{a:?} in the wall");
            assert!(a.max[k] <= l.outer[k] - l.wall + eps, "{a:?} in the wall");
        }
        assert!(
            a.min[2] >= l.wall - eps && a.max[2] <= l.base_h + eps,
            "{a:?}"
        );
        for b in &l.envelopes[i + 1..] {
            let hit = (0..3).all(|k| a.min[k] < b.max[k] - eps && b.min[k] < a.max[k] - eps);
            assert!(a.owner == b.owner || !hit, "{a:?} hits {b:?}");
        }
    }
    for p in &d.parts {
        if matches!(p.part.mount.as_str(), "lid" | "base") {
            let n = l.mounts.iter().filter(|m| m.owner == p.id).count();
            assert_eq!(n, 4, "{} needs four supports", p.id);
        }
    }
    // No post may stand where a component or another board goes.
    for m in &l.mounts {
        let (low, high) = match m.home {
            case::Home::Base => (l.wall, m.seat_z),
            case::Home::Lid => (m.seat_z, l.base_h),
        };
        for e in &l.envelopes {
            let gap = |k: usize| (e.min[k] - m.at[k]).max(m.at[k] - e.max[k]).max(0.0);
            let beside = gap(0).hypot(gap(1)) >= case::POST_OD / 2.0;
            let apart = e.min[2] >= high - eps || e.max[2] <= low + eps;
            assert!(beside || apart, "a post for {} hits {e:?}", m.owner);
        }
    }
    guide::cables(&l).unwrap();
}

#[test]
fn every_part_works_alone_on_every_board() {
    for b in hubs() {
        for p in &library().parts {
            let count = p.max_ma_each.map(|_| 8);
            let d = design(&b.id, &[("thing", &p.id, count)])
                .unwrap_or_else(|e| panic!("{} on {}: {e}", p.id, b.id));
            check_layout(&d);
            let fw = firmware::generate(&d);
            assert!(fw.hardware_cpp.contains(" thing("), "{}", p.id);
            assert!(fw.app_cpp.contains("void app_loop()"));
        }
    }
}

#[test]
fn random_builds_either_fit_or_explain_themselves() {
    let parts = &library().parts;
    let mut seed = 0x2545_F491_u64;
    let mut next = move |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % n
    };
    let mut built = 0;
    for _ in 0..400 {
        let n = 1 + next(8);
        let picks: Vec<(String, &str, Option<u32>)> = (0..n)
            .map(|i| {
                let p = &parts[next(parts.len())];
                (format!("p{i}"), p.id.as_str(), p.max_ma_each.map(|_| 8))
            })
            .collect();
        let list: Vec<_> = picks.iter().map(|(a, b, c)| (a.as_str(), *b, *c)).collect();
        match design("auto", &list) {
            Ok(d) => {
                check_layout(&d);
                if d.carrier {
                    check_carrier(&d);
                }
                built += 1;
            }
            Err(e) => assert!(
                ["I2C_ADDRESS_CONFLICT", "POWER_BUDGET", "PINS_EXHAUSTED"]
                    .iter()
                    .any(|c| e.contains(c)),
                "{e}"
            ),
        }
    }
    assert!(built > 100, "only {built} builds worked");
}

fn check_carrier(d: &Design) {
    let p = carrier::plan(d);
    let inside = |x: f64, y: f64| x > 1.0 && y > 1.0 && x < p.size[0] - 1.0 && y < p.size[1] - 1.0;
    let pads: Vec<(String, [f64; 2])> = p
        .comps
        .iter()
        .flat_map(|c| {
            c.pads.iter().map(move |q| {
                (
                    format!("{}.{}", c.reference, q.number),
                    [c.at[0] + q.at[0], c.at[1] + q.at[1]],
                )
            })
        })
        .collect();
    let dist = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    for (i, (name, at)) in pads.iter().enumerate() {
        assert!(inside(at[0], at[1]), "{name} is off the board");
        for h in &p.holes {
            assert!(dist(*at, *h) > 3.0, "{name} is under a screw");
        }
        for (other, b) in &pads[i + 1..] {
            assert!(dist(*at, *b) > 2.5, "{name} touches {other}");
        }
    }
    let nets = carrier::expected_nets(&p);
    for net in nets.values().collect::<BTreeSet<_>>() {
        let n = nets.values().filter(|v| *v == net).count();
        assert!(n >= 2, "{net} goes nowhere");
    }
}

#[test]
fn knob_prefers_the_board_that_needs_no_soldering() {
    let d = design("auto", &[("knob", "knob", None)]).unwrap();
    assert_eq!(d.board.id, "feather-esp32-v2");
    assert!(d.parts[0].address_change.is_none());
    let d = design("feather-esp32-s3", &[("knob", "knob", None)]).unwrap();
    assert_ne!(d.parts[0].address.as_deref(), Some("0x36"));
    assert!(d.parts[0].address_change.is_some());
}

#[test]
fn addresses_never_collide_and_shortages_are_explained() {
    let d = design("auto", &[("a", "oled-1.3", None), ("b", "oled-0.96", None)]).unwrap();
    assert_ne!(d.parts[0].address, d.parts[1].address);
    let three = [
        ("a", "oled-1.3", None),
        ("b", "oled-1.3", None),
        ("c", "oled-1.3", None),
    ];
    assert!(
        design("auto", &three)
            .unwrap_err()
            .contains("I2C_ADDRESS_CONFLICT")
    );
}

#[test]
fn inputs_avoid_unsafe_pins() {
    for b in hubs() {
        let parts: Vec<(String, &str, Option<u32>)> =
            (0..6).map(|i| (format!("b{i}"), "button", None)).collect();
        let list: Vec<_> = parts.iter().map(|(a, b, c)| (a.as_str(), *b, *c)).collect();
        let d = design(&b.id, &list).unwrap();
        let mut used = BTreeSet::new();
        for p in &d.parts {
            let g = p.wires["SIG"].gpio.unwrap();
            assert!(used.insert(g), "GPIO{g} used twice");
            for bad in [&b.strapping, &b.input_only, &b.led_pins] {
                assert!(!bad.contains(&g), "GPIO{g} on {}", b.id);
            }
        }
    }
}

#[test]
fn leds_stay_inside_the_usb_budget() {
    let d = design("auto", &[("glow", "leds", Some(64))]).unwrap();
    let cap = d.power.led_brightness_cap.unwrap();
    assert!(cap < 255 && d.power.total_ma <= d.power.budget_ma);
    assert!(
        firmware::generate(&d)
            .hardware_cpp
            .contains(&format!(", 64, {cap})"))
    );
    assert!(
        design("auto", &[("glow", "leds", Some(300))])
            .unwrap_err()
            .contains("POWER_BUDGET")
    );
    assert!(
        design("auto", &[("glow", "leds", None)])
            .unwrap_err()
            .contains("count")
    );
}

#[test]
fn power_limits_follow_the_regulator_and_the_supply() {
    let parts = [
        ("s", "oled-1.3", None),
        ("a", "co2", None),
        ("d", "knob", None),
    ];
    assert!(design("auto", &parts).unwrap().power.total_ma <= 500.0);
    let mut f = file("auto", &parts);
    f.wireless = true;
    let e = design::resolve(library(), &f).unwrap_err().to_string();
    assert!(e.contains("regulator") && e.contains("wireless"), "{e}");
    assert_eq!(e.matches("INVALID_INPUT").count(), 1, "{e}");
    let d = design("auto", &[("glow", "leds", Some(32))]).unwrap();
    assert!(d.notes.iter().any(|n| n.contains("1 A")));
    assert_eq!(make::uses_radio("#include <WiFi.h>\n"), Some("WiFi"));
    assert_eq!(make::uses_radio("// WiFi is off\n"), None);
}

#[test]
fn a_board_without_holes_or_sockets_can_still_be_a_wireless_node() {
    let node = |extra: serde_json::Value| {
        let mut v = json!({"name": "Node", "idea": "", "board": "xiao-esp32c6", "wireless": true});
        v.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let f: BuildFile = serde_json::from_value(v).unwrap();
        design::resolve(library(), &f).map_err(|e| e.to_string())
    };
    let d = node(json!({"copies": 12})).unwrap();
    check_layout(&d);
    let l = case::layout(&d).unwrap();
    assert_eq!(l.fences.len(), 8);
    let s = guide::shopping(&d, &l, &[]);
    let n = |word: &str| {
        s.items
            .iter()
            .find(|i| i.item.contains(word))
            .unwrap()
            .quantity
    };
    assert_eq!(n("XIAO"), 4, "sold in threes");
    assert_eq!(n("screw"), 48, "four for each case");
    let fw = firmware::generate(&d);
    assert!(fw.hardware_h.contains("constexpr int UNITS = 12;"));
    assert!(fw.hardware_cpp.contains("if (unit_command(line)) return;"));
    assert!(
        !firmware::generate(&node(json!({})).unwrap())
            .hardware_cpp
            .contains("unit_command")
    );

    assert!(
        node(json!({"wireless": false}))
            .unwrap_err()
            .contains("wireless")
    );
    assert!(node(json!({"copies": 0})).unwrap_err().contains("copies"));
    let screen = json!({"parts": [{"id": "screen", "part": "oled-1.3"}]});
    assert!(node(screen).unwrap_err().contains("no STEMMA QT socket"));
    let button = json!({"parts": [{"id": "go", "part": "button"}]});
    assert!(node(button).unwrap_err().contains("no carrier board"));
}

#[test]
fn a_reversed_presence_plug_cannot_put_5v_on_its_output() {
    let p = library().part("presence").unwrap();
    assert_eq!(p.wired.as_ref().unwrap().pins[1], "SIG");
}

#[test]
fn the_shopping_list_has_what_the_guide_asks_for() {
    let mut f = file("auto", &[("glow", "leds", Some(8)), ("now", "clock", None)]);
    f.carrier = "none".into();
    let d = design::resolve(library(), &f).unwrap();
    let l = case::layout(&d).unwrap();
    let s = guide::shopping(&d, &l, &guide::cables(&l).unwrap());
    for want in ["1N4001", "330 ohm", "CR1220"] {
        assert!(s.items.iter().any(|i| i.item.contains(want)), "{want}");
    }
}

#[test]
fn folders_that_can_run_build_scripts_are_refused() {
    let dir = std::env::temp_dir().join(format!("makey-lib-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("firmware/lib/evil")).unwrap();
    std::fs::write(
        dir.join("makey.build.json"),
        serde_json::to_string(&file("auto", &[("air", "co2", None)])).unwrap(),
    )
    .unwrap();
    let all_off = make::Options {
        skip_case: true,
        skip_firmware: true,
        skip_carrier: true,
        progress: false,
    };
    let e = make::make(&dir, all_off).unwrap_err().to_string();
    assert!(e.contains("firmware/lib"), "{e}");
    std::fs::remove_dir_all(dir.join("firmware/lib")).unwrap();
    make::make(&dir, all_off).unwrap();
    let left = std::fs::read_dir(dir.join("firmware/src")).unwrap();
    assert!(
        left.flatten()
            .all(|f| !f.file_name().to_string_lossy().contains("tmp"))
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Joins found in `plan` between a header pin and a net.
fn header_nets(plan: &carrier::Plan) -> Vec<(u32, [f64; 2], String)> {
    let h = plan.comps.iter().find(|c| c.reference == "U1").unwrap();
    h.pads
        .iter()
        .filter_map(|p| {
            let at = [h.at[0] + p.at[0], h.at[1] + p.at[1]];
            Some((p.number.parse().unwrap(), at, p.net.clone()?))
        })
        .collect()
}

#[test]
fn each_raspberry_pi_gets_its_own_pins_and_parts() {
    let list = [
        ("glow", "leds", Some(8)),
        ("go", "button", None),
        ("who", "presence", None),
        ("beep", "buzzer", None),
    ];
    for board in ["pi-5", "pi-zero-2w"] {
        let mut d = design(board, &list).unwrap();
        let mut pins: Vec<u32> = d
            .parts
            .iter()
            .flat_map(|p| p.wires.values().map(|w| w.pin))
            .collect();
        let all = pins.len();
        pins.sort_unstable();
        pins.dedup();
        assert_eq!(pins.len(), all, "one socket fits on a pin");
        assert!(!pins.contains(&6), "the plug-in cable's ground");

        let l = case::layout(&d).unwrap();
        let cables = guide::cables(&l).unwrap();
        d.copies = 3;
        let s = guide::shopping(&d, &l, &cables);
        let count = |word: &str| -> u32 {
            let found = s.items.iter().filter(|i| i.item.contains(word));
            found.map(|i| i.quantity).sum()
        };
        assert_eq!(count("Header") - count("with Header"), 3);
        assert_eq!(count("Standoffs"), 6, "sold in pairs, four to a device");
    }
}

#[test]
fn raspberry_pi_header_boards_match_the_raspberry_pi() {
    let parts = &library().parts;
    let mut seed = 0x1234_5678_u64;
    let mut next = move |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % n
    };
    let mut boards = 0;
    for _ in 0..200 {
        let pick: Vec<_> = (0..1 + next(7))
            .map(|_| &parts[next(parts.len())])
            .collect();
        let ids: Vec<String> = (0..pick.len()).map(|i| format!("p{i}")).collect();
        let list: Vec<_> = ids
            .iter()
            .zip(&pick)
            .map(|(id, p)| (id.as_str(), p.id.as_str(), p.max_ma_each.map(|_| 8)))
            .collect();
        for board in ["pi-5", "pi-zero-2w"] {
            let Ok(d) = design(board, &list) else {
                continue;
            };
            if case::layout(&d).is_err() {
                continue;
            }
            check_layout(&d);
            if !d.carrier {
                continue;
            }
            boards += 1;
            let plan = carrier::plan(&d);
            assert!(plan.on_top);
            // Official layout: holes 58 mm apart, 3.5 mm in; header centred
            // between them, in line with the upper pair.
            let top = d.board.size_mm.unwrap()[1] - 3.5;
            assert_eq!(
                plan.holes,
                [[3.5, 3.5], [3.5, top], [61.5, 3.5], [61.5, top]]
            );
            for (pin, at, net) in header_nets(&plan) {
                let col = f64::from((pin - 1) / 2);
                let x = 32.5 + (col - 9.5) * 2.54;
                let y = top + if pin % 2 == 0 { 1.27 } else { -1.27 };
                assert!((at[0] - x).abs() < 0.01 && (at[1] - y).abs() < 0.01);
                match net.as_str() {
                    "+5V" => assert!([2, 4].contains(&pin)),
                    "+3V3" => assert!([1, 17].contains(&pin)),
                    "GND" => assert!([6, 9, 14, 20, 25, 30, 34, 39].contains(&pin)),
                    // Reserved for an identity chip this board does not have.
                    _ => assert!(![27, 28].contains(&pin), "{net} on pin {pin}"),
                }
            }
            for p in d.parts.iter().filter(|p| p.part.driver == "neopixel") {
                assert_eq!(p.wires["SIG"].pin, 19, "LED data needs SPI MOSI");
            }
        }
    }
    assert!(boards > 100, "only {boards} boards were tried");
}

#[test]
fn a_raspberry_pi_is_only_used_when_asked_for() {
    let d = design("auto", &[("air", "co2", None)]).unwrap();
    assert!(!d.board.is_pi());
    let two_strips = [("a", "leds", Some(8)), ("b", "leds", Some(8))];
    assert!(design("pi-5", &two_strips).is_err());
}

#[test]
fn firmware_reports_lost_parts_and_unset_clocks() {
    let d = design(
        "feather-esp32-s3",
        &[
            ("screen", "oled-1.3", None),
            ("hour", "clock", None),
            ("air", "co2", None),
        ],
    )
    .unwrap();
    let fw = firmware::generate(&d);
    for part in [
        "say_status()",
        "\"status\"",
        "app_command(line)",
        "setTimeOut",
    ] {
        assert!(fw.hardware_cpp.contains(part), "{part}");
    }
    assert!(!fw.hardware_cpp.contains("unit_command"));
    assert!(
        fw.hardware_h
            .contains("void app_command(const char *line);")
    );
    for value in [
        "!air.ok ? String(\"check air\")",
        "!hour.ok ? String(\"check hour\")",
        "!hour.set ? String(\"set time\")",
    ] {
        assert!(fw.app_cpp.contains(value), "{value}");
    }
    // The day the program was built is not the time.
    let all = format!("{}{}{}", fw.hardware_cpp, fw.hardware_h, fw.parts_h);
    assert!(all.contains("struct ClockPart") && !all.contains("__DATE__"));
}

#[test]
fn named_pictures_win_over_automatic_ones() {
    let shot = |id: &str, v: u8| (id.to_string(), vec![v; 1024]);
    let auto = make::pick_screens((0..9).map(|i| shot("screen", i)).collect());
    assert!(
        auto.len() <= 4 && auto.iter().all(|s| s.1[0] != 0),
        "blank frames are dropped"
    );
    let named = make::pick_screens(vec![
        shot("screen", 1),
        shot("screen@snoozed", 2),
        shot("screen", 3),
    ]);
    assert_eq!(named, vec![("snoozed".to_string(), vec![2; 1024])]);
}

#[test]
fn flash_layout_follows_platformio() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let boot = dir.join("own-bootloader.bin");
    std::fs::write(&boot, b"BOOT").unwrap();
    let meta = |at: &str| {
        format!(
            "a notice\n{}\n",
            json!({"simulator": {"extra": {
                "flash_images": [{"offset": "0x1000", "path": boot}],
                "application_offset": at}}})
        )
    };
    let img = make::flash_image(&meta("0x10000"), b"APP").unwrap();
    assert_eq!(&img[0x1000..0x1004], b"BOOT");
    assert_eq!(&img[0x10000..0x10004], b"APP\xFF");
    assert!(make::flash_image(&meta("0x7fffff"), b"APP").is_err());
    assert!(make::flash_image("no json", b"APP").is_err());
}

#[test]
fn bad_requests_are_refused() {
    for id in ["Screen", "1a", "delay", "a b", "", "x\"y"] {
        assert!(design("auto", &[(id, "light", None)]).is_err(), "{id:?}");
    }
    assert!(design("auto", &[("a", "light", None), ("a", "uv", None)]).is_err());
    assert!(
        design("auto", &[("a", "toaster", None)])
            .unwrap_err()
            .contains("Available parts")
    );
    assert!(design("arduino", &[("a", "light", None)]).is_err());
    let extra = json!({"name": "T", "idea": "", "parts": [], "color": "red"});
    assert!(serde_json::from_value::<BuildFile>(extra).is_err());
}

#[test]
fn text_from_the_idea_cannot_escape_into_files() {
    let mut f = file(
        "auto",
        &[("screen", "oled-1.3", None), ("go", "button", None)],
    );
    f.name = "x\"); system(\"ls\") </script><b>".into();
    f.idea = "line\n#include \"/etc/passwd\" </style><script>alert(1)</script> \\".into();
    let d = design::resolve(library(), &f).unwrap();
    let app = firmware::generate(&d).app_cpp;
    assert!(!app.contains("system(\"") && !app.contains("\n#include \"/etc"));
    let l = case::layout(&d).unwrap();
    let html = guide::html(&guide::GuideInput {
        case_picture: &[],
        design: &d,
        layout: &l,
        cables: &[],
        shopping: &guide::shopping(&d, &l, &[]),
        checks: &[],
        meshes: None,
        screens: &[],
        carrier_picture: None,
        print_summary: None,
    });
    assert!(!html.contains("<script>alert") && !html.contains("<b>"));
    for (_, text) in carrier::kicad_files(&d, &carrier::plan(&d)).files {
        assert!(!text.contains("system(\""));
    }
}

#[test]
fn screens_and_knobs_are_mirrored_onto_the_outside() {
    // The display is on the back of the board file, so left and right swap.
    let d = design("auto", &[("screen", "oled-1.3", None)]).unwrap();
    let l = case::layout(&d).unwrap();
    let pcb = l
        .envelopes
        .iter()
        .find(|e| e.owner == "screen" && e.what == "PCB")
        .unwrap();
    let glass = l
        .envelopes
        .iter()
        .find(|e| e.what.starts_with("UG-"))
        .unwrap();
    assert!(pcb.home == Home::Lid);
    assert!(glass.min[2] > pcb.min[2], "the glass faces the lid");
}

#[test]
fn boot_log_judge_catches_bad_runs() {
    let parts = vec!["screen".to_string()];
    let line = "{\"uptime_s\":2,\"screen\":{\"ok\":true}}\n";
    let good = format!(
        "MAKEY PART screen 0x3D ok\nMAKEY READY t missing=0\n{}",
        line.repeat(3)
    );
    assert!(make::judge_boot(&good, &parts).is_empty());
    for (bad, why) in [
        (good.replace(" ok\n", " MISSING\n"), "did not start"),
        (good.replace("MAKEY READY", "MAKEY"), "never finished"),
        (format!("{good}{good}"), "restarted"),
        (format!("{good}Guru Meditation Error"), "crashed"),
        (good.replacen(line, "", 2), "stuck"),
        (String::new(), "never finished"),
    ] {
        let p = make::judge_boot(&bad, &parts).join("; ");
        assert!(p.contains(why), "{why}: {p}");
    }
}

#[test]
fn board_judge_catches_wrong_connections() {
    let d = design("auto", &[("go", "button", None), ("glow", "leds", Some(8))]).unwrap();
    let plan = carrier::plan(&d);
    let nets = carrier::expected_nets(&plan);
    let mut pads = serde_json::Map::new();
    for c in &plan.comps {
        for p in &c.pads {
            let k = format!("{}.{}", c.reference, p.number);
            pads.insert(
                k.clone(),
                json!({"net": nets.get(&k).cloned().unwrap_or_default(),
                "at": [c.at[0] + p.at[0], c.at[1] + p.at[1]]}),
            );
        }
    }
    let good = json!({"size": plan.size, "holes": plan.holes, "pads": pads});
    assert!(make::compare_board(&plan, &good).is_empty());
    let mut swapped = good.clone();
    swapped["pads"]["J1.1"]["net"] = json!("GND");
    assert_eq!(make::compare_board(&plan, &swapped).len(), 1);
    let mut moved = good.clone();
    moved["pads"]["J2.1"]["at"] = json!([0, 0]);
    assert_eq!(make::compare_board(&plan, &moved).len(), 1);
    let mut short = good;
    short["holes"] = json!([]);
    assert_eq!(make::compare_board(&plan, &short).len(), 4);
}

/// Writes sample carrier files for looking at by hand:
/// `MAKEY_DUMP=/some/folder cargo test --test build_flow dump -- --ignored`
#[test]
#[ignore = "writes files for manual inspection"]
fn dump_carrier() {
    let dir = std::path::PathBuf::from(std::env::var("MAKEY_DUMP").unwrap());
    let d = design(
        "auto",
        &[
            ("go", "button", None),
            ("glow", "leds", Some(8)),
            ("alarm", "buzzer", None),
            ("someone", "presence", None),
        ],
    )
    .unwrap();
    for (name, text) in carrier::kicad_files(&d, &carrier::plan(&d)).files {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
}

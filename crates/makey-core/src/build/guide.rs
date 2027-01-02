//! Shopping list, cable plan and the single-file build guide.
use super::carrier;
use super::case::{Home, Layout};
use super::design::Design;
use super::library::{Product, library};
use super::make::{Check, Status};
use super::render::{base64, envelope_triangles};
use crate::cad::Triangle;
use crate::temp::xml_escape as esc;
use serde::Serialize;
use serde_json::json;
use std::fmt::Write;

#[derive(Debug, Clone, Serialize)]
pub struct Cable {
    pub from: String,
    pub to: String,
    pub length_mm: u32,
}

/// Chains every STEMMA QT part, nearest first, and picks cable lengths that
/// still reach with the lid lying open beside the base.
pub fn cables(l: &Layout) -> Result<Vec<Cable>, String> {
    let mut free = l.sockets.clone();
    let mut here = "controller".to_string();
    let mut out = Vec::new();
    loop {
        let mut best: Option<(f64, usize, usize)> = None;
        for (i, a) in free.iter().enumerate().filter(|(_, s)| s.0 == here) {
            for (j, b) in free.iter().enumerate().filter(|(_, s)| s.0 != here) {
                let dist = (0..3)
                    .map(|k| (a.2[k] - b.2[k]).powi(2))
                    .sum::<f64>()
                    .sqrt();
                let need = dist + if a.1 == b.1 { 20.0 } else { 60.0 };
                if best.is_none_or(|x| need < x.0) {
                    best = Some((need, i, j));
                }
            }
        }
        let Some((need, i, j)) = best else { break };
        let sizes = match l.first_cable.filter(|_| out.is_empty()) {
            Some(only) => vec![only],
            None => vec![50, 100, 200],
        };
        let length = sizes
            .iter()
            .copied()
            .find(|c| f64::from(*c) >= need)
            .ok_or_else(|| {
                format!(
                    "the cable from {here} to {} needs {need:.0} mm; the longest is {} mm",
                    free[j].0,
                    sizes[sizes.len() - 1]
                )
            })?;
        let to = free[j].0.clone();
        out.push(Cable {
            from: here.clone(),
            to: to.clone(),
            length_mm: length,
        });
        // One socket of `to` is now used; `here` is finished.
        let used = free[j].2;
        let _ = i;
        free.retain(|s| s.0 != here && !(s.0 == to && s.2 == used));
        here = to;
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
pub struct Line {
    pub quantity: u32,
    pub item: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_usd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_stock: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Shopping {
    pub priced_on: String,
    pub items: Vec<Line>,
    /// Sum of the priced lines only.
    pub priced_total_usd: f64,
}

pub fn shopping(d: &Design, l: &Layout, cables: &[Cable]) -> Shopping {
    let lib = library();
    let mut wanted: Vec<(u32, Product)> = Vec::new();
    let mut add = |p: &Product, n: u32| match wanted.iter_mut().find(|w| w.1.pid == p.pid) {
        Some(w) => w.0 += n,
        None => wanted.push((n, p.clone())),
    };
    let copies = d.copies;
    if let Some(p) = &d.board.product {
        add(p, copies.div_ceil(d.board.per_product.unwrap_or(1)));
    }
    for p in &d.parts {
        if let Some(prod) = &p.part.product {
            add(
                prod,
                (p.count * copies).div_ceil(p.part.per_product.unwrap_or(1)),
            );
        }
    }
    let pi = d.board.is_pi();
    let mut extra = |key: &str, n: u32| {
        if let Some(p) = lib.extras.get(key) {
            add(p, n);
        }
    };
    for key in d
        .parts
        .iter()
        .flat_map(|p| &p.part.also)
        .chain(&d.board.also)
    {
        extra(key, copies);
    }
    if pi && d.carrier {
        let gap = d.board.hat_gap_mm;
        extra(&format!("header-{gap:.0}"), copies);
        // Sold in pairs.
        extra(&format!("standoff-{gap:.0}"), 2 * copies);
    }
    for c in cables {
        if let Some(p) = lib
            .extras
            .get(&format!("cable-{}", c.length_mm))
            .or_else(|| lib.extras.get("cable-pi"))
        {
            add(p, copies);
        }
    }
    let mut items: Vec<Line> = wanted
        .into_iter()
        .map(|(n, p)| Line {
            quantity: n,
            item: p.name,
            url: Some(p.url),
            price_usd: Some((p.price_usd * f64::from(n) * 100.0).round() / 100.0),
            in_stock: p.in_stock,
        })
        .collect();
    let priced_total_usd =
        (items.iter().filter_map(|i| i.price_usd).sum::<f64>() * 100.0).round() / 100.0;
    let mut plain = |n: usize, s: &str| {
        items.push(Line {
            quantity: n as u32 * copies,
            item: s.into(),
            url: None,
            price_usd: None,
            in_stock: None,
        });
    };
    plain(
        l.screws,
        "M2 x 6 mm self-tapping (thread-forming) screw, pan head",
    );
    for _ in d.parts.iter().filter(|p| p.part.driver == "seesaw_encoder") {
        plain(1, "push-on knob for a 6 mm shaft");
    }
    if !l.fences.is_empty() {
        plain(1, "2 cm of double-sided foam tape, about 1 mm thick");
    }
    if pi {
        plain(1, "the power supply made for this Raspberry Pi");
        plain(1, "microSD card, 16 GB or more");
    } else {
        plain(1, "USB-C data cable and a 5 V USB supply");
    }
    if pi && d.carrier {
        plain(
            1,
            "breadboard and female-to-male jumper wires, to test before ordering a board",
        );
        plain(
            4,
            "M2.5 x 6 mm machine screw, for the top of the stand-offs",
        );
    }
    if d.carrier {
        plain(
            1,
            "carrier PCB, made from build/carrier/carrier-gerbers.zip",
        );
        for c in &carrier::plan(d).comps {
            if pi && c.reference == "U1" {
                continue;
            }
            plain(1, &format!("{} {}", c.part_name(), c.reference_note()));
        }
        if !pi {
            plain(
                1,
                "male headers for the controller (usually supplied with it)",
            );
        }
    }
    if d.parts.iter().any(|p| p.part.wired.is_some()) {
        plain(1, "hook-up wire, 24 to 26 AWG, and solder");
        let strips = d
            .parts
            .iter()
            .filter(|p| p.part.driver == "neopixel")
            .count();
        if strips > 0 && !d.carrier {
            plain(strips, "1N4001 diode, for the 5V wire of the LEDs");
            plain(strips, "330 ohm resistor, 1/4 W, for their data wire");
        }
    }
    Shopping {
        priced_on: lib.catalog_date.clone(),
        items,
        priced_total_usd,
    }
}

fn mesh_json(tris: &[Triangle], color: [f64; 3], lift: f64) -> serde_json::Value {
    let mut bytes = Vec::with_capacity(tris.len() * 18);
    for t in tris {
        for p in t.v {
            for c in p {
                bytes.extend(((c * 50.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
            }
        }
    }
    json!({"data": base64(&bytes), "color": color, "lift": lift})
}

fn model_json(l: &Layout, base: &[Triangle], lid: &[Triangle]) -> String {
    let parts = |home: Home, pcb: bool| -> Vec<Triangle> {
        l.envelopes
            .iter()
            .filter(|e| e.home == home && (e.what == "PCB") == pcb)
            .flat_map(|e| envelope_triangles(e.min, e.max))
            .collect()
    };
    let (green, grey) = ([0.16, 0.42, 0.30], [0.72, 0.72, 0.75]);
    json!({"size": l.outer, "lift": l.base_h + 30.0, "parts": [
        mesh_json(base, [0.45, 0.58, 0.70], 0.0),
        mesh_json(lid, [0.88, 0.74, 0.46], 1.0),
        mesh_json(&parts(Home::Base, true), green, 0.0),
        mesh_json(&parts(Home::Base, false), grey, 0.0),
        mesh_json(&parts(Home::Lid, true), green, 0.55),
        mesh_json(&parts(Home::Lid, false), grey, 0.55),
    ]})
    .to_string()
}

fn cable_svg(cables: &[Cable]) -> String {
    let names: Vec<&str> = std::iter::once("controller")
        .chain(cables.iter().map(|c| c.to.as_str()))
        .collect();
    let per = 4;
    let rows = names.len().div_ceil(per);
    let mut s = format!(
        "<svg viewBox=\"0 0 780 {}\" role=\"img\" aria-label=\"Cable chain\">",
        rows * 84
    );
    let at = |i: usize| (10 + (i % per) * 195, 14 + (i / per) * 84);
    for (i, name) in names.iter().enumerate() {
        let (x, y) = at(i);
        if i > 0 {
            let (px, py) = at(i - 1);
            let mm = cables[i - 1].length_mm;
            if py == y {
                let _ = write!(
                    s,
                    "<path d=\"M{} {}H{x}\" stroke=\"currentColor\"/><text class=\"soft\" x=\"{}\" y=\"{}\">{mm} mm</text>",
                    px + 125,
                    y + 20,
                    px + 137,
                    y + 13
                );
            } else {
                let _ = write!(
                    s,
                    "<path d=\"M{} {}v24H{}v20\" stroke=\"currentColor\" fill=\"none\"/><text class=\"soft\" x=\"{}\" y=\"{}\">{mm} mm</text>",
                    px + 62,
                    py + 40,
                    x + 62,
                    x + 70,
                    py + 60
                );
            }
        }
        let _ = write!(
            s,
            "<rect class=\"box\" x=\"{x}\" y=\"{y}\" width=\"125\" height=\"40\" rx=\"4\"/><text x=\"{}\" y=\"{}\" text-anchor=\"middle\">{}</text>",
            x + 62,
            y + 25,
            esc(name)
        );
    }
    s + "</svg>"
}

/// "a", "a and b", "a, b and c"
fn and_list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => format!("the {one}"),
        [most @ .., last] => format!("the {} and {last}", most.join(", ")),
    }
}

pub struct GuideInput<'a> {
    pub design: &'a Design,
    pub layout: &'a Layout,
    pub cables: &'a [Cable],
    pub shopping: &'a Shopping,
    pub checks: &'a [Check],
    pub meshes: Option<(&'a [Triangle], &'a [Triangle])>,
    pub screens: &'a [(String, Vec<u8>)],
    pub carrier_picture: Option<&'a [u8]>,
    /// Shown when the browser cannot draw the 3D model.
    pub case_picture: &'a [u8],
    pub print_summary: Option<&'a str>,
}

/// Step 3 for an ESP32: load the firmware over USB.
fn load_esp(b: &mut String, d: &Design) {
    b.push_str("<p>Plug in USB, then load the firmware and watch it start:</p><pre>~/.local/share/makey/bin/pio run -d firmware -e board -t upload\n~/.local/share/makey/bin/pio device monitor -d firmware -e board</pre>");
    match d.board.mcu.as_str() {
        "ESP32-S3" => b.push_str("<p>The first time, this board has to be told to listen: hold BOOT, press and release RESET, then let go of BOOT. After that first upload, press RESET once.</p>"),
        "ESP32-C6" => b.push_str("<p>If the upload cannot connect, unplug the board, hold its B button while plugging it in again, and retry. Press its R button afterwards.</p>"),
        _ => {}
    }
    b.push_str(if d.parts.is_empty() {
        "<p>It should print <code>MAKEY READY</code>.</p>"
    } else {
        "<p>Each part should print <code>ok</code>. <code>MISSING</code> means a cable, address or power problem on that part. Unplug, fix it, and it is found again within seconds.</p>"
    });
    b.push_str("<p>If you missed those lines, type <code>status</code> and press Enter.</p>");
    if d.parts.iter().any(|p| p.part.driver == "ds3231") {
        b.push_str("<p>Set the clock the same way, with your own date and time: <code>time 2027-01-31 18:30:00</code>.</p>");
    }
    if d.copies > 1 {
        let _ = write!(
            b,
            "<p>Load the same program onto every board. Then give each its number: in the monitor, type <code>unit 0</code> and press Enter, <code>unit 1</code> on the next, up to <code>unit {}</code>. Write the number on the case.</p>",
            d.copies - 1
        );
    }
}

/// Step 3 for a Raspberry Pi: copy the program over and install it.
fn load_pi(b: &mut String, d: &Design) {
    b.push_str("<p>Write 64-bit Raspberry Pi OS (Trixie) to the memory card with Raspberry Pi Imager. In its settings choose a user name and password, your Wi-Fi, and turn on SSH.");
    if d.board.id == "pi-zero-2w" {
        b.push_str(" This Pi only knows 2.4 GHz Wi-Fi, so choose a network that has it.");
    }
    b.push_str(" Put the card in and connect the power supply.</p>");
    b.push_str("<p>Then, on your computer, in this project's folder. Use your own user name, and the Pi's name if you changed it:</p><pre>scp -r software pi@raspberrypi.local:\nssh pi@raspberrypi.local\nbash software/install.sh</pre>");
    let _ = write!(
        b,
        "<p>The installer turns on the pins, adds the libraries and starts the program with the Pi. If it asks for a restart, do that. See what the program says with:</p><pre>journalctl --user-unit makey-{} -f</pre>",
        esc(&d.slug)
    );
    b.push_str(if d.parts.is_empty() {
        "<p>It should print <code>MAKEY READY</code>.</p>"
    } else {
        "<p>Each part should print <code>ok</code>. <code>MISSING</code> means a cable, address or power problem on that part. Shut the Pi down with <code>sudo poweroff</code> and unplug it before you change a wire.</p>"
    });
    if d.copies > 1 {
        let _ = write!(
            b,
            "<p>Load the same program onto every Pi. Then give each its number: <code>bash software/install.sh --unit 0</code>, then 1 on the next, up to {}. Write the number on the case.</p>",
            d.copies - 1
        );
    }
}

pub fn html(g: &GuideInput) -> String {
    let d = g.design;
    let pi = d.board.is_pi();
    let mut b = String::new();
    let _ = write!(
        b,
        "<h1>{}</h1><p class=\"idea\">{}</p>",
        esc(&d.name),
        esc(&d.idea)
    );
    if let Some((base, lid)) = g.meshes {
        let _ = write!(
            b,
            "<canvas id=\"view\" aria-label=\"3D model, drag to turn\"></canvas><img id=\"still\" hidden alt=\"The case, opened\" src=\"data:image/png;base64,{}\"><label class=\"slide\">Closed<input id=\"open\" type=\"range\" value=\"70\" aria-label=\"Open the case\">Open</label><script type=\"application/json\" id=\"model\">{}</script>",
            base64(g.case_picture),
            model_json(g.layout, base, lid)
        );
    }

    b.push_str("<h2>What was checked</h2><div class=\"scroll\"><table>");
    for c in g.checks {
        let (class, word) = match c.status {
            Status::Pass => ("pass", "Passed"),
            Status::Fail => ("fail", "Failed"),
            Status::Skipped => ("skipped", "Not run"),
        };
        let _ = write!(
            b,
            "<tr><td class=\"{class}\">{word}</td><td>{}</td></tr>",
            esc(&c.summary)
        );
    }
    b.push_str("</table></div><p>These checks use computer models. Nobody has built this yet, so test the electronics on the table before closing the case.</p>");
    for n in &d.notes {
        let _ = write!(b, "<p class=\"note\">{}</p>", esc(n));
    }

    b.push_str("<h2>1. Get the parts</h2><div class=\"scroll\"><table><tr><th>Item</th><th class=\"n\">Qty</th><th class=\"n\">Total</th></tr>");
    for i in &g.shopping.items {
        let name = match &i.url {
            Some(u) => format!("<a href=\"{}\">{}</a>", esc(u), esc(&i.item)),
            None => esc(&i.item),
        };
        let stock = match (i.in_stock, &i.url) {
            (Some(false), _) => " <span class=\"fail\">out of stock</span>",
            (None, Some(_)) => " (check stock)",
            _ => "",
        };
        let price = i.price_usd.map_or(String::new(), |p| format!("${p:.2}"));
        let _ = write!(
            b,
            "<tr><td>{name}{stock}</td><td class=\"n\">{}</td><td class=\"n\">{price}</td></tr>",
            i.quantity
        );
    }
    let _ = write!(
        b,
        "</table></div><p>Priced items come to ${:.2} before shipping. Prices and stock were read on {}.</p>",
        g.shopping.priced_total_usd,
        esc(&g.shopping.priced_on)
    );

    let o = g.layout.outer;
    let _ = write!(
        b,
        "<h2>2. Print the case</h2><p>The closed case is {:.0} x {:.0} x {:.0} mm. Print <code>build/case/base.stl</code> and <code>build/case/lid_print.stl</code> exactly as they load: no supports, 0.2 mm layers, 3 walls, 20% infill. PLA works indoors; use PETG near heat or sun.</p>",
        o[0], o[1], o[2]
    );
    if let Some(p) = g.print_summary {
        let _ = write!(b, "<p>{}</p>", esc(p));
    }
    if d.copies > 1 {
        let _ = write!(
            b,
            "<p>That is for one. Print {} of each, but try one first.</p>",
            d.copies
        );
    }

    b.push_str("<h2>3. Test on the table</h2>");
    let changes: Vec<String> = d
        .parts
        .iter()
        .filter_map(|p| Some(format!("{}: {}", p.id, p.address_change.as_ref()?)))
        .collect();
    if !changes.is_empty() {
        b.push_str("<p>Before connecting anything:</p><ul>");
        for c in &changes {
            let _ = write!(b, "<li>{}</li>", esc(c));
        }
        b.push_str("</ul>");
    }
    if !g.cables.is_empty() {
        let _ = write!(
            b,
            "<p>Join the parts with STEMMA QT cables. Either socket on a part works.</p><div class=\"scroll\">{}</div>",
            cable_svg(g.cables)
        );
        if pi {
            b.push_str("<p>The cable with four loose sockets pushes onto the 40-pin header. Pin 1 is the corner pin nearest the memory card, and the odd pins are the inner row. With the power off:</p><div class=\"scroll\"><table><tr><th>Wire</th><th>Header pin</th></tr><tr><td>red, 3.3 V</td><td>1</td></tr><tr><td>blue, SDA</td><td>3</td></tr><tr><td>yellow, SCL</td><td>5</td></tr><tr><td>black, ground</td><td>6</td></tr></table></div><p>Check red twice. On pin 2 it would put 5 V into 3.3 V parts.</p>");
        }
        if pi && d.carrier {
            b.push_str("<p>Once your own board is on the Pi, the same cable goes on the connector marked <code>cable parts</code> instead: red to 3V, black to GND, blue to SDA, yellow to SCL.</p>");
        }
    }
    let wired: Vec<_> = d.parts.iter().filter(|p| !p.wires.is_empty()).collect();
    if !wired.is_empty() {
        if d.carrier {
            b.push_str("<p><strong>Before paying for a board:</strong> join the parts on a breadboard and run the program. ");
            if pi {
                b.push_str("With the power off, run jumper wires from the header pin numbers in the table below. Count from pin 1, the corner pin nearest the memory card; the odd pins are the inner row. Check the 5V wires twice: 5 V on any other pin can destroy the Pi. ");
            }
            if wired.iter().any(|p| p.part.driver == "neopixel") {
                b.push_str("The LEDs need two small parts from the list here too: the diode in their 5V wire, with its band towards the LEDs, and the 330 ohm resistor in their SIG wire. ");
            }
            b.push_str("Ask someone who makes boards to look at <code>build/carrier/schematic.pdf</code> if you can, and order the smallest quantity.</p>");
        }
        b.push_str(if d.carrier && pi {
            "<p>Solder the board: the header goes underneath, everything else on top, lowest parts first. Trim the wire ends underneath short, so that they cannot touch the Pi or its cooler. Hold it on the Raspberry Pi with the four stand-offs. Wire these parts to the labelled connectors:</p>"
        } else if d.carrier {
            "<p>Solder the carrier board first, lowest parts first, then plug in the controller with its USB socket over the word USB. Wire these parts to the labelled connectors:</p>"
        } else if pi {
            "<p>Join these wires to the 40-pin header. Count from pin 1, the corner pin nearest the memory card; the odd pins are the inner row:</p>"
        } else {
            "<p>Solder these wires to the controller:</p>"
        });
        if let Some(png) = g.carrier_picture {
            let _ = write!(
                b,
                "<img class=\"board\" alt=\"The carrier board from above\" src=\"data:image/png;base64,{}\">",
                base64(png)
            );
        }
        b.push_str(
            "<div class=\"scroll\"><table><tr><th>Part</th><th>Wire</th><th>Goes to</th></tr>",
        );
        for p in &wired {
            for pin in p.part.wired.iter().flat_map(|w| &w.pins) {
                let w = &p.wires[pin];
                let to = if d.carrier && pi {
                    format!(
                        "connector {}, {pin} (header pin {}, {})",
                        carrier::board_label(&p.id),
                        w.pin,
                        w.net
                    )
                } else if d.carrier && pin != "SIG" {
                    format!("connector {}, {pin}", carrier::board_label(&p.id))
                } else if d.carrier {
                    format!(
                        "connector {}, {pin} (controller pin {})",
                        carrier::board_label(&p.id),
                        w.net
                    )
                } else if pi {
                    format!("header pin {} ({})", w.pin, w.net)
                } else {
                    format!("controller pin {}", w.net)
                };
                let _ = write!(
                    b,
                    "<tr><td>{}</td><td>{pin}</td><td>{}</td></tr>",
                    esc(&p.id),
                    esc(&to)
                );
            }
        }
        b.push_str("</table></div>");
        let mut pins: Vec<u32> = wired
            .iter()
            .flat_map(|p| p.wires.values().map(|w| w.pin))
            .collect();
        let all = pins.len();
        pins.sort_unstable();
        pins.dedup();
        if pi && pins.len() < all {
            b.push_str("<p>Where two wires go to the same header pin, join them first and run one wire to the pin.</p>");
        }
        if wired
            .iter()
            .any(|p| matches!(p.part.driver.as_str(), "button" | "buzzer"))
        {
            b.push_str("<p>Buttons and piezo buzzers work either way round.</p>");
        }
        if wired.iter().any(|p| p.part.driver == "neopixel") {
            b.push_str("<p>LED sticks have a start and an end. Solder SIG to the pad marked DIN, never DOUT. To add a second stick, join DOUT, 5V and GND of the first to DIN, 5V and GND of the next.</p>");
        }
        if wired.iter().any(|p| p.part.driver == "pir") {
            b.push_str("<p>The presence sensor's cable is usually red for 5V, yellow for SIG and black for GND. Makers differ, so read the letters on its circuit board and follow those.</p>");
        }
    }
    if d.parts.iter().any(|p| p.part.driver == "ds3231") {
        b.push_str("<p>Put the coin cell in the clock, flat side up. Without it the clock forgets the time whenever the power goes.</p>");
    }
    if pi {
        load_pi(&mut b, d);
    } else {
        load_esp(&mut b, d);
    }
    if !g.screens.is_empty() {
        b.push_str(
            "<p>The screen in the test run, with made-up readings:</p><div class=\"screens\">",
        );
        for (name, png) in g.screens {
            let _ = write!(
                b,
                "<figure><img alt=\"Screen preview\" src=\"data:image/png;base64,{}\"><figcaption>{}</figcaption></figure>",
                base64(png),
                esc(&name.replace(['-', '_'], " "))
            );
        }
        b.push_str("</div>");
    }

    b.push_str("<h2>4. Put it together</h2><ol>");
    let owners = |home: Home| {
        let mut v: Vec<&str> = Vec::new();
        for e in g.layout.envelopes.iter().filter(|e| e.home == home) {
            if !v.contains(&e.owner.as_str()) && !(d.carrier && e.owner == "controller") {
                v.push(&e.owner);
            }
        }
        v
    };
    if !g.layout.fences.is_empty() {
        b.push_str("<li>Unplug USB. Put the foam tape on the floor of the base between the four posts, stacked until it is just higher than them. Press the controller down inside its frame, with the USB socket facing its opening.</li>");
    }
    let screwed: Vec<&str> = owners(Home::Base)
        .into_iter()
        .filter(|o| g.layout.fences.is_empty() || *o != "controller")
        .collect();
    if pi {
        b.push_str("<li>Shut the Pi down with <code>sudo poweroff</code> and unplug it. Leave the memory card in: you cannot reach it once the case is closed.</li>");
        if d.board.also.iter().any(|a| a == "cooler") {
            b.push_str("<li>Fit the cooler to the Pi if you have not yet.</li>");
        }
        b.push_str(if d.carrier {
            "<li>Lower the Pi onto its four posts, sockets towards their openings. Screw a stand-off through each corner hole into the post below. Press your board straight down onto the 40 pins, count that none sticks out beside it, and fix it to the stand-offs with the M2.5 screws.</li>"
        } else {
            "<li>Lower the Pi onto its four posts, sockets towards their openings, and screw it down. Tighten gently; the screws cut their own thread.</li>"
        });
        let rest: Vec<&str> = screwed
            .iter()
            .copied()
            .filter(|o| !matches!(*o, "controller" | "carrier"))
            .collect();
        if !rest.is_empty() {
            let _ = write!(
                b,
                "<li>Screw {} to the other posts.</li>",
                esc(&and_list(&rest))
            );
        }
    } else if !screwed.is_empty() {
        let _ = write!(
            b,
            "<li>Unplug USB. Screw {} to the posts in the base, with the USB socket facing its opening. Tighten gently; the screws cut their own thread.{}</li>",
            esc(&and_list(&screwed)),
            if d.carrier {
                " One carrier screw sits under the controller: lift the controller off, fit the screws, then plug it back in."
            } else {
                ""
            }
        );
    }
    let lid = owners(Home::Lid);
    if !lid.is_empty() {
        let _ = write!(
            b,
            "<li>Lay the lid face down and fit {}. Screens, sensors and knobs face the openings. Push-button parts hold themselves with their own nut.</li>",
            esc(&and_list(&lid))
        );
    }
    if d.parts.iter().any(|p| p.part.mount == "external") {
        b.push_str("<li>Feed the wires of the outside parts through the side opening and tie a knot or cable tie inside as strain relief.</li>");
    }
    b.push_str(if g.cables.is_empty() {
        "<li>Connect the power and check that it still starts.</li><li>Close the lid and fit the four corner screws.</li></ol>"
    } else {
        "<li>Reconnect the cables with the lid beside the base, connect the power and check that everything still says <code>ok</code>.</li><li>Close the lid without pinching a cable and fit the four corner screws.</li></ol>"
    });

    if !d.how_to_use.is_empty() {
        b.push_str("<h2>Using it</h2><ul>");
        for line in &d.how_to_use {
            let _ = write!(b, "<li>{}</li>", esc(line));
        }
        b.push_str("</ul>");
    }
    let _ = write!(
        b,
        "<h2>5. Make it yours</h2><p>What it does lives in <code>{}</code>. Change that file, or ask an agent to, then run <code>makey make</code> again. It never overwrites that file.{}</p>",
        super::make::your_code(d),
        if pi {
            " Then copy the folder to the Pi and run the installer again, as in step 3."
        } else {
            ""
        }
    );
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title><style>{}</style></head><body><main>{b}</main>{}</body></html>\n",
        esc(&d.name),
        include_str!("../../templates/guide.css"),
        if g.meshes.is_some() {
            format!(
                "<script>{}</script>",
                include_str!("../../templates/guide.js")
            )
        } else {
            String::new()
        }
    )
}

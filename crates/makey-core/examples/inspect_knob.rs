//! Read-only inspection of a current, digest-matched Makey knob export.
//! No CAD executables, geometry changes or fit decisions.
use makey_core::{
    cad::{format_ascii_stl, parse_stl_bytes},
    reconstruct::{CapturePackage, build_cylindrical_knob_mesh},
    sandbox::ProjectSandbox,
    schema::{CheckStatus, EvidenceReport, SCHEMA_VERSION, sha256_bytes},
};
use serde::Serialize;
use std::{error::Error, fmt::Write, path::Path};

type Fallible<T> = Result<T, Box<dyn Error>>;
const CAPTURE: &str = "capture.json";
const TABLE: &str = "out/dimension_table.json";
const STL: &str = "out/part.stl";
const OVERLAY: &str = "out/overlay.svg";
const FEATURES: [(&str, &str); 4] = [
    ("outer_diameter_mm", "Outer diameter"),
    ("height_mm", "Height"),
    ("shaft_bore_diameter_mm", "Bore diameter"),
    ("shaft_bore_depth_mm", "Bore depth"),
];

#[derive(Debug, Clone, Serialize)]
struct BaselineComparison {
    baseline_bytes: usize,
    card_bytes: usize,
    baseline_fits_viewport: bool,
    card_fits_viewport: bool,
    baseline_uniform_scale: bool,
    card_uniform_scale: bool,
    baseline_shows_bore_depth: bool,
    card_shows_bore_depth: bool,
    baseline_has_digests: bool,
    card_has_digests: bool,
    card_aligned_count: usize,
    card_different_count: usize,
    card_byte_deterministic: bool,
}

fn main() -> Fallible<()> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next().ok_or("Supply a fixture directory")?;
    if first == "--compare" {
        let root = args
            .next()
            .ok_or("Supply a fixture directory after --compare")?;
        let summary = compare_dir(Path::new(&root))?;
        println!("{}", serde_json::to_string_pretty(&summary)?);
    } else {
        println!("{}", render(Path::new(&first))?);
    }
    Ok(())
}

fn read_bounded(sandbox: &ProjectSandbox, name: &str) -> Fallible<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(sandbox.resolve_existing(Path::new(name))?)?;
    if !file.metadata()?.is_file() {
        return Err("Expected a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(1_048_577).read_to_end(&mut bytes)?;
    if bytes.len() > 1_048_576 {
        return Err("Fixture exceeds 1 MiB per file".into());
    }
    Ok(bytes)
}

fn render(root: &Path) -> Fallible<String> {
    let sandbox = ProjectSandbox::new(root)?;
    let report = serde_json::from_slice(&read_bounded(&sandbox, "report.json")?)?;
    inspect(
        &report,
        &read_bounded(&sandbox, CAPTURE)?,
        &read_bounded(&sandbox, TABLE)?,
        &read_bounded(&sandbox, STL)?,
    )
}

fn compare_dir(root: &Path) -> Fallible<BaselineComparison> {
    let sandbox = ProjectSandbox::new(root)?;
    let report: EvidenceReport = serde_json::from_slice(&read_bounded(&sandbox, "report.json")?)?;
    let input = read_bounded(&sandbox, CAPTURE)?;
    let table = read_bounded(&sandbox, TABLE)?;
    let mesh = read_bounded(&sandbox, STL)?;
    let overlay_bytes = read_bounded(&sandbox, OVERLAY)?;
    if report.data["outputs"]["overlay_svg"] != OVERLAY
        || report.artifact_digests.get(OVERLAY) != Some(&sha256_bytes(&overlay_bytes))
    {
        return Err("Baseline overlay digest does not match report".into());
    }
    let overlay = String::from_utf8(overlay_bytes)?;
    compare_against_baseline(&report, &input, &table, &mesh, &overlay)
}

fn compare_against_baseline(
    report: &EvidenceReport,
    input: &[u8],
    table: &[u8],
    mesh: &[u8],
    overlay: &str,
) -> Fallible<BaselineComparison> {
    let card = inspect(report, input, table, mesh)?;
    let card_repeat = inspect(report, input, table, mesh)?;
    let hashes = [input, table, mesh].map(sha256_bytes);
    let (baseline_fits_viewport, baseline_uniform_scale) = analyze_baseline_svg(overlay)?;
    let (card_fits_viewport, card_uniform_scale) = analyze_card_svg(&card)?;
    let baseline_shows_bore_depth =
        overlay.contains("Bore depth") || overlay.contains("Depth=") || overlay.contains("depth=");
    let card_shows_bore_depth = card.contains("Bore depth") && card.contains("02   Axial section");
    let baseline_has_digests = hashes.iter().any(|h| overlay.contains(h));
    let card_has_digests = hashes.iter().all(|h| card.contains(h));
    Ok(BaselineComparison {
        baseline_bytes: overlay.len(),
        card_bytes: card.len(),
        baseline_fits_viewport,
        card_fits_viewport,
        baseline_uniform_scale,
        card_uniform_scale,
        baseline_shows_bore_depth,
        card_shows_bore_depth,
        baseline_has_digests,
        card_has_digests,
        card_aligned_count: card.matches("Aligned").count(),
        card_different_count: card.matches("Different").count(),
        card_byte_deterministic: card == card_repeat,
    })
}

fn xml_attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("{key}=\"");
    let idx = tag.find(&pat)?;
    let rest = &tag[idx + pat.len()..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn parse_viewbox(svg: &str) -> Fallible<[f64; 4]> {
    let vb = xml_attr(svg, "viewBox").ok_or("Missing SVG viewBox")?;
    let nums: Vec<f64> = vb
        .split_whitespace()
        .map(str::parse::<f64>)
        .collect::<Result<_, _>>()?;
    if nums.len() != 4 {
        return Err("Invalid SVG viewBox".into());
    }
    Ok([nums[0], nums[1], nums[2], nums[3]])
}

fn analyze_baseline_svg(svg: &str) -> Fallible<(bool, bool)> {
    let [vx, vy, vw, vh] = parse_viewbox(svg)?;
    let mut fits = true;
    let mut outer_circle_d = None;
    let mut side_rect_w = None;
    for tag in svg.split('<') {
        if tag.starts_with("circle ") {
            let cx: f64 = xml_attr(tag, "cx").ok_or("circle cx")?.parse()?;
            let cy: f64 = xml_attr(tag, "cy").ok_or("circle cy")?.parse()?;
            let r: f64 = xml_attr(tag, "r").ok_or("circle r")?.parse()?;
            if cx - r < vx || cx + r > vx + vw || cy - r < vy || cy + r > vy + vh {
                fits = false;
            }
            if outer_circle_d.is_none() {
                outer_circle_d = Some(2.0 * r);
            }
        } else if tag.starts_with("rect ") && xml_attr(tag, "x").is_some() {
            let x: f64 = xml_attr(tag, "x").ok_or("rect x")?.parse()?;
            let y: f64 = xml_attr(tag, "y").ok_or("rect y")?.parse()?;
            let w: f64 = xml_attr(tag, "width").ok_or("rect width")?.parse()?;
            let h: f64 = xml_attr(tag, "height").ok_or("rect height")?.parse()?;
            if x < vx || x + w > vx + vw || y < vy || y + h > vy + vh {
                fits = false;
            }
            side_rect_w = Some(w);
        }
    }
    let uniform = match (outer_circle_d, side_rect_w) {
        (Some(d), Some(w)) => (d - w).abs() <= 0.1,
        _ => false,
    };
    Ok((fits, uniform))
}

fn path_bounds(d: &str) -> Fallible<[f64; 4]> {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut cur_x = 0.0;
    let mut cur_y = 0.0;
    let bytes = d.as_bytes();
    let mut i = 0;
    let mut cmd = b' ';
    let next_num = |idx: &mut usize| -> Fallible<f64> {
        while *idx < bytes.len() && (bytes[*idx].is_ascii_whitespace() || bytes[*idx] == b',') {
            *idx += 1;
        }
        let start = *idx;
        if *idx < bytes.len() && matches!(bytes[*idx], b'+' | b'-') {
            *idx += 1;
        }
        while *idx < bytes.len() && (bytes[*idx].is_ascii_digit() || bytes[*idx] == b'.') {
            *idx += 1;
        }
        Ok(d[start..*idx].parse::<f64>()?)
    };
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i].is_ascii_alphabetic() {
            cmd = bytes[i];
            i += 1;
            if cmd == b'Z' || cmd == b'z' {
                continue;
            }
        }
        match cmd {
            b'M' | b'L' => {
                cur_x = next_num(&mut i)?;
                cur_y = next_num(&mut i)?;
            }
            b'H' => {
                cur_x = next_num(&mut i)?;
            }
            b'V' => {
                cur_y = next_num(&mut i)?;
            }
            other => return Err(format!("Unsupported SVG path command '{}'", other as char).into()),
        }
        min_x = min_x.min(cur_x);
        max_x = max_x.max(cur_x);
        min_y = min_y.min(cur_y);
        max_y = max_y.max(cur_y);
    }
    if !min_x.is_finite() {
        return Err("Empty SVG path".into());
    }
    Ok([min_x, min_y, max_x, max_y])
}

fn analyze_card_svg(svg: &str) -> Fallible<(bool, bool)> {
    let [vx, vy, vw, vh] = parse_viewbox(svg)?;
    let mut bottom_bounds = None;
    let mut section_bounds = None;
    for tag in svg.split('<') {
        if tag.starts_with("path ") {
            if xml_attr(tag, "fill-rule") == Some("evenodd") {
                let d = xml_attr(tag, "d").ok_or("bottom outline d")?;
                bottom_bounds = Some(path_bounds(d)?);
            } else if xml_attr(tag, "stroke").is_none() && xml_attr(tag, "fill-rule").is_none() {
                let d = xml_attr(tag, "d").ok_or("section d")?;
                section_bounds = Some(path_bounds(d)?);
            }
        }
    }
    let b = bottom_bounds.ok_or("Missing bottom outline path")?;
    let s = section_bounds.ok_or("Missing axial section path")?;
    let in_box = |r: [f64; 4], x0: f64, y0: f64, x1: f64, y1: f64| {
        r[0] >= x0 - 0.01
            && r[2] <= x1 + 0.01
            && r[1] >= y0 - 0.01
            && r[3] <= y1 + 0.01
            && r[0] >= vx
            && r[2] <= vx + vw
            && r[1] >= vy
            && r[3] <= vy + vh
    };
    let fits = in_box(b, 36.0, 104.0, 440.0, 364.0) && in_box(s, 440.0, 104.0, 844.0, 364.0);
    let bottom_w = b[2] - b[0];
    let section_w = s[2] - s[0];
    let uniform = (bottom_w - section_w).abs() <= 0.02;
    Ok((fits, uniform))
}

fn inspect(report: &EvidenceReport, input: &[u8], table: &[u8], mesh: &[u8]) -> Fallible<String> {
    let hashes = [input, table, mesh].map(sha256_bytes);
    if report.command != "reconstruct"
        || report.schema_version != SCHEMA_VERSION
        || report.status != CheckStatus::Pass
        || report.data["workflow"] != "replacement_part"
        || report.input_hashes.get(CAPTURE) != Some(&hashes[0])
        || report.artifact_digests.get(TABLE) != Some(&hashes[1])
        || report.artifact_digests.get(STL) != Some(&hashes[2])
        || report.data["outputs"]["stl"] != STL
        || report.data["outputs"]["dimension_table"] != TABLE
    {
        return Err("Need a passing reconstruction and matching input and artifact digests".into());
    }
    let capture: CapturePackage = serde_json::from_slice(input)?;
    let dims: serde_json::Value = serde_json::from_slice(table)?;
    let rows = dims["rows"].as_array().ok_or("Missing rows")?;
    if capture.workflow != "replacement_part"
        || dims["object_name"] != capture.object_name
        || dims["rows"] != report.data["dimension_table"]
    {
        return Err("Report and dimension table disagree".into());
    }
    let mut measured = [0.0; 4];
    let mut uncertainty = [0.0; 4];
    for (i, (key, _)) in FEATURES.iter().enumerate() {
        let mut matches = capture.measurements.iter().filter(|m| m.feature == *key);
        let m = matches.next().ok_or("Unobserved dimension")?;
        let value = m.measured_mm.ok_or("Unknown measurement")?;
        let unc = m.uncertainty_mm.ok_or("Unknown uncertainty")?;
        let mut found = rows.iter().filter(|r| r["feature"] == *key);
        let row = found.next().ok_or("Missing dimension")?;
        if matches.next().is_some()
            || found.next().is_some()
            || row["nominal_mm"] != value
            || row["uncertainty_mm"] != unc
            || !(0.001..=10000.0).contains(&value)
            || !(0.0..=10000.0).contains(&unc)
        {
            return Err("Ambiguous, inconsistent or unsupported dimension".into());
        }
        measured[i] = value;
        uncertainty[i] = unc;
    }
    let [od, h, b, d] = measured;
    // Only the generator's known 32-sided profile has the ring topology below.
    let expected = build_cylindrical_knob_mesh(od, h, b, d, 32);
    if format_ascii_stl(&capture.object_name, &expected).as_bytes() != mesh {
        return Err("STL does not match the measured knob generator".into());
    }
    let triangles = parse_stl_bytes(mesh)?;
    if triangles.len() != 256 {
        return Err("Unexpected topology".into());
    }
    // Each eight-facet sector begins with the top fan, followed by the wall,
    // rim and bore. Read rounded vertices from the emitted STL, not the input.
    let mut outer = Vec::new();
    let mut inner = Vec::new();
    for sector in triangles.as_chunks::<8>().0 {
        outer.push(sector[1].v[0]);
        inner.push(sector[5].v[1]);
    }
    let diameter = outer[0][0] - outer[16][0];
    let height = triangles[0].v[0][2];
    let bore = inner[0][0] - inner[16][0];
    let depth = inner[0][2];
    if !(0.0 < depth && depth < height && 0.0 < bore && bore < diameter) {
        return Err("Unresolved cross-section".into());
    }
    let scale = 248.0 / diameter.max(height);
    if scale * bore < 3.0 || scale * (height - depth).min(depth).min((diameter - bore) / 2.0) < 2.0
    {
        return Err("Features unresolved at card scale".into());
    }
    let mut outline = String::new();
    for ring in [outer, inner] {
        for (i, [x, y, _]) in ring.into_iter().enumerate() {
            write!(
                outline,
                "{} {:.3} {:.3} ",
                if i == 0 { "M" } else { "L" },
                220.0 + (x - diameter / 2.0) * scale,
                234.0 + (y - diameter / 2.0) * scale
            )?;
        }
        outline.push('Z');
    }
    let half = diameter * scale / 2.0;
    let cut = bore * scale / 2.0;
    let bottom = 234.0 + height * scale / 2.0;
    let top = 468.0 - bottom;
    let ceiling = bottom - depth * scale;
    let length = 10.0_f64.powf((110.0 / scale).log10().floor());
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 880 740" width="880" height="740" preserveAspectRatio="xMidYMid meet" font-family="sans-serif" fill="#183246" font-size="16" role="img" aria-labelledby="title desc">
<title id="title">Organizer knob | STL inspection</title>
<desc id="desc">Bottom outline and axial section in millimetres. Measured and emitted values listed below. Physical fit unknown.</desc>
<rect width="880" height="740" fill="#f8fafb"/>
<text x="36" y="42" font-size="24" font-weight="bold">Organizer knob / STL inspection</text>
<text x="844" y="40" text-anchor="end">Physical fit unknown</text>
<path d="M36 60H844 M440 78V368 M36 378H844" stroke="#acbec6"/>
<text x="220" y="88" text-anchor="middle">01   Bottom face</text>
<text x="660" y="88" text-anchor="middle">02   Axial section</text>
<g fill="#d2e8e8" stroke="#183246" stroke-width="1.5">
<path fill-rule="evenodd" d="{outline}"/>
<path d="M{left} {bottom}V{top}H{right}V{bottom}H{ir}V{ceiling}H{il}V{bottom}Z"/>
</g>
<path stroke="#306775" stroke-dasharray="7 5" d="M220 104V364 M660 104V364"/>
<path stroke="#183246" stroke-width="2" d="M36 392v10m0 -5h{bar}v-5m0 5v5"/>
<text x="162" y="403">{length:.3} mm   /   same scale in both views</text>
<text x="36" y="447" font-weight="bold">Feature (mm)</text><text x="252" y="447">Measured ± uncertainty</text><text x="554" y="447">STL (mm)</text><text x="704" y="447">Comparison</text>
"##,
        left = 660.0 - half,
        right = 660.0 + half,
        ir = 660.0 + cut,
        il = 660.0 - cut,
        bar = scale * length
    );
    for (i, actual) in [diameter, height, bore, depth].into_iter().enumerate() {
        let status = if format!("{actual:.4}") != format!("{:.4}", measured[i]) {
            "Different"
        } else {
            "Aligned"
        };
        writeln!(
            svg,
            r#"<g transform="translate(0 {})"><text x="36">{}</text><text x="252">{:.4} ± {:.4}</text><text x="554">{actual:.4}</text><text x="704">{status}</text></g>"#,
            475 + i * 27,
            FEATURES[i].1,
            measured[i],
            uncertainty[i]
        )?;
    }
    svg.push_str(r##"<path d="M36 576H844" stroke="#acbec6"/><text x="36" y="605">Compared at four decimal places. No photo registration or fit verification.</text>"##);
    for (i, hash) in hashes.iter().enumerate() {
        writeln!(
            svg,
            r#"<text x="36" y="{}" font-family="monospace" font-size="13">{} SHA-256  {hash}</text>"#,
            640 + 27 * i,
            ["Capture", "Table  ", "STL    "][i]
        )?;
    }
    svg.push_str("</svg>");
    Ok(svg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use makey_core::{reconstruct::run_reconstruct, temp::ScopedTempDir};
    use serde_json::{Value, json, to_vec};
    use std::fs;
    const SAMPLE: &[u8] =
        include_bytes!("../../../fixtures/reconstruct/desk-knob-valid/capture.json");
    const UNOBSERVABLE: &[u8] =
        include_bytes!("../../../fixtures/reconstruct/desk-knob-unobservable/capture.json");

    fn run_knob_case(values: [f64; 4]) -> Fallible<(ScopedTempDir, EvidenceReport)> {
        let dir = ScopedTempDir::new("inspect-knob-case")?;
        let root = dir.path();
        let mut capture: Value = serde_json::from_slice(SAMPLE)?;
        for (i, v) in values.iter().enumerate() {
            let m = &mut capture["measurements"][i];
            m["measured_mm"] = json!(v);
            m["held_out"] = json!(false);
            m["held_out_actual_mm"] = Value::Null;
        }
        capture["mating_part"] = Value::Null;
        fs::write(root.join(CAPTURE), to_vec(&capture)?)?;
        let report = run_reconstruct(
            &ProjectSandbox::new(root)?,
            Path::new(CAPTURE),
            Path::new("out"),
        )?;
        assert_eq!(report.status, CheckStatus::Pass, "{:?}", report.diagnostics);
        fs::write(root.join("report.json"), to_vec(&report)?)?;
        Ok((dir, report))
    }

    #[test]
    fn reconstruct_round_trip() -> Fallible<()> {
        let dir = ScopedTempDir::new("inspect-knob")?;
        let root = dir.path();
        fs::write(root.join(CAPTURE), SAMPLE)?;
        let report = run_reconstruct(
            &ProjectSandbox::new(root)?,
            Path::new(CAPTURE),
            Path::new("out"),
        )?;
        fs::write(root.join("report.json"), to_vec(&report)?)?;
        let svg = render(root)?;
        assert_eq!(svg.matches("Aligned").count(), 4);
        assert!(svg.contains("28.1000 ± 0.1000"));
        assert!(svg.contains("Physical fit unknown"));
        assert_eq!(svg, render(root)?);

        let cmp = compare_dir(root)?;
        assert!(cmp.baseline_fits_viewport);
        assert!(cmp.card_fits_viewport);
        assert!(!cmp.baseline_uniform_scale);
        assert!(cmp.card_uniform_scale);
        assert!(!cmp.baseline_shows_bore_depth);
        assert!(cmp.card_shows_bore_depth);
        assert!(!cmp.baseline_has_digests);
        assert!(cmp.card_has_digests);
        assert_eq!(cmp.card_aligned_count, 4);
        assert_eq!(cmp.card_different_count, 0);
        assert!(cmp.card_byte_deterministic);

        for name in [CAPTURE, TABLE, STL] {
            let path = root.join(name);
            let bytes = fs::read(&path)?;
            assert!(svg.contains(&sha256_bytes(&bytes)));
            fs::write(&path, b"stale")?;
            assert!(render(root).is_err());
            assert!(compare_dir(root).is_err());
            fs::write(path, bytes)?;
        }
        // Stale overlay digest must also be rejected by compare_dir
        let overlay_path = root.join(OVERLAY);
        let overlay_bytes = fs::read(&overlay_path)?;
        fs::write(&overlay_path, b"stale overlay")?;
        assert!(compare_dir(root).is_err());
        fs::write(&overlay_path, overlay_bytes)?;

        fs::write(root.join(CAPTURE), vec![0; 1_048_577])?;
        assert!(render(root).is_err());
        Ok(())
    }

    #[test]
    fn compare_card_against_baseline_across_dimensions() -> Fallible<()> {
        let cases = [
            ("valid", [28.10, 18.05, 6.25, 10.20], true),
            ("small", [8.0, 6.0, 2.0, 3.0], true),
            ("large", [280.0, 180.0, 40.0, 100.0], false),
            ("asymmetric_tall", [12.0, 80.0, 4.0, 30.0], false),
            ("asymmetric_flat", [60.0, 12.0, 10.0, 6.0], false),
        ];
        for (label, dims, baseline_expected_fit) in cases {
            let (dir, _) = run_knob_case(dims)?;
            let cmp = compare_dir(dir.path())?;
            assert_eq!(
                cmp.baseline_fits_viewport, baseline_expected_fit,
                "{label}: baseline viewport fit mismatch"
            );
            assert!(
                !cmp.baseline_uniform_scale,
                "{label}: baseline top/side scale must disagree (3.0 vs 2.5 px/mm)"
            );
            assert!(
                !cmp.baseline_shows_bore_depth,
                "{label}: baseline omits bore depth"
            );
            assert!(
                !cmp.baseline_has_digests,
                "{label}: baseline omits SHA-256 digests"
            );
            assert!(
                cmp.card_fits_viewport,
                "{label}: card must fit viewport bounds"
            );
            assert!(
                cmp.card_uniform_scale,
                "{label}: card must keep uniform scale"
            );
            assert!(cmp.card_shows_bore_depth);
            assert!(cmp.card_has_digests);
            assert_eq!(cmp.card_aligned_count, 4, "{label}");
            assert_eq!(cmp.card_different_count, 0, "{label}");
            assert!(cmp.card_byte_deterministic, "{label}");
        }
        Ok(())
    }

    #[test]
    fn compare_planted_depth_mismatch_against_baseline() -> Fallible<()> {
        let (dir_ok, _) = run_knob_case([28.0, 18.0, 6.0, 10.0])?;
        let (dir_clamped, _) = run_knob_case([28.0, 18.0, 6.0, 20.0])?;

        let overlay_ok = fs::read_to_string(dir_ok.path().join(OVERLAY))?;
        let overlay_clamped = fs::read_to_string(dir_clamped.path().join(OVERLAY))?;
        // Baseline schematic ignores bore depth completely and is byte-identical.
        assert_eq!(overlay_ok, overlay_clamped);

        let card_ok = render(dir_ok.path())?;
        let card_clamped = render(dir_clamped.path())?;
        assert_ne!(card_ok, card_clamped);
        assert!(card_clamped.contains(">16.8000<"));

        let cmp = compare_dir(dir_clamped.path())?;
        assert!(cmp.card_fits_viewport);
        assert!(cmp.card_uniform_scale);
        assert!(cmp.card_has_digests);
        assert!(cmp.card_byte_deterministic);
        assert_eq!(cmp.card_aligned_count, 3);
        assert_eq!(cmp.card_different_count, 1);
        Ok(())
    }

    #[test]
    fn reject_unobservable_negative_control() -> Fallible<()> {
        let dir = ScopedTempDir::new("inspect-knob-unobs")?;
        let root = dir.path();
        fs::write(root.join(CAPTURE), UNOBSERVABLE)?;
        let report = run_reconstruct(
            &ProjectSandbox::new(root)?,
            Path::new(CAPTURE),
            Path::new("out"),
        )?;
        assert_eq!(report.status, CheckStatus::Blocked);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.code == "RECON_UNOBSERVABLE_DIMENSION")
        );
        assert!(!root.join(STL).exists());
        assert!(!root.join(OVERLAY).exists());
        fs::write(root.join("report.json"), to_vec(&report)?)?;
        assert!(render(root).is_err());
        assert!(compare_dir(root).is_err());
        Ok(())
    }

    fn trial(
        values: [f64; 4],
        edit: impl FnOnce(&mut Value, &mut Value, &mut Vec<u8>, &mut EvidenceReport),
    ) -> Fallible<String> {
        let mut capture: Value = serde_json::from_slice(SAMPLE)?;
        let mut rows = vec![];
        for (i, v) in values.iter().enumerate() {
            let m = &mut capture["measurements"][i];
            m["measured_mm"] = json!(v);
            rows.push(
                json!({"feature":m["feature"],"nominal_mm":v,"uncertainty_mm":m["uncertainty_mm"]}),
            );
        }
        let mut table = json!({"object_name":capture["object_name"],"rows":rows});
        let [a, b, c, d] = values;
        let mut mesh = format_ascii_stl(
            capture["object_name"].as_str().unwrap(),
            &build_cylindrical_knob_mesh(a, b, c, d, 32),
        )
        .into_bytes();
        let mut report = EvidenceReport::new("reconstruct", ".", 1);
        report.status = CheckStatus::Pass;
        report.data = json!({"workflow":"replacement_part","outputs":{"stl":STL,"dimension_table":TABLE},"dimension_table":table["rows"]});
        edit(&mut capture, &mut table, &mut mesh, &mut report);
        let input = to_vec(&capture)?;
        let table = to_vec(&table)?;
        report
            .input_hashes
            .insert(CAPTURE.into(), sha256_bytes(&input));
        report
            .artifact_digests
            .insert(TABLE.into(), sha256_bytes(&table));
        report
            .artifact_digests
            .insert(STL.into(), sha256_bytes(&mesh));
        inspect(&report, &input, &table, &mesh)
    }

    #[test]
    fn auto_fit_and_clamped_depth() -> Fallible<()> {
        for dims in [
            [8., 6., 2., 3.],
            [280., 180., 40., 100.],
            [12., 80., 4., 30.],
        ] {
            let svg = trial(dims, |_, _, _, _| {})?;
            assert_eq!(svg.matches("Aligned").count(), 4);
            assert_eq!(svg.matches(" L ").count(), 62);
            assert!(!svg.contains("NaN"));
        }
        let svg = trial([28., 18., 6., 20.], |_, _, _, _| {})?;
        assert!(svg.contains(">16.8000<"));
        assert_eq!(svg.matches("Different").count(), 1);
        Ok(())
    }
    #[test]
    fn reject_ambiguous_or_unresolved_evidence() {
        let dims = [28., 18., 6., 10.];
        assert!(trial([500., 18., 1., 10.], |_, _, _, _| {}).is_err());
        assert!(trial([28., 0.5, 6., 10.], |_, _, _, _| {}).is_err());
        assert!(
            trial(dims, |c, _, _, _| c["measurements"][0]["uncertainty_mm"] =
                Value::Null)
            .is_err()
        );
        assert!(
            trial(dims, |c, _, _, _| {
                let m = &mut c["measurements"];
                let dup = m[0].clone();
                m.as_array_mut().unwrap().push(dup)
            })
            .is_err()
        );
        assert!(trial(dims, |_, _, m, _| m.push(32)).is_err());
        assert!(trial(dims, |_, t, _, _| t["rows"][0]["nominal_mm"] = json!(9.)).is_err());
        assert!(trial(dims, |_, _, _, r| r.status = CheckStatus::Fail).is_err());
    }
}

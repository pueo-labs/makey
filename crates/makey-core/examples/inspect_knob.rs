//! Read-only inspection of a current, digest-matched Makey knob export.
//! No CAD executables, geometry changes or fit decisions.
use makey_core::{
    cad::{format_ascii_stl, parse_stl_bytes},
    inspect_card::{
        CardDigest, CardDocument, CardKeyValue, CardTable, DEFAULT_OVERHANG_THRESHOLD_DEG,
        DimensionProvenance, MeshInspectionMetrics, PanelRect, compute_mesh_inspection_metrics,
        project_mesh_isometric, render_html_card, render_markdown_card, xml_escape,
    },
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
const ISO_PANEL: PanelRect = PanelRect {
    x: 860.0,
    y: 104.0,
    width: 344.0,
    height: 260.0,
};

#[derive(Debug, Clone, Copy, Default)]
struct RenderOptions {
    isometric: bool,
    show_diagnostics: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Svg,
    Json,
    Markdown,
    Html,
    Compare,
}

#[derive(Debug, Clone, Serialize)]
struct BaselineComparison {
    baseline_bytes: usize,
    card_bytes: usize,
    isometric_card_bytes: usize,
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
    isometric_visible_triangles: usize,
    isometric_fits_panel: bool,
    isometric_byte_deterministic: bool,
}

#[derive(Debug, Clone, Serialize)]
struct KnobFeatureSummary {
    feature: String,
    label: String,
    measured_mm: Option<f64>,
    uncertainty_mm: Option<f64>,
    stl_mm: Option<f64>,
    provenance: DimensionProvenance,
    status: String,
}

#[derive(Debug, Clone, Serialize)]
struct KnobTolerances {
    print_fdm_mm: f64,
    cnc_mm: f64,
}

#[derive(Debug, Clone, Serialize)]
struct KnobMatingSummary {
    mating_feature: String,
    shaft_diameter_mm: f64,
    shaft_depth_mm: f64,
    required_clearance_mm: f64,
    stl_diametral_clearance_mm: Option<f64>,
    stl_depth_margin_mm: Option<f64>,
    meets_required_diametral_clearance: Option<bool>,
    provenance: DimensionProvenance,
}

#[derive(Debug, Clone, Serialize)]
struct KnobCardSummary {
    object_name: String,
    report_status: CheckStatus,
    isometric_included: bool,
    svg_bytes: usize,
    uniform_scale_px_per_mm: Option<f64>,
    isometric_visible_triangles: Option<usize>,
    isometric_fits_panel: Option<bool>,
    radial_wall_mm: Option<f64>,
    top_cap_mm: Option<f64>,
    min_wall_mm: Option<f64>,
    tolerances_mm: KnobTolerances,
    mating_clearance: Option<KnobMatingSummary>,
    geometry: Option<MeshInspectionMetrics>,
    capture_sha256: String,
    table_sha256: Option<String>,
    stl_sha256: Option<String>,
    features: Vec<KnobFeatureSummary>,
    diagnostic_codes: Vec<String>,
    diagnostic_messages: Vec<String>,
    unknown_properties: Vec<String>,
}

fn main() -> Fallible<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return Err(
            "Usage: inspect_knob [--compare | --json | --markdown | --html] [--isometric] [--show-diagnostics] <dir>"
                .into(),
        );
    }
    let mut format: Option<OutputFormat> = None;
    let mut set_format = |next: OutputFormat| -> Fallible<()> {
        if format.is_some() {
            return Err(
                "Specify at most one output format (--compare, --json, --markdown, or --html)"
                    .into(),
            );
        }
        format = Some(next);
        Ok(())
    };
    let mut opts = RenderOptions::default();
    let mut root: Option<String> = None;
    for arg in args {
        match arg.as_str() {
            "--compare" => set_format(OutputFormat::Compare)?,
            "--json" => set_format(OutputFormat::Json)?,
            "--markdown" => set_format(OutputFormat::Markdown)?,
            "--html" => set_format(OutputFormat::Html)?,
            "--isometric" => opts.isometric = true,
            "--show-diagnostics" => opts.show_diagnostics = true,
            flag if flag.starts_with('-') => {
                return Err(format!("Unknown flag '{flag}'").into());
            }
            path => {
                if root.is_some() {
                    return Err("Supply only one fixture directory".into());
                }
                root = Some(path.to_string());
            }
        }
    }
    let root_str = root.ok_or("Supply a fixture directory")?;
    let root_path = Path::new(&root_str);
    match format.unwrap_or(OutputFormat::Svg) {
        OutputFormat::Compare => {
            let summary = compare_dir(root_path)?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        OutputFormat::Json => {
            let (_, summary) = render_with_summary(root_path, opts)?;
            println!("{}", serde_json::to_string_pretty(&summary)?);
        }
        OutputFormat::Markdown => {
            let (_, summary) = render_with_summary(root_path, opts)?;
            print!("{}", render_markdown_card(&build_knob_document(&summary)));
        }
        OutputFormat::Html => {
            let (svg, summary) = render_with_summary(root_path, opts)?;
            print!("{}", render_html_card(&build_knob_document(&summary), &svg));
        }
        OutputFormat::Svg => {
            let (svg, _) = render_with_summary(root_path, opts)?;
            println!("{svg}");
        }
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

#[cfg(test)]
fn render(root: &Path) -> Fallible<String> {
    Ok(render_with_summary(root, RenderOptions::default())?.0)
}

fn render_with_summary(root: &Path, opts: RenderOptions) -> Fallible<(String, KnobCardSummary)> {
    let sandbox = ProjectSandbox::new(root)?;
    let report: EvidenceReport = serde_json::from_slice(&read_bounded(&sandbox, "report.json")?)?;
    let input = read_bounded(&sandbox, CAPTURE)?;
    if opts.show_diagnostics && report.status != CheckStatus::Pass {
        return inspect_blocked_fallback(&report, &input);
    }
    inspect_with_options(
        &report,
        &input,
        &read_bounded(&sandbox, TABLE)?,
        &read_bounded(&sandbox, STL)?,
        opts,
    )
}

fn inspect_blocked_fallback(
    report: &EvidenceReport,
    input: &[u8],
) -> Fallible<(String, KnobCardSummary)> {
    let capture_sha = sha256_bytes(input);
    if report.command != "reconstruct"
        || report.schema_version != SCHEMA_VERSION
        || report.input_hashes.get(CAPTURE) != Some(&capture_sha)
    {
        return Err("Blocked diagnostic card requires matching capture SHA-256 and report".into());
    }
    let capture: CapturePackage = serde_json::from_slice(input)?;
    let mut features = Vec::new();
    for (key, label) in FEATURES {
        let found = capture.measurements.iter().find(|m| m.feature == key);
        let (measured_mm, uncertainty_mm, prov, status) = match found {
            Some(m) if m.measured_mm.is_some() && m.uncertainty_mm.is_some() => (
                m.measured_mm,
                m.uncertainty_mm,
                DimensionProvenance::Measured,
                "Observed (no STL)".to_string(),
            ),
            _ => (
                None,
                None,
                DimensionProvenance::Unknown,
                "Missing / Unobservable".to_string(),
            ),
        };
        features.push(KnobFeatureSummary {
            feature: key.to_string(),
            label: label.to_string(),
            measured_mm,
            uncertainty_mm,
            stl_mm: None,
            provenance: prov,
            status,
        });
    }
    let diag_codes: Vec<String> = report.diagnostics.iter().map(|d| d.code.clone()).collect();
    let status_label = format!("{:?}", report.status).to_uppercase();
    let safe_name = xml_escape(&capture.object_name);
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 880 620" width="880" height="620" preserveAspectRatio="xMidYMid meet" font-family="sans-serif" fill="#183246" font-size="15" role="img" aria-labelledby="title desc">
<title id="title">{safe_name} | Reconstruction {status_label}</title>
<desc id="desc">Diagnostic fallback card for a blocked or failed knob reconstruction. No geometry emitted. Physical fit unknown.</desc>
<rect width="880" height="620" fill="#fbf7f6"/>
<rect x="36" y="18" width="808" height="44" fill="#fdeceb" stroke="#b42318" stroke-width="2" stroke-dasharray="8 4"/>
<text x="52" y="46" font-size="18" font-weight="bold" fill="#8b1a10">NO GEOMETRY EMITTED / VERIFIER {status_label}</text>
<text x="828" y="46" text-anchor="end" font-size="14" font-weight="bold" fill="#8b1a10">Physical fit unknown</text>
<text x="36" y="92" font-size="20" font-weight="bold">{safe_name} / Diagnostic fallback</text>
<text x="36" y="122" font-weight="bold">Feature (mm)</text><text x="236" y="122" font-weight="bold">Measured ± uncertainty</text><text x="480" y="122" font-weight="bold">Provenance</text><text x="610" y="122" font-weight="bold">Status</text>
<path d="M36 132H844" stroke="#acbec6"/>
"##
    );
    for (i, row) in features.iter().enumerate() {
        let y = 160 + i * 28;
        let val_s = match (row.measured_mm, row.uncertainty_mm) {
            (Some(v), Some(u)) => format!("{v:.4} ± {u:.4}"),
            _ => "Unknown".to_string(),
        };
        writeln!(
            svg,
            r#"<g transform="translate(0 {y})"><text x="36">{}</text><text x="236">{val_s}</text><text x="480">{}</text><text x="610">{}</text></g>"#,
            xml_escape(&row.label),
            row.provenance.label(),
            xml_escape(&row.status)
        )?;
    }
    writeln!(
        svg,
        r##"<path d="M36 286H844" stroke="#acbec6"/><text x="36" y="314" font-weight="bold">Blocking verifier diagnostics ({})</text>"##,
        report.diagnostics.len()
    )?;
    for (i, diag) in report.diagnostics.iter().take(6).enumerate() {
        let y = 342 + i * 26;
        writeln!(
            svg,
            r##"<text x="36" y="{y}" fill="#8b1a10">[{}] {}</text>"##,
            xml_escape(&diag.code),
            xml_escape(&diag.message)
        )?;
    }
    writeln!(
        svg,
        r##"<path d="M36 520H844" stroke="#acbec6"/>
<text x="36" y="548">No CAD mesh invented for unobservable or failed inputs. Physical fit, material, and photo registration: Unknown.</text>
<text x="36" y="582" font-family="monospace" font-size="13">Capture SHA-256  {capture_sha}</text>
</svg>"##
    )?;
    let diag_messages: Vec<String> = report
        .diagnostics
        .iter()
        .map(|d| format!("[{}] {}", d.code, d.message))
        .collect();
    let mating_clearance = capture.mating_part.as_ref().map(|mp| KnobMatingSummary {
        mating_feature: mp.mating_feature.clone(),
        shaft_diameter_mm: mp.shaft_diameter_mm,
        shaft_depth_mm: mp.shaft_depth_mm,
        required_clearance_mm: mp.required_clearance_mm,
        stl_diametral_clearance_mm: None,
        stl_depth_margin_mm: None,
        meets_required_diametral_clearance: None,
        provenance: DimensionProvenance::Unknown,
    });
    let summary = KnobCardSummary {
        object_name: capture.object_name,
        report_status: report.status,
        isometric_included: false,
        svg_bytes: svg.len(),
        uniform_scale_px_per_mm: None,
        isometric_visible_triangles: None,
        isometric_fits_panel: None,
        radial_wall_mm: None,
        top_cap_mm: None,
        min_wall_mm: None,
        tolerances_mm: KnobTolerances {
            print_fdm_mm: capture.machine_profiles.print_fdm_mm,
            cnc_mm: capture.machine_profiles.cnc_mm,
        },
        mating_clearance,
        geometry: None,
        capture_sha256: capture_sha,
        table_sha256: None,
        stl_sha256: None,
        features,
        diagnostic_codes: diag_codes,
        diagnostic_messages: diag_messages,
        unknown_properties: vec![
            "physical_fit".into(),
            "material".into(),
            "mass".into(),
            "photo_registration".into(),
            "print_tolerance".into(),
        ],
    };
    Ok((svg, summary))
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
    let iso_opts = RenderOptions {
        isometric: true,
        show_diagnostics: false,
    };
    let (iso_card, iso_summary) = inspect_with_options(report, input, table, mesh, iso_opts)?;
    let (iso_repeat, _) = inspect_with_options(report, input, table, mesh, iso_opts)?;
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
        isometric_card_bytes: iso_card.len(),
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
        isometric_visible_triangles: iso_summary.isometric_visible_triangles.unwrap_or(0),
        isometric_fits_panel: iso_summary.isometric_fits_panel.unwrap_or(false),
        isometric_byte_deterministic: iso_card == iso_repeat,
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
    Ok(inspect_with_options(report, input, table, mesh, RenderOptions::default())?.0)
}

fn inspect_with_options(
    report: &EvidenceReport,
    input: &[u8],
    table: &[u8],
    mesh: &[u8],
    opts: RenderOptions,
) -> Fallible<(String, KnobCardSummary)> {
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
    let expected = build_cylindrical_knob_mesh(od, h, b, d, 32);
    if format_ascii_stl(&capture.object_name, &expected).as_bytes() != mesh {
        return Err("STL does not match the measured knob generator".into());
    }
    let triangles = parse_stl_bytes(mesh)?;
    if triangles.len() != 256 {
        return Err("Unexpected topology".into());
    }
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

    let geom = compute_mesh_inspection_metrics(&triangles, DEFAULT_OVERHANG_THRESHOLD_DEG)?;
    let radial_wall_mm = (diameter - bore) * 0.5;
    let top_cap_mm = height - depth;
    let min_wall_mm = radial_wall_mm.min(top_cap_mm);
    let mating_clearance = capture.mating_part.as_ref().map(|mp| {
        let diam_clr = bore - mp.shaft_diameter_mm;
        let depth_margin = depth - mp.shaft_depth_mm;
        KnobMatingSummary {
            mating_feature: mp.mating_feature.clone(),
            shaft_diameter_mm: mp.shaft_diameter_mm,
            shaft_depth_mm: mp.shaft_depth_mm,
            required_clearance_mm: mp.required_clearance_mm,
            stl_diametral_clearance_mm: Some(diam_clr),
            stl_depth_margin_mm: Some(depth_margin),
            meets_required_diametral_clearance: Some(diam_clr + 1e-6 >= mp.required_clearance_mm),
            provenance: DimensionProvenance::Inferred,
        }
    });

    let iso_proj = if opts.isometric {
        Some(project_mesh_isometric(&triangles, ISO_PANEL, 12.0)?)
    } else {
        None
    };

    let card_w = if opts.isometric { 1240 } else { 880 };
    let card_h = 804;
    let right_x = card_w - 36;
    let panel_dividers = if opts.isometric {
        format!("M36 60H{right_x} M440 78V368 M844 78V368 M36 378H{right_x}")
    } else {
        format!("M36 60H{right_x} M440 78V368 M36 378H{right_x}")
    };

    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {card_w} {card_h}" width="{card_w}" height="{card_h}" preserveAspectRatio="xMidYMid meet" font-family="sans-serif" fill="#183246" font-size="16" role="img" aria-labelledby="title desc">
<title id="title">Organizer knob | STL inspection</title>
<desc id="desc">Bottom outline and axial section in millimetres. Measured and emitted values listed below. Physical fit unknown.</desc>
<rect width="{card_w}" height="{card_h}" fill="#f8fafb"/>
<text x="36" y="42" font-size="24" font-weight="bold">Organizer knob / STL inspection</text>
<text x="{right_x}" y="40" text-anchor="end">Physical fit unknown</text>
<path d="{panel_dividers}" stroke="#acbec6"/>
<text x="220" y="88" text-anchor="middle">01   Bottom face</text>
<text x="660" y="88" text-anchor="middle">02   Axial section</text>
"##
    );
    if opts.isometric {
        svg.push_str(
            r#"<text x="1032" y="88" text-anchor="middle">03   Isometric preview (STL)</text>"#,
        );
        svg.push('\n');
    }
    write!(
        svg,
        r##"<g fill="#d2e8e8" stroke="#183246" stroke-width="1.5">
<path fill-rule="evenodd" d="{outline}"/>
<path d="M{left} {bottom}V{top}H{right}V{bottom}H{ir}V{ceiling}H{il}V{bottom}Z"/>
</g>
<path stroke="#306775" stroke-dasharray="7 5" d="M220 104V364 M660 104V364"/>
"##,
        left = 660.0 - half,
        right = 660.0 + half,
        ir = 660.0 + cut,
        il = 660.0 - cut,
    )?;
    if let Some(ref proj) = iso_proj {
        writeln!(svg, r#"<g id="view-isometric">"#)?;
        svg.push_str(&proj.svg_markup);
        svg.push_str("</g>\n");
        writeln!(
            svg,
            r##"<text x="1032" y="366" text-anchor="middle" font-size="12" fill="#466375">Actual STL mesh ({} visible tris, uncalibrated)</text>"##,
            proj.visible_triangles
        )?;
    }
    writeln!(
        svg,
        r##"<path stroke="#183246" stroke-width="2" d="M36 392v10m0 -5h{bar}v-5m0 5v5"/>
<text x="162" y="403">{length:.3} mm   /   same scale in both orthographic views</text>
<text x="36" y="447" font-weight="bold">Feature (mm)</text><text x="220" y="447">Measured ± uncertainty</text><text x="456" y="447">STL (mm)</text><text x="582" y="447">Provenance</text><text x="720" y="447">Comparison</text>"##,
        bar = scale * length
    )?;

    let mut feature_summaries = Vec::new();
    for (i, actual) in [diameter, height, bore, depth].into_iter().enumerate() {
        let differs = format!("{actual:.4}") != format!("{:.4}", measured[i]);
        let status = if differs { "Different" } else { "Aligned" };
        let prov = if differs {
            DimensionProvenance::Inferred
        } else {
            DimensionProvenance::Measured
        };
        let prov_label = if differs {
            "Inferred (clamped)"
        } else {
            "Measured"
        };
        writeln!(
            svg,
            r#"<g transform="translate(0 {})"><text x="36">{}</text><text x="220">{:.4} ± {:.4}</text><text x="456">{actual:.4}</text><text x="582">{prov_label}</text><text x="720">{status}</text></g>"#,
            475 + i * 27,
            FEATURES[i].1,
            measured[i],
            uncertainty[i]
        )?;
        feature_summaries.push(KnobFeatureSummary {
            feature: FEATURES[i].0.to_string(),
            label: FEATURES[i].1.to_string(),
            measured_mm: Some(measured[i]),
            uncertainty_mm: Some(uncertainty[i]),
            stl_mm: Some(actual),
            provenance: prov,
            status: status.to_string(),
        });
    }
    writeln!(
        svg,
        r##"<path d="M36 576H{right_x}" stroke="#acbec6"/>
<text x="36" y="601" font-size="13" fill="#466375">STL bbox {bx:.2} x {by:.2} x {bz:.2} mm | Vol {vol:.1} mm3 ({vol_cm3:.2} cm3) | Area {area:.1} mm2 | Wall rad {rad:.2} / cap {cap:.2} mm</text>
<text x="36" y="623" font-size="13" fill="#466375">Overhang &gt;45 deg (+Z): {ov_n} tris ({ov_a:.1} mm2, max {ov_max:.1} deg) | Tol: FDM {fdm:.2} / CNC {cnc:.2} mm | Mass: Unknown</text>
<text x="36" y="655">Compared at four decimal places. Unknown: physical fit, material, photo registration, print tolerance.</text>"##,
        bx = geom.bbox_size_mm[0],
        by = geom.bbox_size_mm[1],
        bz = geom.bbox_size_mm[2],
        vol = geom.signed_volume_mm3,
        vol_cm3 = geom.signed_volume_cm3,
        area = geom.surface_area_mm2,
        rad = radial_wall_mm,
        cap = top_cap_mm,
        ov_n = geom.overhang.overhang_triangle_count,
        ov_a = geom.overhang.overhang_area_mm2,
        ov_max = geom.overhang.max_overhang_angle_deg,
        fdm = capture.machine_profiles.print_fdm_mm,
        cnc = capture.machine_profiles.cnc_mm,
    )?;
    for (i, hash) in hashes.iter().enumerate() {
        writeln!(
            svg,
            r#"<text x="36" y="{}" font-family="monospace" font-size="13">{} SHA-256  {hash}</text>"#,
            692 + 27 * i,
            ["Capture", "Table  ", "STL    "][i]
        )?;
    }
    svg.push_str("</svg>");

    let iso_fits = iso_proj
        .as_ref()
        .map(|p| ISO_PANEL.contains_bounds(p.bounds, 0.05));
    let diag_messages: Vec<String> = report
        .diagnostics
        .iter()
        .map(|d| format!("[{}] {}", d.code, d.message))
        .collect();
    let summary = KnobCardSummary {
        object_name: capture.object_name,
        report_status: report.status,
        isometric_included: opts.isometric,
        svg_bytes: svg.len(),
        uniform_scale_px_per_mm: Some(scale),
        isometric_visible_triangles: iso_proj.as_ref().map(|p| p.visible_triangles),
        isometric_fits_panel: iso_fits,
        radial_wall_mm: Some(radial_wall_mm),
        top_cap_mm: Some(top_cap_mm),
        min_wall_mm: Some(min_wall_mm),
        tolerances_mm: KnobTolerances {
            print_fdm_mm: capture.machine_profiles.print_fdm_mm,
            cnc_mm: capture.machine_profiles.cnc_mm,
        },
        mating_clearance,
        geometry: Some(geom),
        capture_sha256: hashes[0].clone(),
        table_sha256: Some(hashes[1].clone()),
        stl_sha256: Some(hashes[2].clone()),
        features: feature_summaries,
        diagnostic_codes: report.diagnostics.iter().map(|d| d.code.clone()).collect(),
        diagnostic_messages: diag_messages,
        unknown_properties: vec![
            "physical_fit".into(),
            "material".into(),
            "mass".into(),
            "photo_registration".into(),
            "print_tolerance".into(),
        ],
    };
    Ok((svg, summary))
}

fn build_knob_document(summary: &KnobCardSummary) -> CardDocument {
    let is_failure = summary.report_status != CheckStatus::Pass;
    let status_banner = if is_failure {
        format!(
            "NO GEOMETRY EMITTED / VERIFIER {:?} | Physical fit unknown",
            summary.report_status
        )
    } else {
        "Verifier status: Pass | Physical fit unknown".to_string()
    };
    let subtitle = format!(
        "Object: {} | Orthographic uniform scale: {} | Isometric: {}",
        summary.object_name,
        summary
            .uniform_scale_px_per_mm
            .map(|s| format!("{s:.3} px/mm"))
            .unwrap_or_else(|| "none".to_string()),
        if summary.isometric_included {
            "included"
        } else {
            "omitted"
        }
    );

    let mut summary_items = Vec::new();
    if let Some(ref g) = summary.geometry {
        summary_items.push(CardKeyValue {
            label: "STL bounding box (X x Y x Z)".to_string(),
            value: format!(
                "{:.4} x {:.4} x {:.4} mm (min [{:.3}, {:.3}, {:.3}], max [{:.3}, {:.3}, {:.3}])",
                g.bbox_size_mm[0],
                g.bbox_size_mm[1],
                g.bbox_size_mm[2],
                g.bbox_min_mm[0],
                g.bbox_min_mm[1],
                g.bbox_min_mm[2],
                g.bbox_max_mm[0],
                g.bbox_max_mm[1],
                g.bbox_max_mm[2],
            ),
            provenance: DimensionProvenance::Measured,
        });
        summary_items.push(CardKeyValue {
            label: "Signed mesh volume".to_string(),
            value: format!(
                "{:.2} mm3 ({:.3} cm3), watertight={}",
                g.signed_volume_mm3, g.signed_volume_cm3, g.manifold_edges_ok
            ),
            provenance: DimensionProvenance::Inferred,
        });
        summary_items.push(CardKeyValue {
            label: "Mesh surface area".to_string(),
            value: format!("{:.2} mm2 ({} tris)", g.surface_area_mm2, g.triangle_count),
            provenance: DimensionProvenance::Inferred,
        });
        if let (Some(rad), Some(cap), Some(min_w)) = (
            summary.radial_wall_mm,
            summary.top_cap_mm,
            summary.min_wall_mm,
        ) {
            summary_items.push(CardKeyValue {
                label: "Wall & cap thickness (STL)".to_string(),
                value: format!("radial {rad:.4} mm, top cap {cap:.4} mm, min {min_w:.4} mm"),
                provenance: DimensionProvenance::Measured,
            });
        }
        summary_items.push(CardKeyValue {
            label: format!(
                "Overhang facets > {:.0} deg (+Z build axis)",
                g.overhang.threshold_deg
            ),
            value: format!(
                "{} tris, {:.2} mm2 ({:.1}% of area), max {:.1} deg",
                g.overhang.overhang_triangle_count,
                g.overhang.overhang_area_mm2,
                g.overhang.overhang_area_ratio * 100.0,
                g.overhang.max_overhang_angle_deg
            ),
            provenance: g.overhang.provenance,
        });
        summary_items.push(CardKeyValue {
            label: "Part mass".to_string(),
            value: format!("Unknown ({})", g.mass.note),
            provenance: g.mass.provenance,
        });
    } else {
        summary_items.push(CardKeyValue {
            label: "STL geometry".to_string(),
            value: "None emitted (blocked or failed reconstruction)".to_string(),
            provenance: DimensionProvenance::Unknown,
        });
        summary_items.push(CardKeyValue {
            label: "Part mass".to_string(),
            value: "Unknown (no emitted mesh or bound material density)".to_string(),
            provenance: DimensionProvenance::Unknown,
        });
    }
    summary_items.push(CardKeyValue {
        label: "Declared machine tolerances".to_string(),
        value: format!(
            "FDM +/-{:.2} mm, CNC +/-{:.2} mm",
            summary.tolerances_mm.print_fdm_mm, summary.tolerances_mm.cnc_mm
        ),
        provenance: DimensionProvenance::Measured,
    });
    if let Some(ref m) = summary.mating_clearance {
        let clr_str = match (
            m.stl_diametral_clearance_mm,
            m.stl_depth_margin_mm,
            m.meets_required_diametral_clearance,
        ) {
            (Some(dc), Some(dm), Some(ok)) => format!(
                "{} (shaft D={:.2} mm x {:.2} mm, req clearance {:.2} mm -> STL diametral {dc:.4} mm, depth margin {dm:.4} mm, meets_req={ok})",
                m.mating_feature, m.shaft_diameter_mm, m.shaft_depth_mm, m.required_clearance_mm
            ),
            _ => format!(
                "{} (shaft D={:.2} mm x {:.2} mm, req clearance {:.2} mm -> STL unknown)",
                m.mating_feature, m.shaft_diameter_mm, m.shaft_depth_mm, m.required_clearance_mm
            ),
        };
        summary_items.push(CardKeyValue {
            label: "Mating shaft clearance".to_string(),
            value: clr_str,
            provenance: m.provenance,
        });
    }

    let feature_rows: Vec<Vec<String>> = summary
        .features
        .iter()
        .map(|f| {
            let meas = match (f.measured_mm, f.uncertainty_mm) {
                (Some(v), Some(u)) => format!("{v:.4} +/- {u:.4}"),
                _ => "Unknown".to_string(),
            };
            let stl = f
                .stl_mm
                .map(|v| format!("{v:.4}"))
                .unwrap_or_else(|| "None".to_string());
            vec![
                f.label.clone(),
                meas,
                stl,
                f.provenance.label().to_string(),
                f.status.clone(),
            ]
        })
        .collect();

    let mut digests = vec![CardDigest {
        label: "Capture".to_string(),
        path: CAPTURE.to_string(),
        sha256: summary.capture_sha256.clone(),
    }];
    if let Some(ref h) = summary.table_sha256 {
        digests.push(CardDigest {
            label: "Dimension table".to_string(),
            path: TABLE.to_string(),
            sha256: h.clone(),
        });
    }
    if let Some(ref h) = summary.stl_sha256 {
        digests.push(CardDigest {
            label: "STL mesh".to_string(),
            path: STL.to_string(),
            sha256: h.clone(),
        });
    }

    CardDocument {
        title: format!("{} - CAD Inspection Card", summary.object_name),
        subtitle,
        status_banner,
        is_failure,
        summary_items,
        tables: vec![CardTable {
            title: "Measured vs Emitted STL Dimensions (mm)".to_string(),
            headers: vec![
                "Feature".to_string(),
                "Measured +/- Uncertainty (mm)".to_string(),
                "STL (mm)".to_string(),
                "Provenance".to_string(),
                "Comparison".to_string(),
            ],
            rows: feature_rows,
        }],
        diagnostics: summary.diagnostic_messages.clone(),
        unknown_claims: vec![
            "Physical fit is unknown until test-printed and bench-checked.".to_string(),
            "Material, infill density, and printed part mass are unknown (not bound in CAD artifacts).".to_string(),
            "Photo camera registration is unknown (no calibrated extrinsics).".to_string(),
            "Actual printer tolerance, shrinkage, and overhang support behavior are unknown.".to_string(),
        ],
        digests,
    }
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
        assert!(svg.contains("Measured"));
        assert!(svg.contains("Unknown: physical fit"));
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
        assert!(cmp.isometric_card_bytes > cmp.card_bytes);
        assert!(cmp.isometric_visible_triangles > 30);
        assert!(cmp.isometric_fits_panel);
        assert!(cmp.isometric_byte_deterministic);

        for name in [CAPTURE, TABLE, STL] {
            let path = root.join(name);
            let bytes = fs::read(&path)?;
            assert!(svg.contains(&sha256_bytes(&bytes)));
            fs::write(&path, b"stale")?;
            assert!(render(root).is_err());
            assert!(compare_dir(root).is_err());
            fs::write(path, bytes)?;
        }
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
            assert!(!cmp.baseline_uniform_scale, "{label}");
            assert!(!cmp.baseline_shows_bore_depth, "{label}");
            assert!(!cmp.baseline_has_digests, "{label}");
            assert!(cmp.card_fits_viewport, "{label}");
            assert!(cmp.card_uniform_scale, "{label}");
            assert!(cmp.card_shows_bore_depth, "{label}");
            assert!(cmp.card_has_digests, "{label}");
            assert_eq!(cmp.card_aligned_count, 4, "{label}");
            assert_eq!(cmp.card_different_count, 0, "{label}");
            assert!(cmp.card_byte_deterministic, "{label}");
            assert!(cmp.isometric_fits_panel, "{label}");
            assert!(cmp.isometric_visible_triangles > 30, "{label}");
            assert!(cmp.isometric_byte_deterministic, "{label}");
        }
        Ok(())
    }

    #[test]
    fn compare_planted_depth_mismatch_against_baseline() -> Fallible<()> {
        let (dir_ok, _) = run_knob_case([28.0, 18.0, 6.0, 10.0])?;
        let (dir_clamped, _) = run_knob_case([28.0, 18.0, 6.0, 20.0])?;

        let overlay_ok = fs::read_to_string(dir_ok.path().join(OVERLAY))?;
        let overlay_clamped = fs::read_to_string(dir_clamped.path().join(OVERLAY))?;
        assert_eq!(overlay_ok, overlay_clamped);

        let card_ok = render(dir_ok.path())?;
        let (card_clamped, summary) =
            render_with_summary(dir_clamped.path(), RenderOptions::default())?;
        assert_ne!(card_ok, card_clamped);
        assert!(card_clamped.contains(">16.8000<"));
        assert!(card_clamped.contains("Inferred (clamped)"));
        assert_eq!(
            summary.features[3].provenance,
            DimensionProvenance::Inferred
        );
        assert_eq!(
            summary.features[0].provenance,
            DimensionProvenance::Measured
        );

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
    fn reject_unobservable_negative_control_and_render_diagnostic_fallback() -> Fallible<()> {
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

        // Default strict render and --compare refuse blocked reports.
        assert!(render(root).is_err());
        assert!(compare_dir(root).is_err());

        // Opt-in --show-diagnostics renders a clear blocked/unknown fallback card bound to capture SHA-256.
        let (fallback_svg, summary) = render_with_summary(
            root,
            RenderOptions {
                isometric: false,
                show_diagnostics: true,
            },
        )?;
        assert!(fallback_svg.contains("NO GEOMETRY EMITTED / VERIFIER BLOCKED"));
        assert!(fallback_svg.contains("RECON_UNOBSERVABLE_DIMENSION"));
        assert!(fallback_svg.contains("Missing / Unobservable"));
        assert!(fallback_svg.contains(&sha256_bytes(UNOBSERVABLE)));
        assert_eq!(summary.report_status, CheckStatus::Blocked);
        assert!(
            summary
                .features
                .iter()
                .any(|f| f.provenance == DimensionProvenance::Unknown)
        );

        // Even --show-diagnostics refuses a stale/tampered capture file.
        fs::write(root.join(CAPTURE), b"tampered")?;
        assert!(
            render_with_summary(
                root,
                RenderOptions {
                    isometric: false,
                    show_diagnostics: true,
                },
            )
            .is_err()
        );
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

    #[test]
    fn knob_geometry_metrics_and_markdown_html_exports() -> Fallible<()> {
        let dir = ScopedTempDir::new("inspect-knob-formats")?;
        let root = dir.path();
        fs::write(root.join(CAPTURE), SAMPLE)?;
        let report = run_reconstruct(
            &ProjectSandbox::new(root)?,
            Path::new(CAPTURE),
            Path::new("out"),
        )?;
        fs::write(root.join("report.json"), to_vec(&report)?)?;

        let opts = RenderOptions {
            isometric: true,
            show_diagnostics: false,
        };
        let (svg, summary) = render_with_summary(root, opts)?;
        let geom = summary.geometry.as_ref().expect("STL geometry metrics");
        assert!(geom.manifold_edges_ok);
        assert!(geom.signed_volume_mm3 > 10_000.0 && geom.signed_volume_mm3 < 12_000.0);
        assert!(geom.surface_area_mm2 > 2_500.0);
        assert!((geom.bbox_size_mm[2] - 18.05).abs() < 1e-3);
        // Flat bore ceiling faces straight down (-Z), giving a 90-degree overhang above build plate.
        assert_eq!(geom.overhang.overhang_triangle_count, 32);
        assert!((geom.overhang.max_overhang_angle_deg - 90.0).abs() < 0.05);
        assert_eq!(geom.mass.grams, None);
        assert_eq!(geom.mass.provenance, DimensionProvenance::Unknown);
        assert!((summary.radial_wall_mm.unwrap() - (28.10 - 6.25) * 0.5).abs() < 1e-3);
        assert!((summary.top_cap_mm.unwrap() - (18.05 - 10.20)).abs() < 1e-3);
        assert!((summary.tolerances_mm.print_fdm_mm - 0.25).abs() < 1e-6);
        assert!((summary.tolerances_mm.cnc_mm - 0.05).abs() < 1e-6);
        let mating = summary.mating_clearance.as_ref().expect("mating clearance");
        assert!((mating.stl_diametral_clearance_mm.unwrap() - 0.25).abs() < 1e-3);
        assert_eq!(mating.meets_required_diametral_clearance, Some(true));

        let doc = build_knob_document(&summary);
        let md = render_markdown_card(&doc);
        let html = render_html_card(&doc, &svg);
        assert_eq!(md, render_markdown_card(&doc));
        assert_eq!(html, render_html_card(&doc, &svg));
        assert!(md.contains("Verified Source Digests (SHA-256)"));
        assert!(md.contains(&summary.capture_sha256));
        assert!(md.contains(summary.stl_sha256.as_deref().unwrap()));
        assert!(md.contains("Part mass"));
        assert!(md.contains("Unknown"));
        assert!(html.contains("<!DOCTYPE html>"));
        assert!(html.contains("<svg "));
        assert!(!html.contains("<script"));
        assert!(!html.contains("https://"));
        assert!(!html.contains("src="));
        assert!(!html.contains("href="));
        assert!(html.contains(&summary.capture_sha256));

        // Blocked diagnostic fallback also renders cleanly in Markdown and HTML without inventing geometry.
        let unobs = ScopedTempDir::new("inspect-knob-unobs-fmt")?;
        fs::write(unobs.path().join(CAPTURE), UNOBSERVABLE)?;
        let blocked = run_reconstruct(
            &ProjectSandbox::new(unobs.path())?,
            Path::new(CAPTURE),
            Path::new("out"),
        )?;
        fs::write(unobs.path().join("report.json"), to_vec(&blocked)?)?;
        let (b_svg, b_sum) = render_with_summary(
            unobs.path(),
            RenderOptions {
                isometric: false,
                show_diagnostics: true,
            },
        )?;
        assert!(b_sum.geometry.is_none());
        let b_doc = build_knob_document(&b_sum);
        let b_md = render_markdown_card(&b_doc);
        let b_html = render_html_card(&b_doc, &b_svg);
        assert!(b_md.contains("RECON_UNOBSERVABLE_DIMENSION"));
        assert!(b_md.contains("None emitted"));
        assert!(b_html.contains("banner fail"));
        assert!(b_html.contains("RECON_UNOBSERVABLE_DIMENSION"));
        assert!(!b_html.contains("<script"));
        Ok(())
    }
}

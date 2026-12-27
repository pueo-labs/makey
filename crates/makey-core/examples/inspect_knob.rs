//! Read-only inspection of a current, digest-matched Makey knob export.
//! No CAD executables, geometry changes or fit decisions.
use makey_core::{
    cad::{format_ascii_stl, parse_stl_bytes},
    reconstruct::{CapturePackage, build_cylindrical_knob_mesh},
    sandbox::ProjectSandbox,
    schema::{CheckStatus, EvidenceReport, SCHEMA_VERSION, sha256_bytes},
};
use std::{error::Error, fmt::Write, path::Path};

type Fallible<T> = Result<T, Box<dyn Error>>;
const CAPTURE: &str = "capture.json";
const TABLE: &str = "out/dimension_table.json";
const STL: &str = "out/part.stl";
const FEATURES: [(&str, &str); 4] = [
    ("outer_diameter_mm", "Outer diameter"),
    ("height_mm", "Height"),
    ("shaft_bore_diameter_mm", "Bore diameter"),
    ("shaft_bore_depth_mm", "Bore depth"),
];

fn main() -> Fallible<()> {
    let root = std::env::args_os()
        .nth(1)
        .ok_or("Supply a fixture directory")?;
    println!("{}", render(Path::new(&root))?);
    Ok(())
}
fn render(root: &Path) -> Fallible<String> {
    let sandbox = ProjectSandbox::new(root)?;
    let read = |name: &str| -> Fallible<Vec<u8>> {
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
    };
    let report = serde_json::from_slice(&read("report.json")?)?;
    inspect(&report, &read(CAPTURE)?, &read(TABLE)?, &read(STL)?)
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
        assert_eq!(svg, render(root)?);
        for name in [CAPTURE, TABLE, STL] {
            let path = root.join(name);
            let bytes = fs::read(&path)?;
            assert!(svg.contains(&sha256_bytes(&bytes)));
            fs::write(&path, b"stale")?;
            assert!(render(root).is_err());
            fs::write(path, bytes)?;
        }
        fs::write(root.join(CAPTURE), vec![0; 1_048_577])?;
        assert!(render(root).is_err());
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

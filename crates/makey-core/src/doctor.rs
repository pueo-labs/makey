use crate::schema::{EvidenceReport, ToolStatus};
use std::collections::BTreeMap;
use std::process::Command;

struct ToolProbeSpec {
    id: &'static str,
    candidates: &'static [&'static str],
    version_args: &'static [&'static str],
    license: &'static str,
    notes: &'static str,
}

const TOOL_SPECS: &[ToolProbeSpec] = &[
    ToolProbeSpec {
        id: "kicad-cli",
        candidates: &["kicad-cli"],
        version_args: &["version"],
        license: "GPL-3.0+ (external binary)",
        notes: "Official KiCad headless ERC/DRC and fabrication export CLI",
    },
    ToolProbeSpec {
        id: "freecadcmd",
        candidates: &["FreeCADCmd", "freecadcmd"],
        version_args: &["--version"],
        license: "LGPL-2.0+ (external binary)",
        notes: "Headless FreeCAD B-rep script runner for STEP/3MF CAD",
    },
    ToolProbeSpec {
        id: "openscad",
        candidates: &["openscad"],
        version_args: &["--version"],
        license: "GPL-2.0 (external binary)",
        notes: "Declarative CSG parametric enclosure CLI",
    },
    ToolProbeSpec {
        id: "bambu-studio",
        candidates: &["bambu-studio", "BambuStudio"],
        version_args: &["--help"],
        license: "AGPL-3.0 (external binary — never bundle or link)",
        notes: "Local 3MF slicing preview CLI; offline estimation fallback used when absent",
    },
    ToolProbeSpec {
        id: "meshroom",
        candidates: &["meshroom_batch"],
        version_args: &["--help"],
        license: "MPL-2.0 (external binary)",
        notes: "AliceVision Meshroom photogrammetry CLI for reference mesh generation",
    },
];

/// Probes optional external EDA/CAD/slicer tools without installing anything or
/// making network requests.
pub fn probe_external_tools() -> BTreeMap<String, ToolStatus> {
    let mut map = BTreeMap::new();
    for spec in TOOL_SPECS {
        map.insert(spec.id.to_string(), probe_one(spec));
    }
    map
}

fn probe_one(spec: &ToolProbeSpec) -> ToolStatus {
    for bin in spec.candidates {
        if let Ok(output) = Command::new(bin).args(spec.version_args).output()
            && output.status.success()
        {
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let raw = if !stdout.is_empty() { stdout } else { stderr };
            let first_line = raw
                .lines()
                .next()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "installed (version string empty)".to_string());
            return ToolStatus {
                installed: true,
                version: Some(first_line),
                binary_path: Some((*bin).to_string()),
                license: spec.license.to_string(),
                notes: spec.notes.to_string(),
            };
        }
    }

    ToolStatus {
        installed: false,
        version: None,
        binary_path: None,
        license: spec.license.to_string(),
        notes: format!(
            "{} (not installed on host; built-in offline checks active)",
            spec.notes
        ),
    }
}

/// Runs `makey doctor`, returning an EvidenceReport describing detected tools.
pub fn run_doctor(project_root: &std::path::Path) -> EvidenceReport {
    let mut report = EvidenceReport::new("doctor", project_root.display().to_string(), 0);
    let tools = probe_external_tools();
    let missing_count = tools.values().filter(|t| !t.installed).count();
    report.tool_versions = tools.clone();
    report.assumptions.push(
        "Probed PATH only; Makey never auto-installs binaries or contacts package registries."
            .to_string(),
    );
    if missing_count > 0 {
        report.coverage_limits.push(format!(
            "{} optional external CAD/EDA/slicer tools are not installed; Makey runs built-in offline S-expression, mesh, bundle, and cost verifiers instead.",
            missing_count
        ));
    }
    report.data = serde_json::to_value(tools).unwrap_or(serde_json::Value::Null);
    report
}

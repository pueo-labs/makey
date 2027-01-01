use crate::schema::{EvidenceReport, ToolStatus};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

struct ToolProbeSpec {
    id: &'static str,
    candidates: &'static [&'static str],
    abs_candidates: &'static [&'static str],
    probe_abs_version: bool,
    version_args: &'static [&'static str],
    license: &'static str,
    notes: &'static str,
}

const TOOL_SPECS: &[ToolProbeSpec] = &[
    ToolProbeSpec {
        id: "kicad-cli",
        candidates: &["kicad-cli"],
        abs_candidates: &[
            r"C:\Program Files\KiCad\10.0\bin\kicad-cli.exe",
            r"C:\Program Files\KiCad\9.0\bin\kicad-cli.exe",
            r"C:\Program Files\KiCad\8.0\bin\kicad-cli.exe",
            "/Applications/KiCad/KiCad.app/Contents/MacOS/kicad-cli",
            "/usr/bin/kicad-cli",
        ],
        probe_abs_version: true,
        version_args: &["version"],
        license: "GPL-3.0+ (external binary)",
        notes: "Official KiCad headless ERC/DRC and fabrication export CLI",
    },
    ToolProbeSpec {
        id: "freecadcmd",
        candidates: &["FreeCADCmd", "freecadcmd"],
        abs_candidates: &[
            r"C:\Program Files\FreeCAD 1.0\bin\FreeCADCmd.exe",
            r"C:\Program Files\FreeCAD 0.21\bin\FreeCADCmd.exe",
            "/Applications/FreeCAD.app/Contents/Resources/bin/freecadcmd",
            "/usr/bin/freecadcmd",
            "/usr/bin/FreeCADCmd",
        ],
        probe_abs_version: true,
        version_args: &["--version"],
        license: "LGPL-2.0+ (external binary)",
        notes: "Headless FreeCAD B-rep script runner for STEP/3MF CAD",
    },
    ToolProbeSpec {
        id: "openscad",
        candidates: &["openscad"],
        abs_candidates: &[
            r"C:\Program Files\OpenSCAD\openscad.exe",
            "/Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD",
            "/usr/bin/openscad",
        ],
        probe_abs_version: true,
        version_args: &["--version"],
        license: "GPL-2.0 (external binary)",
        notes: "Declarative CSG parametric enclosure CLI",
    },
    ToolProbeSpec {
        id: "bambu-studio",
        candidates: &["bambu-studio", "BambuStudio"],
        abs_candidates: &[
            r"C:\Program Files\Bambu Studio\bambu-studio.exe",
            "/Applications/BambuStudio.app/Contents/MacOS/BambuStudio",
            "/usr/bin/bambu-studio",
        ],
        // On Windows/macOS, bambu-studio is a desktop GUI binary whose `--help` can spawn cleanly without stdout.
        probe_abs_version: false,
        version_args: &["--help"],
        license: "AGPL-3.0 (external binary, never bundle or link)",
        notes: "Local 3MF slicing preview CLI; offline estimation fallback used when absent",
    },
    ToolProbeSpec {
        id: "meshroom",
        candidates: &["meshroom_batch"],
        abs_candidates: &[
            r"C:\Program Files\Meshroom\meshroom_batch.exe",
            "/usr/bin/meshroom_batch",
        ],
        probe_abs_version: false,
        version_args: &["--help"],
        license: "MPL-2.0 (external binary)",
        notes: "AliceVision Meshroom photogrammetry CLI for reference mesh generation",
    },
];

/// Probes optional external EDA/CAD/slicer tools across PATH and standard
/// OS installation directories without installing anything or contacting networks.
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
            return ToolStatus {
                installed: true,
                version: Some(extract_version_line(&output.stdout, &output.stderr)),
                binary_path: Some((*bin).to_string()),
                license: spec.license.to_string(),
                notes: spec.notes.to_string(),
            };
        }
    }

    for abs in spec.abs_candidates {
        if Path::new(abs).is_file() {
            let version = if spec.probe_abs_version {
                if let Ok(output) = Command::new(abs).args(spec.version_args).output()
                    && output.status.success()
                {
                    extract_version_line(&output.stdout, &output.stderr)
                } else {
                    "installed (local binary)".to_string()
                }
            } else {
                "installed (desktop CLI binary)".to_string()
            };
            return ToolStatus {
                installed: true,
                version: Some(version),
                binary_path: Some((*abs).to_string()),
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

fn extract_version_line(stdout: &[u8], stderr: &[u8]) -> String {
    let stdout_s = String::from_utf8_lossy(stdout).trim().to_string();
    let stderr_s = String::from_utf8_lossy(stderr).trim().to_string();
    let raw = if !stdout_s.is_empty() {
        stdout_s
    } else {
        stderr_s
    };
    raw.lines()
        .next()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "installed (version string empty)".to_string())
}

/// Runs `makey doctor`, returning an EvidenceReport describing detected tools.
pub fn run_doctor(project_root: &std::path::Path) -> EvidenceReport {
    let mut report = EvidenceReport::new("doctor", project_root.display().to_string(), 0);
    let tools = probe_external_tools();
    let missing_count = tools.values().filter(|t| !t.installed).count();
    report.tool_versions = tools.clone();
    report.assumptions.push(
        "Probed PATH and standard install directories only; Makey never auto-installs binaries or contacts package registries."
            .to_string(),
    );
    if missing_count > 0 {
        report.coverage_limits.push(format!(
            "{} optional external CAD/EDA/slicer tools are not installed; Makey runs built-in offline S-expression, mesh, bundle, and cost verifiers instead.",
            missing_count
        ));
    }
    report.data = serde_json::to_value(tools).unwrap_or(serde_json::Value::Null);
    // The tools `makey make` runs, so a missing one is known before building.
    let mut missing = Vec::new();
    for (name, what) in crate::build::toolchain::TOOLS {
        match crate::build::toolchain::find(name) {
            Some(path) => report
                .assumptions
                .push(format!("makey make: {what} at {}", path.display())),
            None => missing.push(*what),
        }
    }
    if !missing.is_empty() {
        report.coverage_limits.push(format!(
            "`makey make` will skip checks that need: {}. Run scripts/setup-tools.sh to add them.",
            missing.join("; ")
        ));
    }
    report
}

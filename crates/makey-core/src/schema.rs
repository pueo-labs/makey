use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const SCHEMA_VERSION: &str = "1.0.0";
pub const MANIFEST_FILENAME: &str = "makey.project.json";

/// Safety boundary for Makey designs. Only low-voltage non-safety-critical
/// prototypes are accepted; mains, high-energy batteries, and hazardous
/// actuators are rejected during verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyClass {
    LowVoltageNonSafetyCritical,
    Mains,
    HighEnergyBattery,
    HazardousActuation,
    SafetyCritical,
}

/// Canonical project manifest stored at `<project_root>/makey.project.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub schema_version: String,
    pub project_id: String,
    pub name: String,
    pub description: String,
    pub revision: u64,
    pub units: String,
    pub safety_class: SafetyClass,
    pub selected_architecture: String,
    #[serde(default)]
    pub architectures: Vec<ArchitectureOption>,
    #[serde(default)]
    pub requirements: Vec<Requirement>,
    #[serde(default)]
    pub board_profile: Option<String>,
    #[serde(default)]
    pub parts: Vec<PartSpec>,
    pub power_budget: PowerBudget,
    #[serde(default)]
    pub net_intent: Vec<NetIntent>,
    pub mechanical: MechanicalSpec,
    pub firmware: FirmwareSpec,
    pub artifacts: ArtifactPaths,
    #[serde(default)]
    pub exports: Option<ExportRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchitectureOption {
    pub id: String,
    pub title: String,
    pub custom_pcb: bool,
    pub estimated_unit_cost_usd: f64,
    pub part_count: usize,
    pub assembly_complexity: String,
    pub turnaround_days_range: [u32; 2],
    pub justification: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Requirement {
    pub id: String,
    pub summary: String,
    pub verification_method: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartSpec {
    pub ref_des: String,
    pub mpn: String,
    pub manufacturer: String,
    pub datasheet_url: String,
    pub datasheet_revision: String,
    pub datasheet_date: String,
    pub voltage_rating_v: f64,
    pub max_current_ma: f64,
    pub footprint: String,
    pub quantity: u32,
    pub min_order_qty: u32,
    pub unit_cost_usd: f64,
    #[serde(default)]
    pub lcsc_part: Option<String>,
    #[serde(default)]
    pub distributor: Option<String>,
    #[serde(default)]
    pub availability_status: Option<String>,
    #[serde(default)]
    pub availability_checked_date: Option<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PowerBudget {
    pub supply_voltage_v: f64,
    pub max_supply_current_ma: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetIntent {
    pub net_name: String,
    pub endpoints: Vec<PinEndpoint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinEndpoint {
    pub ref_des: String,
    pub pin: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MechanicalSpec {
    pub board_bbox_mm: [f64; 3],
    pub enclosure_outer_mm: [f64; 3],
    pub wall_thickness_mm: f64,
    pub clearance_margin_mm: f64,
    #[serde(default)]
    pub connector_cutouts: Vec<ConnectorCutout>,
    #[serde(default)]
    pub button_openings: Vec<ButtonOpening>,
    #[serde(default)]
    pub mounting_bosses: Vec<MountingBoss>,
    #[serde(default)]
    pub antenna_keepout: Option<KeepoutZone>,
    pub print_tolerance_mm: f64,
    pub cnc_tolerance_mm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectorCutout {
    pub name: String,
    pub face: String,
    /// Board connector center relative to enclosure origin (X, Y, Z in mm).
    pub port_center_mm: [f64; 3],
    /// Actual cutout window center in enclosure wall (X, Y, Z in mm).
    pub cutout_center_mm: [f64; 3],
    /// Cutout opening [width_mm, height_mm].
    pub cutout_size_mm: [f64; 2],
    /// Minimum required opening [width_mm, height_mm] including cable plug boot.
    pub required_plug_clearance_mm: [f64; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ButtonOpening {
    pub name: String,
    pub center_mm: [f64; 2],
    pub diameter_mm: f64,
    pub target_switch_center_mm: [f64; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MountingBoss {
    pub name: String,
    pub center_mm: [f64; 2],
    pub bore_diameter_mm: f64,
    pub board_hole_mm: [f64; 2],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeepoutZone {
    pub name: String,
    /// Axis-aligned box in board coordinates: [min_x, min_y, max_x, max_y] in mm.
    pub bbox_xy_mm: [f64; 4],
    pub requires_no_copper: bool,
    pub minimum_wall_clearance_mm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FirmwareSpec {
    pub target_mcu: String,
    pub usb_interface: String,
    pub states: Vec<String>,
    pub protocol_doc: String,
    pub simulated_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ArtifactPaths {
    #[serde(default)]
    pub schematic: Option<String>,
    #[serde(default)]
    pub pcb: Option<String>,
    #[serde(default)]
    pub enclosure_scad: Option<String>,
    #[serde(default)]
    pub enclosure_freecad: Option<String>,
    #[serde(default)]
    pub enclosure_stl: Option<String>,
    #[serde(default)]
    pub enclosure_3mf: Option<String>,
    #[serde(default)]
    pub gerber_dir: Option<String>,
    #[serde(default)]
    pub bom_csv: Option<String>,
    #[serde(default)]
    pub cpl_csv: Option<String>,
    #[serde(default)]
    pub firmware_src: Option<String>,
    #[serde(default)]
    pub bundle_dir: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportRecord {
    pub source_revision: u64,
    pub exported_at: String,
    pub input_hashes: BTreeMap<String, String>,
    pub bundle_manifest_path: String,
}

/// Overall verification status emitted in every EvidenceReport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
    Blocked,
}

impl CheckStatus {
    pub fn is_ok(self) -> bool {
        matches!(self, Self::Pass | Self::Warn)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: String,
    pub design_object: String,
    pub message: String,
    pub evidence: String,
    pub remediation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolStatus {
    pub installed: bool,
    pub version: Option<String>,
    pub binary_path: Option<String>,
    pub license: String,
    pub notes: String,
}

/// Canonical machine-readable evidence report returned by CLI and MCP tools.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceReport {
    pub schema_version: String,
    pub command: String,
    pub project_root: String,
    pub project_revision: u64,
    pub input_hashes: BTreeMap<String, String>,
    pub tool_versions: BTreeMap<String, ToolStatus>,
    pub status: CheckStatus,
    pub diagnostics: Vec<Diagnostic>,
    pub assumptions: Vec<String>,
    pub coverage_limits: Vec<String>,
    pub artifact_digests: BTreeMap<String, String>,
    pub data: Value,
}

/// Warnings about what hand-written test fixtures cannot be used for.
/// Neither says that the checked structure is wrong.
const NOT_BUILDABLE_CODES: &[&str] = &["EDA_NOT_LOADABLE_IN_KICAD", "CAD_ENCLOSURE_CANNOT_OPEN"];

impl EvidenceReport {
    /// True when nothing is wrong with the structure that was checked. The
    /// benchmark grades this, because its fixtures were never buildable. Use
    /// `status` to decide whether a design is fit to make.
    pub fn structure_ok(&self) -> bool {
        self.status == CheckStatus::Pass
            || (self.status == CheckStatus::Warn
                && self
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity != Severity::Info)
                    .all(|d| NOT_BUILDABLE_CODES.contains(&d.code.as_str())))
    }

    pub fn new(command: impl Into<String>, project_root: impl Into<String>, revision: u64) -> Self {
        Self {
            schema_version: SCHEMA_VERSION.to_string(),
            command: command.into(),
            project_root: project_root.into(),
            project_revision: revision,
            input_hashes: BTreeMap::new(),
            tool_versions: BTreeMap::new(),
            status: CheckStatus::Pass,
            diagnostics: Vec::new(),
            assumptions: Vec::new(),
            coverage_limits: Vec::new(),
            artifact_digests: BTreeMap::new(),
            data: Value::Null,
        }
    }

    pub fn recompute_status(&mut self) {
        if self.status == CheckStatus::Blocked {
            return;
        }
        let has_error = self
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error);
        let has_warn = self
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Warn);
        self.status = if has_error {
            CheckStatus::Fail
        } else if has_warn {
            CheckStatus::Warn
        } else {
            CheckStatus::Pass
        };
    }

    pub fn push_diag(&mut self, diag: Diagnostic) {
        self.diagnostics.push(diag);
        self.recompute_status();
    }
}

/// Computes lowercase hex SHA-256 of arbitrary bytes.
pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

/// Computes lowercase hex SHA-256 of a file on disk.
pub fn sha256_file(path: &std::path::Path) -> crate::error::MakeyResult<String> {
    let bytes = std::fs::read(path)?;
    Ok(sha256_bytes(&bytes))
}

use crate::doctor::probe_external_tools;
use crate::error::MakeyResult;
use crate::sandbox::ProjectSandbox;
use crate::schema::{
    ArchitectureOption, ArtifactPaths, ConnectorCutout, EvidenceReport, FirmwareSpec, KeepoutZone,
    MANIFEST_FILENAME, MechanicalSpec, MountingBoss, NetIntent, PartSpec, PinEndpoint, PowerBudget,
    ProjectManifest, Requirement, SCHEMA_VERSION, SafetyClass, sha256_bytes,
};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectTemplate {
    FleetLanternBaseline,
    FleetLanternCarrier,
    Tier2DeskConsole,
}

/// Creates a canonical starter Makey project in `target_dir`.
pub fn init_project(
    target_dir: &Path,
    template: ProjectTemplate,
    name: &str,
) -> MakeyResult<EvidenceReport> {
    std::fs::create_dir_all(target_dir)?;
    let sandbox = ProjectSandbox::new(target_dir)?;
    let manifest = build_template_manifest(template, name);
    let manifest_path = sandbox.resolve(Path::new(MANIFEST_FILENAME))?;
    let bytes = serde_json::to_vec_pretty(&manifest)?;
    std::fs::write(&manifest_path, &bytes)?;

    let mut report = EvidenceReport::new("init", sandbox.root_display(), manifest.revision);
    report
        .artifact_digests
        .insert(MANIFEST_FILENAME.to_string(), sha256_bytes(&bytes));
    report.tool_versions = probe_external_tools();
    report.data = serde_json::json!({
        "template": match template {
            ProjectTemplate::FleetLanternBaseline => "fleet-lantern-baseline",
            ProjectTemplate::FleetLanternCarrier => "fleet-lantern-carrier",
            ProjectTemplate::Tier2DeskConsole => "tier2-desk-console",
        },
        "project_id": manifest.project_id,
    });
    Ok(report)
}

fn build_template_manifest(template: ProjectTemplate, name: &str) -> ProjectManifest {
    let project_id = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .chars()
        .take(64)
        .collect::<String>();
    let safe_id = if project_id.is_empty() {
        "makey-prototype".to_string()
    } else {
        project_id
    };

    if template == ProjectTemplate::Tier2DeskConsole {
        return ProjectManifest {
            schema_version: SCHEMA_VERSION.to_string(),
            project_id: safe_id,
            name: name.to_string(),
            description: "ESP32-S3-DevKitC-1 desk console with I2C OLED, EC11 encoder, 3 status LEDs, and two-piece enclosure.".to_string(),
            revision: 1,
            units: "mm".to_string(),
            safety_class: SafetyClass::LowVoltageNonSafetyCritical,
            selected_architecture: "custom_carrier_console".to_string(),
            architectures: vec![
                ArchitectureOption {
                    id: "breadboard_jumper_baseline".to_string(),
                    title: "Off-the-shelf ESP32-S3-DevKitC-1 + breadboard OLED/EC11".to_string(),
                    custom_pcb: false,
                    estimated_unit_cost_usd: 18.90,
                    part_count: 4,
                    assembly_complexity: "fragile_jumper_wiring".to_string(),
                    turnaround_days_range: [1, 2],
                    justification: "USB-OTG enumeration smoke test only; lacks mechanical torque support for rotary encoder.".to_string(),
                },
                ArchitectureOption {
                    id: "custom_carrier_console".to_string(),
                    title: "ESP32-S3-DevKitC-1 custom carrier PCB + panel-mounted OLED/EC11".to_string(),
                    custom_pcb: true,
                    estimated_unit_cost_usd: 31.20,
                    part_count: 11,
                    assembly_complexity: "mixed_tht_modules_plus_0805".to_string(),
                    turnaround_days_range: [7, 14],
                    justification: "Required for rigid EC11 encoder torque, fixed OLED viewing alignment, and true USB-OTG MIDI support.".to_string(),
                },
            ],
            requirements: vec![
                Requirement {
                    id: "T2-REQ-01".to_string(),
                    summary: "Select ESP32-S3-DevKitC-1 with native USB-OTG port (compatible with TinyUSB MIDI or serial).".to_string(),
                    verification_method: "board_profile_and_firmware_check".to_string(),
                },
            ],
            board_profile: Some("ESP32-S3-DevKitC-1".to_string()),
            parts: vec![
                PartSpec {
                    ref_des: "U1".to_string(),
                    mpn: "ESP32-S3-DevKitC-1-N8R2".to_string(),
                    manufacturer: "Espressif Systems".to_string(),
                    datasheet_url: "https://docs.espressif.com/projects/esp-idf/en/latest/esp32s3/hw-reference/esp32s3/user-guide-devkitc-1.html".to_string(),
                    datasheet_revision: "v1.1".to_string(),
                    datasheet_date: "2024-04-01".to_string(),
                    voltage_rating_v: 5.5,
                    max_current_ma: 320.0,
                    footprint: "Espressif:ESP32-S3-DevKitC-1".to_string(),
                    quantity: 1,
                    min_order_qty: 1,
                    unit_cost_usd: 11.20,
                    lcsc_part: None,
                    distributor: None,
                    availability_status: None,
                    availability_checked_date: None,
                    notes: "62.74 x 25.40 mm, WROOM-1, native USB-OTG".to_string(),
                },
            ],
            power_budget: PowerBudget {
                supply_voltage_v: 5.0,
                max_supply_current_ma: 500.0,
            },
            net_intent: Vec::new(),
            mechanical: MechanicalSpec {
                board_bbox_mm: [62.74, 25.4, 15.0],
                enclosure_outer_mm: [88.0, 54.0, 32.0],
                wall_thickness_mm: 2.4,
                clearance_margin_mm: 0.4,
                connector_cutouts: vec![
                    ConnectorCutout {
                        name: "USB_C_OTG".to_string(),
                        face: "front_x_min".to_string(),
                        port_center_mm: [2.4, 27.0, 12.0],
                        cutout_center_mm: [2.4, 27.0, 12.0],
                        cutout_size_mm: [12.0, 7.0],
                        required_plug_clearance_mm: [11.0, 6.2],
                    },
                ],
                button_openings: Vec::new(),
                mounting_bosses: vec![
                    MountingBoss {
                        name: "M25_FL".to_string(),
                        center_mm: [6.0, 6.0],
                        bore_diameter_mm: 2.7,
                        board_hole_mm: [6.0, 6.0],
                    },
                ],
                antenna_keepout: Some(KeepoutZone {
                    name: "S3_WROOM_ANTENNA".to_string(),
                    bbox_xy_mm: [55.0, 2.0, 66.0, 23.4],
                    requires_no_copper: true,
                    minimum_wall_clearance_mm: 1.5,
                }),
                print_tolerance_mm: 0.25,
                cnc_tolerance_mm: 0.05,
            },
            firmware: FirmwareSpec {
                target_mcu: "ESP32-S3".to_string(),
                usb_interface: "usb_otg_serial_and_optional_tinyusb_midi".to_string(),
                states: vec![
                    "boot".to_string(),
                    "idle_serial".to_string(),
                    "active_midi".to_string(),
                    "fault".to_string(),
                ],
                protocol_doc: "Simulated serial + optional TinyUSB MIDI over S3 USB-OTG.".to_string(),
                simulated_only: true,
            },
            artifacts: ArtifactPaths::default(),
            exports: None,
        };
    }

    let is_carrier = template == ProjectTemplate::FleetLanternCarrier;
    ProjectManifest {
        schema_version: SCHEMA_VERSION.to_string(),
        project_id: safe_id,
        name: name.to_string(),
        description: "USB-powered low-voltage desk status lantern using ESP32-C6-DevKitC-1 v1.2".to_string(),
        revision: 1,
        units: "mm".to_string(),
        safety_class: SafetyClass::LowVoltageNonSafetyCritical,
        selected_architecture: if is_carrier {
            "custom_carrier".to_string()
        } else {
            "no_pcb_baseline".to_string()
        },
        architectures: vec![
            ArchitectureOption {
                id: "no_pcb_baseline".to_string(),
                title: "Off-the-shelf ESP32-C6-DevKitC-1 + onboard GPIO8 RGB LED + 3D diffuser".to_string(),
                custom_pcb: false,
                estimated_unit_cost_usd: 9.85,
                part_count: 2,
                assembly_complexity: "zero_solder_snap_fit".to_string(),
                turnaround_days_range: [1, 2],
                justification: "Preferred baseline when onboard RGB LED and single USB-C cable satisfy visibility and mounting needs.".to_string(),
            },
            ArchitectureOption {
                id: "custom_carrier".to_string(),
                title: "ESP32-C6-DevKitC-1 carrier PCB with external WS2812B diffuser LED + tactile button".to_string(),
                custom_pcb: true,
                estimated_unit_cost_usd: 19.40,
                part_count: 6,
                assembly_complexity: "simple_through_hole_headers_plus_smd".to_string(),
                turnaround_days_range: [5, 10],
                justification: "Justified when an external top-facing status LED, dedicated tactile reset/ack button, and rigid mounting bosses are required.".to_string(),
            },
        ],
        requirements: vec![
            Requirement {
                id: "REQ-01".to_string(),
                summary: "Display aggregate CI/backup states (idle, busy, done, needs_attention) without prompts or personal activity telemetry.".to_string(),
                verification_method: "firmware_state_spec_review".to_string(),
            },
            Requirement {
                id: "REQ-02".to_string(),
                summary: "5V USB-C powered within <= 500 mA budget using pinned component ratings.".to_string(),
                verification_method: "eda_power_and_rating_check".to_string(),
            },
            Requirement {
                id: "REQ-03".to_string(),
                summary: "Watertight 3D-printable enclosure with unobstructed USB-C port and RF antenna keepout clearance.".to_string(),
                verification_method: "cad_mesh_and_clearance_check".to_string(),
            },
        ],
        board_profile: Some("ESP32-C6-DevKitC-1-v1.2".to_string()),
        parts: vec![
            PartSpec {
                ref_des: "U1".to_string(),
                mpn: "ESP32-C6-DevKitC-1-N8".to_string(),
                manufacturer: "Espressif Systems".to_string(),
                datasheet_url: "https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32c6/esp32-c6-devkitc-1/user_guide.html".to_string(),
                datasheet_revision: "v1.2".to_string(),
                datasheet_date: "2024-05-10".to_string(),
                voltage_rating_v: 5.5,
                max_current_ma: 280.0,
                footprint: "Espressif:ESP32-C6-DevKitC-1".to_string(),
                quantity: 1,
                min_order_qty: 1,
                unit_cost_usd: 8.50,
                lcsc_part: None,
                distributor: None,
                availability_status: None,
                availability_checked_date: None,
                notes: "51.80 x 25.40 mm PCB, WROOM-1 module, onboard RGB LED on GPIO8".to_string(),
            },
        ],
        power_budget: PowerBudget {
            supply_voltage_v: 5.0,
            max_supply_current_ma: 500.0,
        },
        net_intent: if is_carrier {
            vec![
                NetIntent {
                    net_name: "GND".to_string(),
                    endpoints: vec![
                        PinEndpoint { ref_des: "U1".to_string(), pin: "3".to_string() },
                        PinEndpoint { ref_des: "D1".to_string(), pin: "2".to_string() },
                    ],
                },
            ]
        } else {
            Vec::new()
        },
        mechanical: MechanicalSpec {
            board_bbox_mm: [51.8, 25.4, 13.0],
            enclosure_outer_mm: [62.0, 36.0, 26.0],
            wall_thickness_mm: 2.4,
            clearance_margin_mm: 0.4,
            connector_cutouts: vec![ConnectorCutout {
                name: "USB_C_UART".to_string(),
                face: "front_x_min".to_string(),
                port_center_mm: [2.4, 18.0, 10.0],
                cutout_center_mm: [2.4, 18.0, 10.0],
                cutout_size_mm: [12.0, 7.0],
                required_plug_clearance_mm: [11.0, 6.2],
            }],
            button_openings: Vec::new(),
            mounting_bosses: vec![
                MountingBoss {
                    name: "M2_LEFT".to_string(),
                    center_mm: [8.0, 8.0],
                    bore_diameter_mm: 2.2,
                    board_hole_mm: [8.0, 8.0],
                },
            ],
            antenna_keepout: Some(KeepoutZone {
                name: "WROOM_ANTENNA".to_string(),
                bbox_xy_mm: [45.0, 2.0, 56.0, 23.4],
                requires_no_copper: true,
                minimum_wall_clearance_mm: 1.5,
            }),
            print_tolerance_mm: 0.25,
            cnc_tolerance_mm: 0.05,
        },
        firmware: FirmwareSpec {
            target_mcu: "ESP32-C6".to_string(),
            usb_interface: "usb_serial_jtag".to_string(),
            states: vec![
                "idle".to_string(),
                "busy".to_string(),
                "done".to_string(),
                "needs_attention".to_string(),
            ],
            protocol_doc: "Synthetic aggregate status only; no user telemetry.".to_string(),
            simulated_only: true,
        },
        artifacts: ArtifactPaths::default(),
        exports: None,
    }
}

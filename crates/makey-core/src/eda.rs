use crate::catalog::lookup_board_profile;
use crate::error::MakeyResult;
use crate::sandbox::ProjectSandbox;
use crate::schema::{
    Diagnostic, EvidenceReport, ProjectManifest, SafetyClass, Severity, sha256_file,
};
use crate::sexpr::{SExpr, parse_sexpr_document};
use crate::temp::ScopedTempDir;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::process::Command;

const PAD_TRACE_SNAP_MM: f64 = 0.05;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchSymbol {
    pub reference: String,
    pub value: String,
    pub footprint: String,
    pub datasheet: String,
    pub mpn: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcbPad {
    pub ref_des: String,
    pub pad_num: String,
    pub pad_type: String,
    pub layers: Vec<String>,
    pub x: f64,
    pub y: f64,
    pub net_id: Option<i64>,
    pub net_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcbFootprint {
    pub ref_des: String,
    pub footprint_id: String,
    pub layer: String,
    pub at: (f64, f64, f64),
    pub pads: Vec<PcbPad>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcbSegment {
    pub start: (f64, f64),
    pub end: (f64, f64),
    pub layer: String,
    pub net_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcbVia {
    pub pos: (f64, f64),
    pub net_id: i64,
    pub layers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcbZone {
    pub net_id: i64,
    pub layer: String,
    pub polygon: Vec<(f64, f64)>,
}

#[derive(Debug, Clone)]
pub struct ParsedSchematic {
    pub symbols: BTreeMap<String, SchSymbol>,
    pub wire_count: usize,
    pub labels: BTreeSet<String>,
    pub erc_exclusions_count: usize,
}

#[derive(Debug, Clone)]
pub struct ParsedPcb {
    pub nets: BTreeMap<i64, String>,
    pub footprints: BTreeMap<String, PcbFootprint>,
    pub segments: Vec<PcbSegment>,
    pub vias: Vec<PcbVia>,
    pub zones: Vec<PcbZone>,
    pub drc_exclusions_count: usize,
}

pub fn parse_schematic(src: &str) -> MakeyResult<ParsedSchematic> {
    let docs = parse_sexpr_document(src)?;
    let root = &docs[0];
    let mut symbols = BTreeMap::new();
    let mut labels = BTreeSet::new();
    let mut wire_count = 0usize;
    let mut erc_exclusions_count = 0usize;

    for child in root.children() {
        match child.tag() {
            Some("symbol") => {
                // Top-level placed symbols inside kicad_sch (skip lib_symbols)
                if let Some(sym) = extract_sch_symbol(child)
                    && !sym.reference.starts_with('#')
                {
                    symbols.insert(sym.reference.clone(), sym);
                }
            }
            Some("wire") => wire_count += 1,
            Some("label") | Some("global_label") | Some("hierarchical_label") => {
                if let Some(name) = child.first_arg_str() {
                    labels.insert(name.to_string());
                }
            }
            Some("erc_exclusions") => {
                erc_exclusions_count += child.children().len().saturating_sub(1);
            }
            _ => {}
        }
    }

    Ok(ParsedSchematic {
        symbols,
        wire_count,
        labels,
        erc_exclusions_count,
    })
}

fn extract_sch_symbol(node: &SExpr) -> Option<SchSymbol> {
    let mut reference = None;
    let mut value = String::new();
    let mut footprint = String::new();
    let mut datasheet = String::new();
    let mut mpn = None;

    for prop in node.find_children("property") {
        let items = prop.children();
        if items.len() >= 3
            && let (Some(k), Some(v)) = (items[1].as_scalar(), items[2].as_scalar())
        {
            match k {
                "Reference" => reference = Some(v.to_string()),
                "Value" => value = v.to_string(),
                "Footprint" => footprint = v.to_string(),
                "Datasheet" => datasheet = v.to_string(),
                "MPN" | "mpn" => mpn = Some(v.to_string()),
                _ => {}
            }
        }
    }

    reference.map(|reference| SchSymbol {
        reference,
        value,
        footprint,
        datasheet,
        mpn,
    })
}

pub fn parse_pcb(src: &str) -> MakeyResult<ParsedPcb> {
    let docs = parse_sexpr_document(src)?;
    let root = &docs[0];
    let mut nets = BTreeMap::new();
    let mut footprints = BTreeMap::new();
    let mut segments = Vec::new();
    let mut vias = Vec::new();
    let mut zones = Vec::new();
    let mut drc_exclusions_count = 0usize;

    for child in root.children() {
        match child.tag() {
            Some("net") => {
                let items = child.children();
                if items.len() >= 3
                    && let (Some(id_str), Some(name)) = (items[1].as_scalar(), items[2].as_scalar())
                    && let Ok(id) = id_str.parse::<i64>()
                {
                    nets.insert(id, name.to_string());
                }
            }
            Some("footprint") => {
                if let Some(fp) = extract_pcb_footprint(child) {
                    footprints.insert(fp.ref_des.clone(), fp);
                }
            }
            Some("segment") => {
                if let Some(seg) = extract_pcb_segment(child) {
                    segments.push(seg);
                }
            }
            Some("via") => {
                let pos = child.find_child("at").and_then(|c| c.pair_xy());
                let net_id = child
                    .find_child("net")
                    .and_then(|c| c.first_arg_str())
                    .and_then(|s| s.parse::<i64>().ok());
                if let (Some(xy), Some(nid)) = (pos, net_id) {
                    let layers = extract_copper_layers(child.find_child("layers"), None);
                    vias.push(PcbVia {
                        pos: xy,
                        net_id: nid,
                        layers: if layers.is_empty() {
                            vec!["F.Cu".to_string(), "B.Cu".to_string()]
                        } else {
                            layers
                        },
                    });
                }
            }
            Some("zone") => {
                if let Some(z) = extract_pcb_zone(child) {
                    zones.push(z);
                }
            }
            Some("drc_exclusions") => {
                drc_exclusions_count += child.children().len().saturating_sub(1);
            }
            _ => {}
        }
    }

    Ok(ParsedPcb {
        nets,
        footprints,
        segments,
        vias,
        zones,
        drc_exclusions_count,
    })
}

fn extract_pcb_footprint(node: &SExpr) -> Option<PcbFootprint> {
    let footprint_id = node.first_arg_str()?.to_string();
    let fp_layer = node
        .find_child("layer")
        .and_then(|l| l.first_arg_str())
        .unwrap_or("F.Cu")
        .to_string();
    let (fx, fy, f_angle_deg) = node
        .find_child("at")
        .and_then(|a| a.triple_xya())
        .unwrap_or((0.0, 0.0, 0.0));
    let theta = f_angle_deg.to_radians();
    let cos_t = theta.cos();
    let sin_t = theta.sin();

    let mut ref_des = None;
    for prop in node.find_children("property") {
        let items = prop.children();
        if items.len() >= 3 && items[1].as_scalar() == Some("Reference") {
            ref_des = items[2].as_scalar().map(str::to_string);
        }
    }
    if ref_des.is_none() {
        for ft in node.find_children("fp_text") {
            let items = ft.children();
            if items.len() >= 3 && items[1].as_scalar() == Some("reference") {
                ref_des = items[2].as_scalar().map(str::to_string);
            }
        }
    }
    let ref_des = ref_des?;

    let mut pads = Vec::new();
    for pad in node.find_children("pad") {
        let pad_num = match pad.first_arg_str() {
            Some(p) => p.to_string(),
            None => continue,
        };
        let pad_type = pad
            .children()
            .get(2)
            .and_then(|c| c.as_scalar())
            .unwrap_or("smd")
            .to_string();
        let (px, py) = match pad.find_child("at").and_then(|a| a.pair_xy()) {
            Some(xy) => xy,
            None => continue,
        };
        // Transform pad-local coordinates into board coordinates using KiCad Y-down rotation.
        let global_x = fx + (px * cos_t - py * sin_t);
        let global_y = fy + (px * sin_t + py * cos_t);

        let explicit_layers = extract_copper_layers(pad.find_child("layers"), Some(&fp_layer));
        let layers = if !explicit_layers.is_empty() {
            explicit_layers
        } else if pad_type == "thru_hole" || pad_type == "np_thru_hole" {
            vec!["F.Cu".to_string(), "B.Cu".to_string()]
        } else {
            vec![fp_layer.clone()]
        };

        let (net_id, net_name) = match pad.find_child("net") {
            Some(n) => {
                let items = n.children();
                let nid = items
                    .get(1)
                    .and_then(|i| i.as_scalar())
                    .and_then(|s| s.parse::<i64>().ok());
                let nname = items.get(2).and_then(|i| i.as_scalar()).map(str::to_string);
                (nid, nname)
            }
            None => (None, None),
        };
        pads.push(PcbPad {
            ref_des: ref_des.clone(),
            pad_num,
            pad_type,
            layers,
            x: global_x,
            y: global_y,
            net_id,
            net_name,
        });
    }

    Some(PcbFootprint {
        ref_des,
        footprint_id,
        layer: fp_layer,
        at: (fx, fy, f_angle_deg),
        pads,
    })
}

fn extract_copper_layers(node: Option<&SExpr>, default_single: Option<&str>) -> Vec<String> {
    let Some(n) = node else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in n.children().iter().skip(1) {
        if let Some(s) = item.as_scalar() {
            if s == "*.Cu" {
                for l in ["F.Cu", "B.Cu"] {
                    if !out.iter().any(|x| x == l) {
                        out.push(l.to_string());
                    }
                }
            } else if s.ends_with(".Cu") && !out.iter().any(|x| x == s) {
                out.push(s.to_string());
            }
        }
    }
    if out.is_empty()
        && let Some(d) = default_single
        && d.ends_with(".Cu")
    {
        out.push(d.to_string());
    }
    out
}

fn extract_pcb_segment(node: &SExpr) -> Option<PcbSegment> {
    let start = node.find_child("start")?.pair_xy()?;
    let end = node.find_child("end")?.pair_xy()?;
    let layer = node
        .find_child("layer")
        .and_then(|l| l.first_arg_str())
        .unwrap_or("F.Cu")
        .to_string();
    let net_id = node
        .find_child("net")
        .and_then(|n| n.first_arg_str())
        .and_then(|s| s.parse::<i64>().ok())?;
    Some(PcbSegment {
        start,
        end,
        layer,
        net_id,
    })
}

fn extract_pcb_zone(node: &SExpr) -> Option<PcbZone> {
    let net_id = node
        .find_child("net")
        .and_then(|n| n.first_arg_str())
        .and_then(|s| s.parse::<i64>().ok())?;
    let layer = node
        .find_child("layer")
        .and_then(|l| l.first_arg_str())
        .unwrap_or("F.Cu")
        .to_string();
    let poly_node = node
        .find_child("filled_polygon")
        .or_else(|| node.find_child("polygon"))?;
    let pts_node = poly_node.find_child("pts")?;
    let mut polygon = Vec::new();
    for pt in pts_node.find_children("xy") {
        if let Some(xy) = pt.pair_xy() {
            polygon.push(xy);
        }
    }
    if polygon.len() < 3 {
        return None;
    }
    Some(PcbZone {
        net_id,
        layer,
        polygon,
    })
}

/// Runs all offline EDA verification checks plus optional `kicad-cli` checks.
pub fn verify_eda(
    sandbox: &ProjectSandbox,
    manifest: &ProjectManifest,
    report: &mut EvidenceReport,
) -> MakeyResult<()> {
    if manifest.safety_class != SafetyClass::LowVoltageNonSafetyCritical {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "SAFETY_SCOPE_VIOLATION".to_string(),
            design_object: "safety_class".to_string(),
            message: format!(
                "Safety class {:?} is outside Makey low-voltage non-safety-critical scope.",
                manifest.safety_class
            ),
            evidence: format!("{:?}", manifest.safety_class),
            remediation: "Keep prototypes strictly low-voltage USB/non-safety-critical."
                .to_string(),
        });
    }

    verify_bom_and_power(manifest, report);
    verify_board_capabilities(sandbox, manifest, report)?;

    let sch = match &manifest.artifacts.schematic {
        Some(rel) => {
            let p = sandbox.resolve_existing(Path::new(rel))?;
            report.input_hashes.insert(rel.clone(), sha256_file(&p)?);
            let txt = std::fs::read_to_string(&p)?;
            Some((rel.clone(), p, parse_schematic(&txt)?))
        }
        None => None,
    };

    let pcb = match &manifest.artifacts.pcb {
        Some(rel) => {
            let p = sandbox.resolve_existing(Path::new(rel))?;
            report.input_hashes.insert(rel.clone(), sha256_file(&p)?);
            let txt = std::fs::read_to_string(&p)?;
            Some((rel.clone(), p, parse_pcb(&txt)?))
        }
        None => None,
    };

    if let Some((ref sch_rel, _, ref parsed_sch)) = sch {
        if parsed_sch.erc_exclusions_count > 0 {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "EDA_HIDDEN_EXCLUSION".to_string(),
                design_object: sch_rel.clone(),
                message: format!(
                    "Schematic contains {} hidden ERC exclusions.",
                    parsed_sch.erc_exclusions_count
                ),
                evidence: format!("erc_exclusions={}", parsed_sch.erc_exclusions_count),
                remediation: "Resolve or remove hidden ERC exclusions explicitly.".to_string(),
            });
        }
        for part in &manifest.parts {
            if let Some(sym) = parsed_sch.symbols.get(&part.ref_des) {
                if !part.footprint.is_empty()
                    && !sym.footprint.is_empty()
                    && part.footprint != sym.footprint
                {
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "EDA_FOOTPRINT_MISMATCH".to_string(),
                        design_object: part.ref_des.clone(),
                        message: format!(
                            "Manifest footprint '{}' disagrees with schematic footprint '{}'.",
                            part.footprint, sym.footprint
                        ),
                        evidence: format!("manifest={} sch={}", part.footprint, sym.footprint),
                        remediation: "Synchronize footprint across BOM, schematic, and PCB."
                            .to_string(),
                    });
                }
            } else {
                report.push_diag(Diagnostic {
                    severity: Severity::Error,
                    code: "EDA_SCH_PCB_PARITY".to_string(),
                    design_object: part.ref_des.clone(),
                    message: format!(
                        "BOM part '{}' missing from schematic '{}'.",
                        part.ref_des, sch_rel
                    ),
                    evidence: "missing schematic symbol".to_string(),
                    remediation: "Add the component to the schematic or update manifest parts."
                        .to_string(),
                });
            }
        }

        if !parsed_sch.labels.is_empty() {
            for intent in &manifest.net_intent {
                if !parsed_sch.labels.contains(&intent.net_name) {
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "EDA_SCH_MISSING_NET_LABEL".to_string(),
                        design_object: intent.net_name.clone(),
                        message: format!(
                            "Declared net '{}' missing from schematic net labels in '{}'.",
                            intent.net_name, sch_rel
                        ),
                        evidence: format!("labels={:?}", parsed_sch.labels),
                        remediation:
                            "Add matching schematic net label/global_label for every net_intent."
                                .to_string(),
                    });
                }
            }
        }
    }

    if let Some((ref pcb_rel, _, ref parsed_pcb)) = pcb {
        if parsed_pcb.drc_exclusions_count > 0 {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "EDA_HIDDEN_EXCLUSION".to_string(),
                design_object: pcb_rel.clone(),
                message: format!(
                    "PCB contains {} hidden DRC exclusions.",
                    parsed_pcb.drc_exclusions_count
                ),
                evidence: format!("drc_exclusions={}", parsed_pcb.drc_exclusions_count),
                remediation: "Resolve or remove hidden DRC exclusions explicitly.".to_string(),
            });
        }

        if let Some((_, _, ref parsed_sch)) = sch {
            for (ref_des, sym) in &parsed_sch.symbols {
                match parsed_pcb.footprints.get(ref_des) {
                    None => report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "EDA_SCH_PCB_PARITY".to_string(),
                        design_object: ref_des.clone(),
                        message: format!(
                            "Schematic symbol '{ref_des}' is missing from PCB '{pcb_rel}'."
                        ),
                        evidence: "missing PCB footprint".to_string(),
                        remediation: "Update PCB from schematic and place missing footprint."
                            .to_string(),
                    }),
                    Some(fp) => {
                        if !sym.footprint.is_empty() && fp.footprint_id != sym.footprint {
                            report.push_diag(Diagnostic {
                                severity: Severity::Error,
                                code: "EDA_FOOTPRINT_MISMATCH".to_string(),
                                design_object: ref_des.clone(),
                                message: format!(
                                    "PCB footprint '{}' for '{}' does not match schematic '{}'.",
                                    fp.footprint_id, ref_des, sym.footprint
                                ),
                                evidence: format!(
                                    "sch='{}' pcb='{}'",
                                    sym.footprint, fp.footprint_id
                                ),
                                remediation:
                                    "Replace PCB footprint with exact datasheet-pinned footprint."
                                        .to_string(),
                            });
                        }
                    }
                }
            }
            for ref_des in parsed_pcb.footprints.keys() {
                if !parsed_sch.symbols.contains_key(ref_des) {
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "EDA_SCH_PCB_PARITY".to_string(),
                        design_object: ref_des.clone(),
                        message: format!(
                            "Orphan PCB footprint '{ref_des}' not present in schematic."
                        ),
                        evidence: "orphan PCB footprint".to_string(),
                        remediation:
                            "Remove orphan footprint or add corresponding schematic symbol."
                                .to_string(),
                    });
                }
            }
        }

        for part in &manifest.parts {
            if let Some(fp) = parsed_pcb.footprints.get(&part.ref_des)
                && fp.footprint_id != part.footprint
            {
                report.push_diag(Diagnostic {
                    severity: Severity::Error,
                    code: "EDA_FOOTPRINT_MISMATCH".to_string(),
                    design_object: part.ref_des.clone(),
                    message: format!(
                        "Manifest part '{}' specifies footprint '{}', but PCB uses '{}'.",
                        part.ref_des, part.footprint, fp.footprint_id
                    ),
                    evidence: format!("bom='{}' pcb='{}'", part.footprint, fp.footprint_id),
                    remediation: "Update PCB footprint or pinned part footprint so both match."
                        .to_string(),
                });
            }
        }

        verify_pcb_net_continuity(manifest, parsed_pcb, report);
        verify_antenna_copper_keepout(manifest, parsed_pcb, report);
    }

    // KiCad refuses files without these sections, even though the structural
    // checks above can read them.
    for (path, section, rel) in [
        sch.as_ref().map(|(r, p, _)| (p, "(lib_symbols", r)),
        pcb.as_ref().map(|(r, p, _)| (p, "(layers", r)),
    ]
    .into_iter()
    .flatten()
    {
        if !std::fs::read_to_string(path).is_ok_and(|t| t.contains(section)) {
            report.push_diag(Diagnostic {
                severity: Severity::Warn,
                code: "EDA_NOT_LOADABLE_IN_KICAD".to_string(),
                design_object: rel.clone(),
                message: "KiCad cannot open this file, so nothing can be made from it. Only its structure was checked.".to_string(),
                evidence: format!("no {section} ...) section"),
                remediation: "Open and save the design in KiCad, or use `makey make`, which writes boards KiCad accepts.".to_string(),
            });
        }
    }

    run_optional_kicad_cli(
        sch.as_ref().map(|(_, p, _)| p.as_path()),
        pcb.as_ref().map(|(_, p, _)| p.as_path()),
        report,
    );

    Ok(())
}

fn verify_board_capabilities(
    sandbox: &ProjectSandbox,
    manifest: &ProjectManifest,
    report: &mut EvidenceReport,
) -> MakeyResult<()> {
    let Some(profile_id) = &manifest.board_profile else {
        return Ok(());
    };
    let Some(spec) = lookup_board_profile(Some(sandbox), profile_id)? else {
        return Ok(());
    };

    let usb_iface = manifest.firmware.usb_interface.to_ascii_lowercase();
    if usb_iface.contains("midi") && !spec.supports_usb_midi {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "BOARD_CAPABILITY_MISMATCH".to_string(),
            design_object: profile_id.clone(),
            message: format!(
                "Board profile '{}' ({}) does not support native USB-OTG MIDI requested by firmware.usb_interface '{}'.",
                spec.profile_id, spec.module_name, manifest.firmware.usb_interface
            ),
            evidence: format!(
                "supports_usb_midi={} usb_interface={}",
                spec.supports_usb_midi, manifest.firmware.usb_interface
            ),
            remediation: "Switch to a USB-OTG capable board profile such as ESP32-S3-DevKitC-1 or change firmware interface to usb_serial_jtag.".to_string(),
        });
    }

    let [bw, bd, _] = manifest.mechanical.board_bbox_mm;
    if bw + 0.5 < spec.length_mm || bd + 0.5 < spec.width_mm {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "BOARD_DIMENSION_MISMATCH".to_string(),
            design_object: profile_id.clone(),
            message: format!(
                "Manifest board_bbox_mm [{bw:.2}, {bd:.2}] is smaller than pinned '{}' dimensions [{:.2}, {:.2}] mm.",
                spec.profile_id, spec.length_mm, spec.width_mm
            ),
            evidence: format!(
                "bbox=[{bw:.2},{bd:.2}] catalog=[{:.2},{:.2}]",
                spec.length_mm, spec.width_mm
            ),
            remediation: "Update board_bbox_mm and enclosure dimensions to match the selected board profile.".to_string(),
        });
    }

    Ok(())
}

fn verify_bom_and_power(manifest: &ProjectManifest, report: &mut EvidenceReport) {
    let pb = &manifest.power_budget;
    if !pb.supply_voltage_v.is_finite()
        || pb.supply_voltage_v <= 0.0
        || !pb.max_supply_current_ma.is_finite()
        || pb.max_supply_current_ma <= 0.0
    {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "EDA_INVALID_NUMERIC_BOUND".to_string(),
            design_object: "power_budget".to_string(),
            message: "Supply voltage and max supply current must be finite positive numbers."
                .to_string(),
            evidence: format!("v={} i={}", pb.supply_voltage_v, pb.max_supply_current_ma),
            remediation: "Set positive finite power_budget parameters.".to_string(),
        });
        return;
    }

    if manifest.parts.is_empty() {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "EDA_EMPTY_BOM".to_string(),
            design_object: "parts".to_string(),
            message: "No parts declared in manifest BOM.".to_string(),
            evidence: "parts=[]".to_string(),
            remediation: "Declare at least one datasheet-pinned module or part.".to_string(),
        });
        return;
    }

    let mut total_current_ma = 0.0;
    for part in &manifest.parts {
        if !part.voltage_rating_v.is_finite()
            || part.voltage_rating_v <= 0.0
            || !part.max_current_ma.is_finite()
            || part.max_current_ma < 0.0
            || !part.unit_cost_usd.is_finite()
            || part.unit_cost_usd < 0.0
            || part.quantity == 0
            || part.min_order_qty == 0
        {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "EDA_INVALID_NUMERIC_BOUND".to_string(),
                design_object: part.ref_des.clone(),
                message: format!(
                    "Part '{}' contains non-finite, negative, or zero electrical/BOM values.",
                    part.ref_des
                ),
                evidence: format!(
                    "v={} i={} cost={} qty={} moq={}",
                    part.voltage_rating_v,
                    part.max_current_ma,
                    part.unit_cost_usd,
                    part.quantity,
                    part.min_order_qty
                ),
                remediation:
                    "Specify valid positive ratings, non-negative currents/costs, and qty/MOQ >= 1."
                        .to_string(),
            });
            continue;
        }

        if part.mpn.trim().is_empty()
            || part.datasheet_url.trim().is_empty()
            || part.datasheet_revision.trim().is_empty()
            || part.datasheet_date.trim().is_empty()
        {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "EDA_MISSING_DATASHEET_OR_MPN".to_string(),
                design_object: part.ref_des.clone(),
                message: format!(
                    "Part '{}' lacks pinned MPN or datasheet URL/revision/date.",
                    part.ref_des
                ),
                evidence: format!("mpn='{}', rev='{}'", part.mpn, part.datasheet_revision),
                remediation: "Pin exact MPN, datasheet URL, revision, and publication date."
                    .to_string(),
            });
        }

        if part.voltage_rating_v < manifest.power_budget.supply_voltage_v {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "EDA_RATING_VIOLATION".to_string(),
                design_object: part.ref_des.clone(),
                message: format!(
                    "Part '{}' rated at {:.2}V < supply {:.2}V.",
                    part.ref_des, part.voltage_rating_v, manifest.power_budget.supply_voltage_v
                ),
                evidence: format!(
                    "rated={:.2}V supply={:.2}V",
                    part.voltage_rating_v, manifest.power_budget.supply_voltage_v
                ),
                remediation: "Choose a higher-rated component or regulate supply rail.".to_string(),
            });
        }

        total_current_ma += part.max_current_ma * f64::from(part.quantity);
    }

    if total_current_ma > manifest.power_budget.max_supply_current_ma {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "EDA_POWER_BUDGET_EXCEEDED".to_string(),
            design_object: "power_budget".to_string(),
            message: format!(
                "Summed max load {:.1} mA exceeds supply budget {:.1} mA.",
                total_current_ma, manifest.power_budget.max_supply_current_ma
            ),
            evidence: format!(
                "load={:.1}mA budget={:.1}mA",
                total_current_ma, manifest.power_budget.max_supply_current_ma
            ),
            remediation: "Reduce peak load current or raise supply capability.".to_string(),
        });
    }
}

#[derive(Debug, Clone)]
enum CopperNode {
    Pad {
        idx: usize,
        layers: Vec<String>,
    },
    Point {
        xy: (f64, f64),
        layer: String,
    },
    Via {
        xy: (f64, f64),
        layers: Vec<String>,
    },
    Zone {
        layer: String,
        polygon: Vec<(f64, f64)>,
    },
}

impl CopperNode {
    fn layers(&self) -> &[String] {
        match self {
            Self::Pad { layers, .. } | Self::Via { layers, .. } => layers,
            Self::Point { layer, .. } | Self::Zone { layer, .. } => std::slice::from_ref(layer),
        }
    }
}

fn verify_pcb_net_continuity(
    manifest: &ProjectManifest,
    pcb: &ParsedPcb,
    report: &mut EvidenceReport,
) {
    for intent in &manifest.net_intent {
        let mut net_pads: Vec<&PcbPad> = Vec::new();
        for ep in &intent.endpoints {
            let found = pcb
                .footprints
                .get(&ep.ref_des)
                .and_then(|fp| fp.pads.iter().find(|p| p.pad_num == ep.pin));
            match found {
                None => {
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "EDA_OPEN_CONNECTION".to_string(),
                        design_object: format!("{}:{}[{}]", intent.net_name, ep.ref_des, ep.pin),
                        message: format!(
                            "Net intent endpoint '{}.{}' on net '{}' missing from PCB.",
                            ep.ref_des, ep.pin, intent.net_name
                        ),
                        evidence: "pad not found on PCB".to_string(),
                        remediation: "Ensure footprint pad number and reference designator exist."
                            .to_string(),
                    });
                }
                Some(pad) => {
                    if pad.net_name.as_deref() != Some(intent.net_name.as_str()) {
                        report.push_diag(Diagnostic {
                            severity: Severity::Error,
                            code: "EDA_OPEN_CONNECTION".to_string(),
                            design_object: format!(
                                "{}:{}[{}]",
                                intent.net_name, ep.ref_des, ep.pin
                            ),
                            message: format!(
                                "Pad '{}.{}' assigned to net {:?}, expected '{}'.",
                                ep.ref_des, ep.pin, pad.net_name, intent.net_name
                            ),
                            evidence: format!("pad_net={:?}", pad.net_name),
                            remediation: "Re-assign pad to intended schematic net.".to_string(),
                        });
                    } else {
                        net_pads.push(pad);
                    }
                }
            }
        }

        if net_pads.len() < 2 {
            continue;
        }
        let target_net_id = match net_pads[0].net_id {
            Some(id) => id,
            None => continue,
        };

        let mut nodes: Vec<CopperNode> = Vec::new();
        for (idx, pad) in net_pads.iter().enumerate() {
            nodes.push(CopperNode::Pad {
                idx,
                layers: pad.layers.clone(),
            });
        }

        let mut seg_refs: Vec<&PcbSegment> = Vec::new();
        let mut edges: Vec<(usize, usize)> = Vec::new();

        for seg in pcb.segments.iter().filter(|s| s.net_id == target_net_id) {
            let a = nodes.len();
            nodes.push(CopperNode::Point {
                xy: seg.start,
                layer: seg.layer.clone(),
            });
            let b = nodes.len();
            nodes.push(CopperNode::Point {
                xy: seg.end,
                layer: seg.layer.clone(),
            });
            edges.push((a, b));
            seg_refs.push(seg);
        }

        for via in pcb.vias.iter().filter(|v| v.net_id == target_net_id) {
            nodes.push(CopperNode::Via {
                xy: via.pos,
                layers: via.layers.clone(),
            });
        }

        for z in pcb.zones.iter().filter(|z| z.net_id == target_net_id) {
            nodes.push(CopperNode::Zone {
                layer: z.layer.clone(),
                polygon: z.polygon.clone(),
            });
        }

        let mut adj = vec![Vec::<usize>::new(); nodes.len()];
        for &(a, b) in &edges {
            adj[a].push(b);
            adj[b].push(a);
        }

        let node_xy = |n: &CopperNode, pads: &[&PcbPad]| -> Option<(f64, f64)> {
            match n {
                CopperNode::Pad { idx, .. } => Some((pads[*idx].x, pads[*idx].y)),
                CopperNode::Point { xy, .. } | CopperNode::Via { xy, .. } => Some(*xy),
                CopperNode::Zone { .. } => None,
            }
        };

        for i in 0..nodes.len() {
            for j in (i + 1)..nodes.len() {
                if !shares_copper_layer(nodes[i].layers(), nodes[j].layers()) {
                    continue;
                }
                let connected = match (&nodes[i], &nodes[j]) {
                    (CopperNode::Zone { polygon, .. }, other)
                    | (other, CopperNode::Zone { polygon, .. }) => node_xy(other, &net_pads)
                        .map(|p| point_touches_polygon(p, polygon, PAD_TRACE_SNAP_MM))
                        .unwrap_or(false),
                    _ => match (node_xy(&nodes[i], &net_pads), node_xy(&nodes[j], &net_pads)) {
                        (Some(a), Some(b)) => dist(a, b) <= PAD_TRACE_SNAP_MM,
                        _ => false,
                    },
                };
                if connected {
                    adj[i].push(j);
                    adj[j].push(i);
                }
            }
        }

        let seg_start_idx = net_pads.len();
        for (s_i, seg) in seg_refs.iter().enumerate() {
            let seg_node_a = seg_start_idx + s_i * 2;
            for (n_i, node) in nodes.iter().enumerate() {
                if !node.layers().iter().any(|l| l == &seg.layer) {
                    continue;
                }
                if let Some(p) = node_xy(node, &net_pads)
                    && point_to_segment_dist(p, seg.start, seg.end) <= PAD_TRACE_SNAP_MM
                {
                    adj[n_i].push(seg_node_a);
                    adj[seg_node_a].push(n_i);
                }
            }
        }

        let mut visited = vec![false; nodes.len()];
        let mut q = VecDeque::new();
        visited[0] = true;
        q.push_back(0);
        while let Some(u) = q.pop_front() {
            for &v in &adj[u] {
                if !visited[v] {
                    visited[v] = true;
                    q.push_back(v);
                }
            }
        }

        for (idx, pad) in net_pads.iter().enumerate() {
            if !visited[idx] {
                report.push_diag(Diagnostic {
                    severity: Severity::Error,
                    code: "EDA_OPEN_CONNECTION".to_string(),
                    design_object: format!("{}:{}.{}", intent.net_name, pad.ref_des, pad.pad_num),
                    message: format!(
                        "Unrouted / open copper connection on net '{}': pad '{}.{}' at ({:.2}, {:.2}) mm (layers {:?}) has no continuous copper path to '{}.{}'.",
                        intent.net_name,
                        pad.ref_des,
                        pad.pad_num,
                        pad.x,
                        pad.y,
                        pad.layers,
                        net_pads[0].ref_des,
                        net_pads[0].pad_num
                    ),
                    evidence: format!(
                        "no layer-continuous copper path within {:.2}mm snap tolerance",
                        PAD_TRACE_SNAP_MM
                    ),
                    remediation: "Route continuous copper track, zone, or via connecting all pads across layers on this net."
                        .to_string(),
                });
            }
        }
    }
}

fn shares_copper_layer(a: &[String], b: &[String]) -> bool {
    a.iter().any(|la| b.iter().any(|lb| la == lb))
}

fn verify_antenna_copper_keepout(
    manifest: &ProjectManifest,
    pcb: &ParsedPcb,
    report: &mut EvidenceReport,
) {
    let Some(keepout) = &manifest.mechanical.antenna_keepout else {
        return;
    };
    if !keepout.requires_no_copper {
        return;
    }
    let [min_x, min_y, max_x, max_y] = keepout.bbox_xy_mm;
    let inside = |x: f64, y: f64| x > min_x && x < max_x && y > min_y && y < max_y;

    for seg in &pcb.segments {
        if segment_intersects_aabb(seg.start, seg.end, keepout.bbox_xy_mm) {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "EDA_ANTENNA_KEEPOUT_COPPER".to_string(),
                design_object: keepout.name.clone(),
                message: format!(
                    "Copper trace intersects RF antenna keepout '{}' [{:.1}, {:.1}, {:.1}, {:.1}].",
                    keepout.name, min_x, min_y, max_x, max_y
                ),
                evidence: format!(
                    "segment ({:.2},{:.2})->({:.2},{:.2}) on {}",
                    seg.start.0, seg.start.1, seg.end.0, seg.end.1, seg.layer
                ),
                remediation: "Keep copper traces and ground pours outside antenna keepout."
                    .to_string(),
            });
            return;
        }
    }

    for z in &pcb.zones {
        if z.polygon.iter().any(|&(x, y)| inside(x, y)) {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "EDA_ANTENNA_KEEPOUT_COPPER".to_string(),
                design_object: keepout.name.clone(),
                message: format!(
                    "Copper zone on '{}' enters RF antenna keepout '{}'.",
                    z.layer, keepout.name
                ),
                evidence: format!("zone net_id={}", z.net_id),
                remediation: "Exclude RF antenna keepout zone from copper pours.".to_string(),
            });
            return;
        }
    }
}

/// Liang-Barsky segment vs open interior AABB intersection test.
fn segment_intersects_aabb(p0: (f64, f64), p1: (f64, f64), aabb: [f64; 4]) -> bool {
    let [min_x, min_y, max_x, max_y] = aabb;
    let dx = p1.0 - p0.0;
    let dy = p1.1 - p0.1;
    let mut t0 = 0.0_f64;
    let mut t1 = 1.0_f64;

    for (p, q) in [
        (-dx, p0.0 - min_x),
        (dx, max_x - p0.0),
        (-dy, p0.1 - min_y),
        (dy, max_y - p0.1),
    ] {
        if p.abs() < 1e-12 {
            if q <= 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return false;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return false;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    t0 < t1 || (t0 == t1 && p0.0 > min_x && p0.0 < max_x && p0.1 > min_y && p0.1 < max_y)
}

fn point_to_segment_dist(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let vx = b.0 - a.0;
    let vy = b.1 - a.1;
    let len_sq = vx * vx + vy * vy;
    if len_sq < 1e-12 {
        return dist(p, a);
    }
    let t = (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / len_sq).clamp(0.0, 1.0);
    dist(p, (a.0 + t * vx, a.1 + t * vy))
}

fn point_touches_polygon(p: (f64, f64), poly: &[(f64, f64)], snap: f64) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let a = poly[i];
        let b = poly[j];
        if point_to_segment_dist(p, a, b) <= snap {
            return true;
        }
        let intersects = ((a.1 > p.1) != (b.1 > p.1))
            && (p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1 + 1e-15) + a.0);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Parses KiCad 8/9 `kicad-cli sch erc --format json` output into granular diagnostics.
pub fn parse_kicad_erc_json(json_str: &str, design_object: &str) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let Ok(val) = serde_json::from_str::<Value>(json_str) else {
        return diags;
    };
    if let Some(sheets) = val.get("sheets").and_then(|s| s.as_array()) {
        for sheet in sheets {
            let sheet_path = sheet
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or(design_object);
            if let Some(violations) = sheet.get("violations").and_then(|v| v.as_array()) {
                for viol in violations {
                    diags.push(kicad_viol_to_diag(viol, "KICAD_ERC_VIOLATION", sheet_path));
                }
            }
        }
    }
    diags
}

/// Parses KiCad 8/9 `kicad-cli pcb drc --format json` output into granular diagnostics.
pub fn parse_kicad_drc_json(json_str: &str, design_object: &str) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let Ok(val) = serde_json::from_str::<Value>(json_str) else {
        return diags;
    };
    for key in ["violations", "unconnected_items", "schematic_parity"] {
        if let Some(arr) = val.get(key).and_then(|v| v.as_array()) {
            for viol in arr {
                let code = if key == "unconnected_items" {
                    "KICAD_DRC_UNCONNECTED"
                } else if key == "schematic_parity" {
                    "KICAD_DRC_SCHEMATIC_PARITY"
                } else {
                    "KICAD_DRC_VIOLATION"
                };
                diags.push(kicad_viol_to_diag(viol, code, design_object));
            }
        }
    }
    diags
}

fn kicad_viol_to_diag(viol: &Value, code: &str, fallback_obj: &str) -> Diagnostic {
    let sev_str = viol
        .get("severity")
        .and_then(|s| s.as_str())
        .unwrap_or("error");
    let severity = if sev_str.eq_ignore_ascii_case("warning") {
        Severity::Warn
    } else {
        Severity::Error
    };
    let vtype = viol
        .get("type")
        .and_then(|s| s.as_str())
        .unwrap_or("violation");
    let desc = viol
        .get("description")
        .and_then(|s| s.as_str())
        .unwrap_or("KiCad rule violation");
    let items_summary = viol
        .get("items")
        .and_then(|i| i.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|it| it.get("description").and_then(|d| d.as_str()))
                .collect::<Vec<_>>()
                .join("; ")
        })
        .unwrap_or_default();
    Diagnostic {
        severity,
        code: code.to_string(),
        design_object: fallback_obj.to_string(),
        message: format!("[{vtype}] {desc}"),
        evidence: items_summary,
        remediation: "Inspect KiCad ERC/DRC item and resolve rule violation.".to_string(),
    }
}

fn run_optional_kicad_cli(
    sch_path: Option<&Path>,
    pcb_path: Option<&Path>,
    report: &mut EvidenceReport,
) {
    let installed = report
        .tool_versions
        .get("kicad-cli")
        .map(|t| t.installed)
        .unwrap_or(false);

    if !installed {
        report.coverage_limits.push(
            "kicad-cli not installed; structural S-expression parity, footprint transforms, layer-aware net-graph/zone continuity, ratings, and exclusion checks executed offline without KiCad geometric DRC/ERC.".to_string(),
        );
        return;
    }

    let Ok(tmp) = ScopedTempDir::new("makey-kicad") else {
        report
            .coverage_limits
            .push("failed to allocate temporary directory for kicad-cli".to_string());
        return;
    };

    if let Some(sch) = sch_path {
        let out_json = tmp.path().join("erc.json");
        let status = Command::new("kicad-cli")
            .args([
                "sch",
                "erc",
                "--format",
                "json",
                "--exit-code-violations",
                "--output",
            ])
            .arg(&out_json)
            .arg(sch)
            .output();
        match status {
            Ok(out) if out.status.success() => {}
            Ok(out) => {
                let parsed = std::fs::read_to_string(&out_json)
                    .ok()
                    .map(|txt| parse_kicad_erc_json(&txt, &sch.display().to_string()))
                    .unwrap_or_default();
                if parsed.is_empty() {
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "KICAD_ERC_VIOLATION".to_string(),
                        design_object: sch.display().to_string(),
                        message: "kicad-cli sch erc reported violations.".to_string(),
                        evidence: String::from_utf8_lossy(&out.stderr).trim().to_string(),
                        remediation: "Inspect schematic ERC report and resolve flagged errors."
                            .to_string(),
                    });
                } else {
                    for d in parsed {
                        report.push_diag(d);
                    }
                }
            }
            Err(err) => report
                .coverage_limits
                .push(format!("kicad-cli sch erc invocation failed: {err}")),
        }
    }

    if let Some(pcb) = pcb_path {
        let out_json = tmp.path().join("drc.json");
        let status = Command::new("kicad-cli")
            .args([
                "pcb",
                "drc",
                "--format",
                "json",
                "--exit-code-violations",
                "--output",
            ])
            .arg(&out_json)
            .arg(pcb)
            .output();
        match status {
            Ok(out) if out.status.success() => {}
            Ok(out) => {
                let parsed = std::fs::read_to_string(&out_json)
                    .ok()
                    .map(|txt| parse_kicad_drc_json(&txt, &pcb.display().to_string()))
                    .unwrap_or_default();
                if parsed.is_empty() {
                    report.push_diag(Diagnostic {
                        severity: Severity::Error,
                        code: "KICAD_DRC_VIOLATION".to_string(),
                        design_object: pcb.display().to_string(),
                        message: "kicad-cli pcb drc reported violations.".to_string(),
                        evidence: String::from_utf8_lossy(&out.stderr).trim().to_string(),
                        remediation: "Inspect PCB DRC report and resolve clearance/routing errors."
                            .to_string(),
                    });
                } else {
                    for d in parsed {
                        report.push_diag(d);
                    }
                }
            }
            Err(err) => report
                .coverage_limits
                .push(format!("kicad-cli pcb drc invocation failed: {err}")),
        }
    }
}

fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = a.0 - b.0;
    let dy = a.1 - b.1;
    (dx * dx + dy * dy).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kicad_erc_and_drc_json_reports() {
        let erc = r#"{
            "sheets": [{
                "path": "/",
                "violations": [{
                    "type": "pin_not_connected",
                    "severity": "error",
                    "description": "Unconnected input pin",
                    "items": [{"description": "Pin 3 of U1"}]
                }]
            }]
        }"#;
        let ediags = parse_kicad_erc_json(erc, "board.kicad_sch");
        assert_eq!(ediags.len(), 1);
        assert_eq!(ediags[0].code, "KICAD_ERC_VIOLATION");

        let drc = r#"{
            "violations": [{"type": "clearance", "severity": "error", "description": "Track clearance < 0.2mm"}],
            "unconnected_items": [{"type": "unconnected_items", "severity": "error", "description": "Missing net GND"}]
        }"#;
        let ddiags = parse_kicad_drc_json(drc, "board.kicad_pcb");
        assert_eq!(ddiags.len(), 2);
        assert_eq!(ddiags[1].code, "KICAD_DRC_UNCONNECTED");
    }
}

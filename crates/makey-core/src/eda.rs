use crate::error::MakeyResult;
use crate::sandbox::ProjectSandbox;
use crate::schema::{
    Diagnostic, EvidenceReport, ProjectManifest, SafetyClass, Severity, sha256_file,
};
use crate::sexpr::{SExpr, parse_sexpr_document};
use serde::{Deserialize, Serialize};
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
    pub x: f64,
    pub y: f64,
    pub net_id: Option<i64>,
    pub net_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcbFootprint {
    pub ref_des: String,
    pub footprint_id: String,
    pub pads: Vec<PcbPad>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcbSegment {
    pub start: (f64, f64),
    pub end: (f64, f64),
    pub layer: String,
    pub net_id: i64,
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
    pub vias: Vec<((f64, f64), i64)>,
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
            Some("label") | Some("global_label") => {
                if let Some(name) = child.first_arg_str() {
                    labels.insert(name.to_string());
                }
            }
            Some("erc_exclusions") => {
                // Count any exclusion entries beyond the tag itself.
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
                    vias.push((xy, nid));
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
        drc_exclusions_count,
    })
}

fn extract_pcb_footprint(node: &SExpr) -> Option<PcbFootprint> {
    let footprint_id = node.first_arg_str()?.to_string();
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
        let (x, y) = match pad.find_child("at").and_then(|a| a.pair_xy()) {
            Some(xy) => xy,
            None => continue,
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
            x,
            y,
            net_id,
            net_name,
        });
    }

    Some(PcbFootprint {
        ref_des,
        footprint_id,
        pads,
    })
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

        // Schematic / Manifest <-> PCB parity & footprint validation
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

        // Manifest part <-> PCB footprint validation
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

    // Optional real kicad-cli invocation when installed
    run_optional_kicad_cli(
        sch.as_ref().map(|(_, p, _)| p.as_path()),
        pcb.as_ref().map(|(_, p, _)| p.as_path()),
        report,
    );

    Ok(())
}

fn verify_bom_and_power(manifest: &ProjectManifest, report: &mut EvidenceReport) {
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

fn verify_pcb_net_continuity(
    manifest: &ProjectManifest,
    pcb: &ParsedPcb,
    report: &mut EvidenceReport,
) {
    // Check declared NetIntent endpoints against actual PCB pad net assignments and copper graph.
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

        // Collect all nodes (pads + copper segment endpoints + vias) on this net.
        let mut pts: Vec<(f64, f64)> = net_pads.iter().map(|p| (p.x, p.y)).collect();
        let mut edges: Vec<(usize, usize)> = Vec::new();

        for seg in pcb.segments.iter().filter(|s| s.net_id == target_net_id) {
            let a = pts.len();
            pts.push(seg.start);
            let b = pts.len();
            pts.push(seg.end);
            edges.push((a, b));
        }

        for &(vxy, _nid) in pcb.vias.iter().filter(|(_, id)| *id == target_net_id) {
            pts.push(vxy);
        }

        // Build adjacency list combining explicit copper segment edges and geometric proximity (<= 0.05 mm).
        let mut adj = vec![Vec::<usize>::new(); pts.len()];
        for &(a, b) in &edges {
            adj[a].push(b);
            adj[b].push(a);
        }
        for i in 0..pts.len() {
            for j in (i + 1)..pts.len() {
                if dist(pts[i], pts[j]) <= PAD_TRACE_SNAP_MM {
                    adj[i].push(j);
                    adj[j].push(i);
                }
            }
        }

        // BFS from pad 0 to verify every required pad on this net is electrically reachable.
        let mut visited = vec![false; pts.len()];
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
                        "Unrouted / open copper connection on net '{}': pad '{}.{}' at ({:.2}, {:.2}) mm is disconnected from '{}.{}'.",
                        intent.net_name,
                        pad.ref_des,
                        pad.pad_num,
                        pad.x,
                        pad.y,
                        net_pads[0].ref_des,
                        net_pads[0].pad_num
                    ),
                    evidence: format!("no copper path within {:.2}mm snap tolerance", PAD_TRACE_SNAP_MM),
                    remediation: "Route continuous copper track/via connecting all pads on this net."
                        .to_string(),
                });
            }
        }
    }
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
        if inside(seg.start.0, seg.start.1) || inside(seg.end.0, seg.end.1) {
            report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "EDA_ANTENNA_KEEPOUT_COPPER".to_string(),
                design_object: keepout.name.clone(),
                message: format!(
                    "Copper trace enters RF antenna keepout '{}' [{:.1}, {:.1}, {:.1}, {:.1}].",
                    keepout.name, min_x, min_y, max_x, max_y
                ),
                evidence: format!(
                    "segment ({:.2},{:.2})->({:.2},{:.2})",
                    seg.start.0, seg.start.1, seg.end.0, seg.end.1
                ),
                remediation: "Keep copper traces and ground pours outside antenna keepout."
                    .to_string(),
            });
            break;
        }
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
            "kicad-cli not installed; structural S-expression parity, footprint match, 2D net-graph copper continuity, ratings, and exclusion checks executed offline without KiCad geometric DRC/ERC.".to_string(),
        );
        return;
    }

    if let Some(sch) = sch_path {
        let out_json = std::env::temp_dir().join("makey-kicad-erc.json");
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
            Ok(out) => report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "KICAD_ERC_VIOLATION".to_string(),
                design_object: sch.display().to_string(),
                message: "kicad-cli sch erc reported violations.".to_string(),
                evidence: String::from_utf8_lossy(&out.stderr).trim().to_string(),
                remediation: "Inspect schematic ERC report and resolve flagged errors.".to_string(),
            }),
            Err(err) => report
                .coverage_limits
                .push(format!("kicad-cli sch erc invocation failed: {err}")),
        }
        let _ = std::fs::remove_file(&out_json);
    }

    if let Some(pcb) = pcb_path {
        let out_json = std::env::temp_dir().join("makey-kicad-drc.json");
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
            Ok(out) => report.push_diag(Diagnostic {
                severity: Severity::Error,
                code: "KICAD_DRC_VIOLATION".to_string(),
                design_object: pcb.display().to_string(),
                message: "kicad-cli pcb drc reported violations.".to_string(),
                evidence: String::from_utf8_lossy(&out.stderr).trim().to_string(),
                remediation: "Inspect PCB DRC report and resolve clearance/routing errors."
                    .to_string(),
            }),
            Err(err) => report
                .coverage_limits
                .push(format!("kicad-cli pcb drc invocation failed: {err}")),
        }
        let _ = std::fs::remove_file(&out_json);
    }
}

fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = a.0 - b.0;
    let dy = a.1 - b.1;
    (dx * dx + dy * dy).sqrt()
}

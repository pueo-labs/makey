use crate::doctor::probe_external_tools;
use crate::error::MakeyResult;
use crate::ledger::load_manifest;
use crate::sandbox::ProjectSandbox;
use crate::schema::{EvidenceReport, MANIFEST_FILENAME, sha256_file};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct VendorQuoteOption {
    pub vendor: String,
    pub workflow: String,
    pub quantity: u32,
    pub bom_parts_total_usd: f64,
    pub pcb_and_assembly_usd_range: [f64; 2],
    pub enclosure_print_usd_range: [f64; 2],
    pub shipping_usd_range: [f64; 2],
    pub tax_uncertainty_usd_range: [f64; 2],
    pub landed_total_usd_range: [f64; 2],
    pub per_unit_landed_usd_range: [f64; 2],
    pub lead_time_days_range: [u32; 2],
    pub manual_upload_ready: bool,
    pub notes: String,
}

/// Estimates dated landed fabrication and BOM costs strictly offline with no
/// partner API dependency, account requirement, or order action.
pub fn run_estimate(sandbox: &ProjectSandbox, quantity: u32) -> MakeyResult<EvidenceReport> {
    if quantity == 0 || quantity > 100_000 {
        return Err(crate::error::MakeyError::InvalidInput(format!(
            "quantity {quantity} must be between 1 and 100000"
        )));
    }
    let qty = quantity;
    let (manifest_path, manifest) = load_manifest(sandbox)?;
    let mut report = EvidenceReport::new("estimate", sandbox.root_display(), manifest.revision);
    report
        .input_hashes
        .insert(MANIFEST_FILENAME.to_string(), sha256_file(&manifest_path)?);
    report.tool_versions = probe_external_tools();

    let mut bom_total = 0.0;
    let mut moq_notes = Vec::new();
    let mut parts_availability = Vec::new();
    for part in &manifest.parts {
        let needed = part.quantity * qty;
        let billed_qty = needed.max(part.min_order_qty);
        if billed_qty > needed {
            moq_notes.push(format!(
                "{} ({}): need {}, MOQ {} billed",
                part.ref_des, part.mpn, needed, part.min_order_qty
            ));
        }
        bom_total += f64::from(billed_qty) * part.unit_cost_usd;
        parts_availability.push(serde_json::json!({
            "ref_des": part.ref_des,
            "mpn": part.mpn,
            "distributor": part.distributor.as_deref().unwrap_or("unassigned_manual_source"),
            "availability_status": part.availability_status.as_deref().unwrap_or("unverified_offline"),
            "availability_checked_date": part.availability_checked_date.as_deref().unwrap_or("2026-12-25"),
            "min_order_qty": part.min_order_qty,
        }));
    }

    let area_cm2 =
        (manifest.mechanical.board_bbox_mm[0] * manifest.mechanical.board_bbox_mm[1]) / 100.0;
    let has_custom_pcb = manifest.artifacts.pcb.is_some();

    let mut options = Vec::new();

    // Option 1: No-PCB off-the-shelf baseline + local FDM print
    let off_shelf_bom = manifest
        .parts
        .first()
        .map(|p| f64::from(qty.max(p.min_order_qty)) * p.unit_cost_usd)
        .unwrap_or(9.0 * f64::from(qty));
    let local_filament = [round2(0.85 * f64::from(qty)), round2(1.90 * f64::from(qty))];
    let baseline_ship = [0.0, 7.99];
    let baseline_tax = [round2(off_shelf_bom * 0.0), round2(off_shelf_bom * 0.11)];
    let base_low = round2(off_shelf_bom + local_filament[0] + baseline_ship[0] + baseline_tax[0]);
    let base_high = round2(off_shelf_bom + local_filament[1] + baseline_ship[1] + baseline_tax[1]);
    options.push(VendorQuoteOption {
        vendor: "Local FDM + Off-the-Shelf DevKit (No-PCB Baseline)".to_string(),
        workflow: "local_bambu_manual_3mf".to_string(),
        quantity: qty,
        bom_parts_total_usd: round2(off_shelf_bom),
        pcb_and_assembly_usd_range: [0.0, 0.0],
        enclosure_print_usd_range: local_filament,
        shipping_usd_range: baseline_ship,
        tax_uncertainty_usd_range: baseline_tax,
        landed_total_usd_range: [base_low, base_high],
        per_unit_landed_usd_range: [
            round2(base_low / f64::from(qty)),
            round2(base_high / f64::from(qty)),
        ],
        lead_time_days_range: [1, 3],
        manual_upload_ready: true,
        notes: "No custom PCB fabrication needed when stock dev-kit meets requirements."
            .to_string(),
    });

    if has_custom_pcb {
        // Option 2: JLCPCB manual upload (min 5 boards) + local Bambu print
        let jlc_min_boards = qty.max(5);
        let jlc_pcb = if area_cm2 <= 100.0 {
            [
                2.0 + 1.5 * f64::from(jlc_min_boards.saturating_sub(5)) * 0.4,
                8.0 + 0.06 * area_cm2,
            ]
        } else {
            [12.0, 28.0 + 0.08 * area_cm2]
        };
        let jlc_ship = [14.0, 26.0];
        let jlc_tax = [
            round2((bom_total + jlc_pcb[0]) * 0.06),
            round2((bom_total + jlc_pcb[1] + jlc_ship[1]) * 0.16),
        ];
        let jlc_low = round2(bom_total + jlc_pcb[0] + local_filament[0] + jlc_ship[0] + jlc_tax[0]);
        let jlc_high =
            round2(bom_total + jlc_pcb[1] + local_filament[1] + jlc_ship[1] + jlc_tax[1]);
        options.push(VendorQuoteOption {
            vendor: "JLCPCB (Manual ZIP Upload) + Local Bambu Print".to_string(),
            workflow: "manual_gerber_bom_cpl_upload".to_string(),
            quantity: qty,
            bom_parts_total_usd: round2(bom_total),
            pcb_and_assembly_usd_range: [round2(jlc_pcb[0]), round2(jlc_pcb[1])],
            enclosure_print_usd_range: local_filament,
            shipping_usd_range: jlc_ship,
            tax_uncertainty_usd_range: jlc_tax,
            landed_total_usd_range: [jlc_low, jlc_high],
            per_unit_landed_usd_range: [round2(jlc_low / f64::from(qty)), round2(jlc_high / f64::from(qty))],
            lead_time_days_range: [6, 12],
            manual_upload_ready: true,
            notes: "5-board minimum order quantity assumed for bare PCB; API access not required or invoked.".to_string(),
        });

        // Option 3: PCBWay manual upload (min 5 boards) + vendor 3D print comparison
        let pw_pcb = [5.0, 14.0 + 0.07 * area_cm2];
        let pw_print = [4.98 * f64::from(qty), 11.50 * f64::from(qty)];
        let pw_ship = [18.0, 32.0];
        let pw_tax = [
            round2((bom_total + pw_pcb[0]) * 0.06),
            round2((bom_total + pw_pcb[1] + pw_print[1] + pw_ship[1]) * 0.16),
        ];
        let pw_low = round2(bom_total + pw_pcb[0] + pw_print[0] + pw_ship[0] + pw_tax[0]);
        let pw_high = round2(bom_total + pw_pcb[1] + pw_print[1] + pw_ship[1] + pw_tax[1]);
        options.push(VendorQuoteOption {
            vendor: "PCBWay (Manual ZIP Upload incl. 3D Print)".to_string(),
            workflow: "manual_gerber_bom_cpl_3mf_upload".to_string(),
            quantity: qty,
            bom_parts_total_usd: round2(bom_total),
            pcb_and_assembly_usd_range: [round2(pw_pcb[0]), round2(pw_pcb[1])],
            enclosure_print_usd_range: [round2(pw_print[0]), round2(pw_print[1])],
            shipping_usd_range: pw_ship,
            tax_uncertainty_usd_range: pw_tax,
            landed_total_usd_range: [pw_low, pw_high],
            per_unit_landed_usd_range: [round2(pw_low / f64::from(qty)), round2(pw_high / f64::from(qty))],
            lead_time_days_range: [7, 14],
            manual_upload_ready: true,
            notes: "Promotional $5 PCB / $4.98 print base rates exclude shipping, tariffs, and assembly setup fees.".to_string(),
        });
    }

    report.assumptions.push(
        "Price reference date: 2026-12-24 (USD); offline estimate only (not a live binding quote)."
            .to_string(),
    );
    report.assumptions.push(
        "No files uploaded, no vendor accounts created, and no orders dispatched.".to_string(),
    );
    report.coverage_limits.push(
        "Stock availability and live tariff rates are unverified offline and expire rapidly."
            .to_string(),
    );

    report.data = serde_json::json!({
        "price_date": "2026-12-25",
        "currency": "USD",
        "is_live_quote": false,
        "board_area_cm2": round2(area_cm2),
        "moq_notes": moq_notes,
        "parts_availability": parts_availability,
        "options": options,
    });
    Ok(report)
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

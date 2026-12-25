use crate::bundle::run_export;
use crate::cad::sync_enclosure_report;
use crate::check::run_check;
use crate::doctor::run_doctor;
use crate::error::{MakeyError, MakeyResult};
use crate::estimate::run_estimate;
use crate::ledger::{apply_patch, inspect_project, preview_diff, undo_last};
use crate::plan::run_plan;
use crate::reconstruct::run_reconstruct;
use crate::sandbox::ProjectSandbox;
use crate::schema::{EvidenceReport, MANIFEST_FILENAME};
use crate::slicer::run_preview;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;

const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i64,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
}

/// Runs the bounded stdio MCP server strictly confined to `sandbox.root()`.
pub fn serve_stdio(
    sandbox: &ProjectSandbox,
    reader: impl Read,
    mut writer: impl Write,
) -> MakeyResult<()> {
    let buf_reader = BufReader::new(reader);
    for line_res in buf_reader.lines() {
        let line = line_res?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let err_resp = JsonRpcResponse {
                    jsonrpc: "2.0",
                    id: Value::Null,
                    result: None,
                    error: Some(JsonRpcError {
                        code: -32700,
                        message: format!("Parse error: {e}"),
                        data: None,
                    }),
                };
                writeln!(writer, "{}", serde_json::to_string(&err_resp)?)?;
                writer.flush()?;
                continue;
            }
        };

        // JSON-RPC notifications omit `id` and must not receive a response.
        let Some(id) = req.id else {
            continue;
        };

        let resp = match handle_request(sandbox, &req.method, &req.params) {
            Ok(result) => JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: Some(result),
                error: None,
            },
            Err(err) => JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: None,
                error: Some(err),
            },
        };
        writeln!(writer, "{}", serde_json::to_string(&resp)?)?;
        writer.flush()?;
    }
    Ok(())
}

fn handle_request(
    sandbox: &ProjectSandbox,
    method: &str,
    params: &Value,
) -> Result<Value, JsonRpcError> {
    match method {
        "initialize" => Ok(json!({
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {
                "tools": { "listChanged": false },
                "resources": { "subscribe": false, "listChanged": false }
            },
            "serverInfo": {
                "name": "makey-mcp",
                "version": env!("CARGO_PKG_VERSION")
            },
            "instructions": "Bounded offline hardware engineering workbench confined to project_root. No arbitrary shell, no purchases, no printer dispatch, and no silent overwrites."
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| JsonRpcError {
                    code: -32602,
                    message: "Missing tool 'name'".to_string(),
                    data: None,
                })?;
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            Ok(dispatch_tool(sandbox, name, &args))
        }
        "resources/list" => Ok(json!({
            "resources": [
                {
                    "uri": "makey://project/manifest",
                    "name": "Canonical Project Manifest",
                    "description": "Project constraints, parts, nets, mechanical specs, and artifact paths (makey.project.json).",
                    "mimeType": "application/json"
                }
            ]
        })),
        "resources/read" => {
            let uri = params
                .get("uri")
                .and_then(|v| v.as_str())
                .ok_or_else(|| JsonRpcError {
                    code: -32602,
                    message: "Missing resource 'uri'".to_string(),
                    data: None,
                })?;
            if uri != "makey://project/manifest" {
                return Err(JsonRpcError {
                    code: -32602,
                    message: format!("Unknown resource URI '{uri}'"),
                    data: None,
                });
            }
            let manifest_path = sandbox
                .resolve_existing(Path::new(MANIFEST_FILENAME))
                .map_err(|e| JsonRpcError {
                    code: -32000,
                    message: e.to_string(),
                    data: Some(json!({"code": e.code()})),
                })?;
            let txt = std::fs::read_to_string(&manifest_path).map_err(|e| JsonRpcError {
                code: -32000,
                message: e.to_string(),
                data: None,
            })?;
            Ok(json!({
                "contents": [{
                    "uri": uri,
                    "mimeType": "application/json",
                    "text": txt
                }]
            }))
        }
        _ => Err(JsonRpcError {
            code: -32601,
            message: format!("Method '{method}' not found"),
            data: None,
        }),
    }
}

fn dispatch_tool(sandbox: &ProjectSandbox, name: &str, args: &Value) -> Value {
    let outcome: MakeyResult<EvidenceReport> = match name {
        "makey_doctor" => Ok(run_doctor(sandbox.root())),
        "makey_inspect" => inspect_project(sandbox),
        "makey_plan" => run_plan(sandbox),
        "makey_diff" => match args.get("patch") {
            Some(patch) => preview_diff(sandbox, patch),
            None => Err(MakeyError::InvalidInput(
                "missing 'patch' object".to_string(),
            )),
        },
        "makey_apply" => {
            let expected = args.get("expected_revision").and_then(|v| v.as_u64());
            let patch = args.get("patch");
            match (expected, patch) {
                (Some(rev), Some(p)) => apply_patch(sandbox, rev, p),
                _ => Err(MakeyError::InvalidInput(
                    "requires 'expected_revision' (u64) and 'patch' (object)".to_string(),
                )),
            }
        }
        "makey_undo" => undo_last(sandbox),
        "makey_check" => run_check(sandbox),
        "makey_export" => {
            let out_dir = args
                .get("out_dir")
                .and_then(|v| v.as_str())
                .unwrap_or("bundle");
            run_export(sandbox, Path::new(out_dir))
        }
        "makey_estimate" => {
            let qty = args
                .get("quantity")
                .and_then(|v| v.as_u64())
                .unwrap_or(1)
                .min(u64::from(u32::MAX)) as u32;
            run_estimate(sandbox, qty)
        }
        "makey_preview" => {
            let printer = args
                .get("printer")
                .and_then(|v| v.as_str())
                .unwrap_or("Bambu Lab A1 mini");
            let material = args
                .get("material")
                .and_then(|v| v.as_str())
                .unwrap_or("Bambu PLA Matte");
            let layer = args
                .get("layer_height_mm")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.20);
            run_preview(sandbox, printer, material, layer)
        }
        "makey_sync_cad" => sync_enclosure_report(sandbox),
        "makey_reconstruct" => {
            let cap = args
                .get("capture_path")
                .and_then(|v| v.as_str())
                .unwrap_or("capture.json");
            let out_dir = args
                .get("out_dir")
                .and_then(|v| v.as_str())
                .unwrap_or("out");
            run_reconstruct(sandbox, Path::new(cap), Path::new(out_dir))
        }
        unknown => Err(MakeyError::InvalidInput(format!(
            "unknown tool '{unknown}'"
        ))),
    };

    match outcome {
        Ok(report) => {
            let text = serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string());
            let structured = serde_json::to_value(&report).unwrap_or(Value::Null);
            json!({
                "content": [{ "type": "text", "text": text }],
                "structuredContent": structured,
                "isError": !report.status.is_ok()
            })
        }
        Err(err) => {
            let payload = json!({
                "error": true,
                "code": err.code(),
                "message": err.to_string(),
            });
            let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string());
            json!({
                "content": [{ "type": "text", "text": text }],
                "structuredContent": payload,
                "isError": true
            })
        }
    }
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "makey_doctor",
            "description": "Probe optional external CAD/EDA/slicer tools on PATH without installing or contacting networks.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "makey_inspect",
            "description": "Read canonical makey.project.json and SHA-256 input hashes.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "makey_plan",
            "description": "Compare off-the-shelf dev-kit baseline vs custom carrier hardware options.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "makey_diff",
            "description": "Preview JSON merge patch changes to makey.project.json without modifying disk.",
            "inputSchema": {
                "type": "object",
                "required": ["patch"],
                "properties": { "patch": { "type": "object" } },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "makey_apply",
            "description": "Apply JSON merge patch with expected_revision check and snapshot backup for undo.",
            "inputSchema": {
                "type": "object",
                "required": ["expected_revision", "patch"],
                "properties": {
                    "expected_revision": { "type": "integer", "minimum": 1 },
                    "patch": { "type": "object" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "makey_undo",
            "description": "Restore previous manifest snapshot from .makey/history.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "makey_check",
            "description": "Run independent EDA parity/net-graph/footprint/rating, CAD mesh/port/keepout, and bundle freshness verification.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "makey_export",
            "description": "Verify design and package a deterministic fabrication ZIP bundle inside project_root.",
            "inputSchema": {
                "type": "object",
                "properties": { "out_dir": { "type": "string", "default": "bundle" } },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "makey_estimate",
            "description": "Estimate dated offline landed fabrication costs (No-PCB baseline, JLCPCB, PCBWay, local FDM). No uploads or orders.",
            "inputSchema": {
                "type": "object",
                "properties": { "quantity": { "type": "integer", "minimum": 1, "default": 1 } },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "makey_preview",
            "description": "Preview local slicing metrics (filament grams, layers, print minutes) without dispatching any print.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "printer": { "type": "string" },
                    "material": { "type": "string" },
                    "layer_height_mm": { "type": "number" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "makey_sync_cad",
            "description": "Regenerate synchronized .scad, .py, .stl, and .3mf enclosure files from makey.project.json.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        }),
        json!({
            "name": "makey_reconstruct",
            "description": "Run measured photo-to-CAD validation or dev-board variant swap guard inside project_root.",
            "inputSchema": {
                "type": "object",
                "required": ["capture_path"],
                "properties": {
                    "capture_path": { "type": "string" },
                    "out_dir": { "type": "string", "default": "out" }
                },
                "additionalProperties": false
            }
        }),
    ]
}

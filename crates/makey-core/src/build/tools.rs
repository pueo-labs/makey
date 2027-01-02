//! The idea-to-build tools offered over MCP.
use super::design::{self, BuildFile};
use super::library::{self, library};
use super::render::base64;
use super::{make, software};
use crate::error::{MakeyError, MakeyResult};
use crate::sandbox::ProjectSandbox;
use serde_json::{Value, json};
use std::path::Path;

const MAX_CODE_BYTES: usize = 256 * 1024;

/// Pictures an agent can look at, by the name it asks for.
const VIEWS: &[(&str, &str)] = &[
    ("case", "build/preview.png"),
    ("screen", "build/firmware/screen-1.png"),
    ("screen2", "build/firmware/screen-2.png"),
    ("screen3", "build/firmware/screen-3.png"),
    ("screen4", "build/firmware/screen-4.png"),
    ("screen5", "build/firmware/screen-5.png"),
    ("screen6", "build/firmware/screen-6.png"),
    ("screen7", "build/firmware/screen-7.png"),
    ("screen8", "build/firmware/screen-8.png"),
    ("carrier", "build/carrier/carrier.png"),
];

fn bad(m: &str) -> MakeyError {
    MakeyError::InvalidInput(m.into())
}

fn text(v: &Value, is_error: bool) -> Value {
    json!({
        "content": [{"type": "text", "text": serde_json::to_string_pretty(v).unwrap_or_default()}],
        "structuredContent": v,
        "isError": is_error
    })
}

/// None when `name` is not one of these tools.
pub fn call(sandbox: &ProjectSandbox, name: &str, args: &Value) -> Option<Value> {
    let result = match name {
        "makey_parts" => Ok(text(&library::list_parts(args["query"].as_str()), false)),
        "makey_design" => design(sandbox, args),
        "makey_code" => code(sandbox, args),
        "makey_make" => build(sandbox, args),
        "makey_view" => view(sandbox, args),
        _ => return None,
    };
    Some(result.unwrap_or_else(|e| {
        text(
            &json!({"error": true, "code": e.code(), "message": e.to_string()}),
            true,
        )
    }))
}

fn design(sandbox: &ProjectSandbox, args: &Value) -> MakeyResult<Value> {
    let save = args["save"].as_bool().unwrap_or(false);
    let file: BuildFile = match args.get("build") {
        Some(b) => serde_json::from_value(b.clone())
            .map_err(|e| MakeyError::InvalidInput(format!("build: {e}")))?,
        None if save => return Err(bad("save needs a build")),
        None => make::load(sandbox.root())?,
    };
    let mut v = make::preview(&file)?;
    if save {
        make::save(sandbox.root(), &file, true)?;
    }
    v["saved"] = json!(save);
    Ok(text(&v, false))
}

fn code(sandbox: &ProjectSandbox, args: &Value) -> MakeyResult<Value> {
    let d = design::resolve(library(), &make::load(sandbox.root())?)?;
    let name = make::your_code(&d);
    let path = sandbox.resolve(Path::new(name))?;
    let none = || bad("there is no program yet; run makey_make first");
    let Some(new) = args["program"].as_str() else {
        let program = std::fs::read_to_string(&path).map_err(|_| none())?;
        let parts = if d.board.is_pi() {
            software::part_docs(&d)
        } else {
            std::fs::read_to_string(sandbox.root().join("firmware/src/parts.h")).unwrap_or_default()
        };
        return Ok(text(
            &json!({"file": name, "program": program, "parts": parts}),
            false,
        ));
    };
    if new.len() > MAX_CODE_BYTES {
        return Err(bad("the program is over 256 KiB"));
    }
    if !path.is_file() {
        return Err(none());
    }
    make::write(&path, new.as_bytes())?;
    Ok(text(
        &json!({"saved": name, "next": "run makey_make to check it and run it with made-up readings"}),
        false,
    ))
}

fn build(sandbox: &ProjectSandbox, args: &Value) -> MakeyResult<Value> {
    let only: Vec<&str> = args["only"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let skip = |what: &str| !only.is_empty() && !only.contains(&what);
    let report = make::make(
        sandbox.root(),
        make::Options {
            skip_case: skip("case"),
            skip_firmware: skip("firmware"),
            skip_carrier: skip("carrier"),
            progress: false,
        },
    )?;
    Ok(text(
        &serde_json::to_value(&report)?,
        report.status == make::Status::Fail,
    ))
}

fn view(sandbox: &ProjectSandbox, args: &Value) -> MakeyResult<Value> {
    let what = args["what"].as_str().unwrap_or("case");
    let file = VIEWS
        .iter()
        .find(|v| v.0 == what)
        .map(|v| v.1)
        .ok_or_else(|| bad("what must be case, carrier, screen, or screen2 to screen8"))?;
    let path = sandbox
        .resolve_existing(Path::new(file))
        .map_err(|_| MakeyError::NotFound(format!("{file}; run makey_make first")))?;
    Ok(json!({
        "content": [{"type": "image", "mimeType": "image/png", "data": base64(&std::fs::read(path)?)}],
        "isError": false
    }))
}

pub fn definitions() -> Vec<Value> {
    let build_schema = json!({
        "type": "object",
        "required": ["name", "idea"],
        "additionalProperties": false,
        "properties": {
            "name": {"type": "string"},
            "idea": {"type": "string", "description": "What it should do, in the person's own words."},
            "board": {"type": "string", "description": "\"auto\" (the best ESP32) or a board id from makey_parts. A Raspberry Pi has to be asked for: pi-5 or pi-zero-2w."},
            "copies": {"type": "integer", "minimum": 1, "maximum": 50, "description": "How many to make. Each knows its number: `unit` in the program."},
            "parts": {"type": "array", "maxItems": 12, "description": "May be empty only when wireless is true.", "items": {
                "type": "object", "required": ["id", "part"], "additionalProperties": false,
                "properties": {
                    "id": {"type": "string", "description": "Name used in code, such as screen or door_button."},
                    "part": {"type": "string", "description": "A part from makey_parts."},
                    "count": {"type": "integer", "minimum": 1, "description": "Number of LEDs, for leds only."}
                }}},
            "case": {"type": "object", "additionalProperties": false, "properties": {
                "wall_mm": {"type": "number"},
                "printer_mm": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3,
                               "description": "Printer build volume."}}},
            "carrier": {"type": "string", "enum": ["auto", "none", "yes"]},
            "how_to_use": {"type": "array", "maxItems": 12, "items": {"type": "string"}, "description": "For the guide: where to put it and what each control does."},
            "wireless": {"type": "boolean", "description": "True if the program uses Wi-Fi or Bluetooth."}
        }
    });
    vec![
        json!({
            "name": "makey_parts",
            "title": "Find parts",
            "description": "List the sensors, screens, controls, outputs and controller boards a build can use, with prices. Start here when someone has an idea for a device.",
            "inputSchema": {"type": "object", "properties": {"query": {"type": "string", "description": "Words to look for, such as 'temperature screen'. Omit to list everything."}}, "additionalProperties": false}
        }),
        json!({
            "name": "makey_design",
            "title": "Design a build",
            "description": "Work out addresses, pins, power, cables, case size and cost for a build. Takes under a second and writes nothing unless save is true, which replaces makey.build.json. Without build, shows the saved one.",
            "inputSchema": {"type": "object", "properties": {"build": build_schema, "save": {"type": "boolean"}}, "additionalProperties": false}
        }),
        json!({
            "name": "makey_make",
            "title": "Build and check",
            "description": "Generate the case, program, carrier board and guide from makey.build.json, and check them with real CAD, compiler, emulator, slicer and KiCad. Replaces the build folder; never changes your program. Takes one to several minutes. Nothing is bought, printed or sent.",
            "inputSchema": {"type": "object", "properties": {"only": {"type": "array", "items": {"type": "string", "enum": ["case", "firmware", "carrier"]}, "description": "Limit to these while iterating. Finish with a full run."}}, "additionalProperties": false}
        }),
        json!({
            "name": "makey_code",
            "title": "Read or write the program",
            "description": "Without program, returns the program and what each part offers. With program, replaces it; run makey_make afterwards. It is C++ on ESP32 boards and Python on a Raspberry Pi.",
            "inputSchema": {"type": "object", "properties": {"program": {"type": "string"}}, "additionalProperties": false}
        }),
        json!({
            "name": "makey_view",
            "title": "Look at the build",
            "description": "Return a picture from the last build: the opened case, what the screen shows in the emulator, or the carrier board. Look before telling someone it is done.",
            "inputSchema": {"type": "object", "properties": {"what": {"type": "string", "enum": ["case", "screen", "screen2", "screen3", "screen4", "screen5", "screen6", "screen7", "screen8", "carrier"]}}, "additionalProperties": false}
        }),
    ]
}

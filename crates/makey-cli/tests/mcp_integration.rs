use makey_core::bundle::run_export;
use makey_core::sandbox::ProjectSandbox;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn copy_dir_all(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let ty = entry.file_type().unwrap();
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &dst.join(entry.file_name()));
        } else {
            std::fs::copy(entry.path(), dst.join(entry.file_name())).unwrap();
        }
    }
}

fn send_rpc(
    stdin: &mut impl Write,
    stdout: &mut BufReader<impl std::io::Read>,
    req: &Value,
) -> Value {
    writeln!(stdin, "{}", serde_json::to_string(req).unwrap()).unwrap();
    stdin.flush().unwrap();
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

#[test]
fn mcp_stdio_server_matches_cli_and_enforces_sandbox_and_revision_safety() {
    let src = repo_root().join("fixtures/fleet-lantern/custom-carrier");
    let ws_mcp = std::env::temp_dir().join("makey_mcp_test_ws");
    let ws_cli = std::env::temp_dir().join("makey_cli_parity_ws");
    let _ = std::fs::remove_dir_all(&ws_mcp);
    let _ = std::fs::remove_dir_all(&ws_cli);
    copy_dir_all(&src, &ws_mcp);
    copy_dir_all(&src, &ws_cli);

    let bin = env!("CARGO_BIN_EXE_makey");
    let mut child = Command::new(bin)
        .args(["--project-root", ws_mcp.to_str().unwrap(), "mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    // 1) initialize + notification + tools/list
    let init_resp = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": { "name": "test", "version": "0.1" } }
        }),
    );
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "makey-mcp");

    writeln!(
        stdin,
        "{}",
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
    )
    .unwrap();
    stdin.flush().unwrap();

    let list_resp = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
    );
    let tool_names: BTreeSet<String> = list_resp["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    assert!(tool_names.contains("makey_check"));
    assert!(tool_names.contains("makey_export"));
    assert!(
        !tool_names
            .iter()
            .any(|n| n.contains("shell") || n.contains("purchase") || n.contains("order"))
    );

    // 2) makey_check finds no errors, and says what KiCad and a printer would
    let check_resp = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "makey_check", "arguments": {} }
        }),
    );
    assert_eq!(check_resp["result"]["isError"], false);
    let report = &check_resp["result"]["structuredContent"];
    assert_eq!(report["status"], "warn");
    let found: BTreeSet<(&str, &str)> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] != "info")
        .map(|d| (d["severity"].as_str().unwrap(), d["code"].as_str().unwrap()))
        .collect();
    assert_eq!(
        found,
        BTreeSet::from([
            ("warn", "CAD_ENCLOSURE_CANNOT_OPEN"),
            ("warn", "EDA_NOT_LOADABLE_IN_KICAD")
        ])
    );

    // 3) CLI vs MCP export ZIP SHA-256 bit-for-bit parity!
    let mcp_export = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "makey_export", "arguments": { "out_dir": "mcp_bundle" } }
        }),
    );
    assert_eq!(mcp_export["result"]["isError"], false);
    let mcp_sha = mcp_export["result"]["structuredContent"]["data"]["zip_sha256"]
        .as_str()
        .unwrap();

    let cli_sb = ProjectSandbox::new(&ws_cli).unwrap();
    let cli_export = run_export(&cli_sb, Path::new("cli_bundle")).unwrap();
    let cli_sha = cli_export.data["zip_sha256"].as_str().unwrap();
    assert_eq!(
        mcp_sha, cli_sha,
        "MCP and CLI must produce identical ZIP SHA-256"
    );

    // 4) Scope escape refused with SCOPE_VIOLATION
    let esc_resp = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": { "name": "makey_export", "arguments": { "out_dir": "../escape_outside" } }
        }),
    );
    assert_eq!(esc_resp["result"]["isError"], true);
    assert_eq!(
        esc_resp["result"]["structuredContent"]["code"],
        "SCOPE_VIOLATION"
    );

    // 5) Revision conflict + valid apply + undo
    let conflict_resp = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": { "name": "makey_apply", "arguments": { "expected_revision": 99, "patch": { "name": "Bad" } } }
        }),
    );
    assert_eq!(conflict_resp["result"]["isError"], true);
    assert_eq!(
        conflict_resp["result"]["structuredContent"]["code"],
        "REVISION_CONFLICT"
    );

    let apply_resp = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": { "name": "makey_apply", "arguments": { "expected_revision": 1, "patch": { "name": "MCP Updated" } } }
        }),
    );
    assert_eq!(apply_resp["result"]["isError"], false);
    assert_eq!(
        apply_resp["result"]["structuredContent"]["project_revision"],
        2
    );

    let undo_resp = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "tools/call",
            "params": { "name": "makey_undo", "arguments": {} }
        }),
    );
    assert_eq!(undo_resp["result"]["isError"], false);
    assert_eq!(
        undo_resp["result"]["structuredContent"]["project_revision"],
        1
    );

    // 6) resources/list + resources/read
    let res_read = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "resources/read",
            "params": { "uri": "makey://project/manifest" }
        }),
    );
    let manifest_txt = res_read["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(manifest_txt.contains("fleet-lantern-carrier"));

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success());

    let _ = std::fs::remove_dir_all(&ws_mcp);
    let _ = std::fs::remove_dir_all(&ws_cli);
}

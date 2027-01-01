//! Drives the idea-to-build tools over MCP, without needing CAD or KiCad.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    id: u64,
}

impl Server {
    fn start(root: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_makey"))
            .arg("--project-root")
            .arg(root)
            .arg("mcp")
            // No tools installed: every step that needs one must say so.
            .env("MAKEY_TOOLS_DIR", root.join("no-tools"))
            .env("PATH", "")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            stdin: child.stdin.take().unwrap(),
            stdout: BufReader::new(child.stdout.take().unwrap()),
            child,
            id: 0,
        }
    }

    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let req = json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params});
        writeln!(self.stdin, "{req}").unwrap();
        self.stdin.flush().unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, name: &str, args: Value) -> Value {
        self.rpc("tools/call", json!({"name": name, "arguments": args}))["result"].clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn workspace(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn sample() -> Value {
    json!({
        "name": "Window Minder",
        "idea": "Tells me when to open a window",
        "parts": [{"id": "screen", "part": "oled-1.3"}, {"id": "air", "part": "co2"}]
    })
}

#[test]
fn versions_are_negotiated_and_tools_are_labelled() {
    let mut s = Server::start(&workspace("mcp_negotiate"));
    for (ask, get) in [
        ("2025-11-25", "2025-11-25"),
        ("2024-11-05", "2024-11-05"),
        ("1999-01-01", "2025-11-25"),
    ] {
        let r = s.rpc(
            "initialize",
            json!({"protocolVersion": ask, "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}),
        );
        assert_eq!(r["result"]["protocolVersion"], get);
    }
    let r = s.rpc("tools/list", json!({}));
    let tools = r["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 18);
    for t in tools {
        let a = &t["annotations"];
        // A tool is read-only or it is not; it cannot also replace files.
        assert!(a["readOnlyHint"].is_boolean(), "{t}");
        assert!(
            a["readOnlyHint"] != true || a["destructiveHint"] == false,
            "{t}"
        );
        assert_eq!(a["openWorldHint"], t["name"] == "makey_make");
    }
}

#[test]
fn an_idea_can_be_planned_saved_and_built_over_mcp() {
    let root = workspace("mcp_build");
    let mut s = Server::start(&root);

    let parts = s.call("makey_parts", json!({"query": "co2"}));
    assert!(parts.to_string().contains("co2"));

    // Planning alone writes nothing.
    let plan = s.call("makey_design", json!({"build": sample()}));
    assert_eq!(plan["isError"], false, "{plan}");
    assert!(!root.join("makey.build.json").exists());

    let bad = s.call("makey_design", json!({"build": {"name": "x", "idea": "", "parts": [{"id": "a", "part": "laser"}]}, "save": true}));
    assert_eq!(bad["isError"], true);
    assert!(!root.join("makey.build.json").exists());

    // Code can only be written after a project exists.
    let early = s.call("makey_code", json!({"app_cpp": "void app_loop() {}"}));
    assert_eq!(early["isError"], true);

    let saved = s.call("makey_design", json!({"build": sample(), "save": true}));
    assert_eq!(saved["isError"], false, "{saved}");
    assert!(root.join("makey.build.json").exists());

    // With no tools installed nothing may be reported as ready.
    let made = s.call("makey_make", json!({}));
    let report: Value = serde_json::from_str(made["content"][0]["text"].as_str().unwrap()).unwrap();
    for (what, ready) in report["ready"].as_object().unwrap() {
        assert_ne!(ready, true, "{what} claimed ready without tools: {report}");
    }

    // Changing the parts refreshes the untouched starter program, and clears
    // results that belonged to the old design.
    let app = root.join("firmware/src/app.cpp");
    assert!(!std::fs::read_to_string(&app).unwrap().contains("dial"));
    std::fs::create_dir_all(root.join("build/case")).unwrap();
    std::fs::write(root.join("build/case/old.stl"), "x").unwrap();
    s.call("makey_make", json!({"only": ["firmware"]}));
    assert!(
        root.join("build/case/old.stl").exists(),
        "skipped results stay"
    );
    let mut more = sample();
    more["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "dial", "part": "knob"}));
    s.call("makey_design", json!({"build": more, "save": true}));
    s.call("makey_make", json!({"only": ["firmware"]}));
    assert!(
        !root.join("build/case/old.stl").exists(),
        "old design's results go"
    );
    assert!(std::fs::read_to_string(&app).unwrap().contains("dial"));

    let none = s.call("makey_parts", json!({"query": "zzzz"}));
    assert!(
        none["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("\"nothing_matched\": true")
            || none["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("\"nothing_matched\":true")
    );

    let mine = "#include \"parts.h\"\nvoid app_setup() {}\nvoid app_loop() {}\n";
    let wrote = s.call("makey_code", json!({"app_cpp": mine}));
    assert_eq!(wrote["isError"], false, "{wrote}");
    s.call("makey_make", json!({"only": ["firmware"]}));
    let kept = std::fs::read_to_string(root.join("firmware/src/app.cpp")).unwrap();
    assert_eq!(kept, mine, "make must never replace the person's code");

    let view = s.call("makey_view", json!({"what": "../../etc/passwd"}));
    assert_eq!(view["isError"], true);
}

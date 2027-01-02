//! Finds and runs the external tools. Makey never installs or downloads
//! anything here; `scripts/setup-tools.sh` does that when the user runs it.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const TOOLS: &[(&str, &str)] = &[
    ("cad-python", "case CAD (Python with build123d)"),
    ("pio", "firmware compiler (PlatformIO)"),
    ("qemu-esp", "ESP32 emulator for the boot test"),
    ("pi-python", "test run for Raspberry Pi programs"),
    ("prusa-slicer", "slicer for print time and printability"),
    ("kicad-cli", "circuit board checks and fabrication files"),
    ("kicad-python", "KiCad's Python for board routing exchange"),
    ("freerouting", "automatic circuit board router"),
];

pub fn tools_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MAKEY_TOOLS_DIR") {
        return Some(PathBuf::from(p));
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    Some(PathBuf::from(home).join(".local/share/makey/bin"))
}

pub fn find(name: &str) -> Option<PathBuf> {
    let exe = |dir: &Path| {
        [
            name.to_string(),
            format!("{name}.exe"),
            format!("{name}.cmd"),
        ]
        .iter()
        .map(|n| dir.join(n))
        .find(|p| p.is_file())
    };
    if let Some(p) = tools_dir().and_then(|d| exe(&d)) {
        return Some(p);
    }
    // These names only exist as Makey shims.
    if matches!(
        name,
        "cad-python" | "kicad-python" | "qemu-esp" | "pi-python"
    ) {
        return None;
    }
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|d| exe(&d))
}

pub struct Run {
    pub ok: bool,
    pub output: String,
    pub timed_out: bool,
}

impl Run {
    pub fn tail(&self, lines: usize) -> String {
        let all: Vec<&str> = self
            .output
            .lines()
            .filter(|l| !l.trim().is_empty())
            .collect();
        all[all.len().saturating_sub(lines)..].join("\n")
    }
}

/// Runs a tool inside `dir` with a time limit. Arguments are passed directly,
/// never through a shell. Stops early once `until` accepts the output.
pub fn run(
    tool: &Path,
    args: &[&str],
    dir: &Path,
    limit: Duration,
    until: Option<&dyn Fn(&str) -> bool>,
) -> Run {
    run_command(Command::new(tool).args(args).current_dir(dir), limit, until)
}

/// Like `run`, for a program a person wrote. It gets none of this computer's
/// environment variables, which often hold keys, and `dir` as its home.
pub fn run_clean(tool: &Path, args: &[&str], dir: &Path, limit: Duration) -> Run {
    let mut command = Command::new(tool);
    command
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "C.UTF-8")
        .env("HOME", dir)
        .env("TMPDIR", dir);
    run_command(&mut command, limit, None)
}

fn run_command(
    command: &mut Command,
    limit: Duration,
    until: Option<&dyn Fn(&str) -> bool>,
) -> Run {
    let tool = PathBuf::from(command.get_program());
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            return Run {
                ok: false,
                output: format!("could not start {}: {e}", tool.display()),
                timed_out: false,
            };
        }
    };
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let mut readers = Vec::new();
    let pipes: [Option<Box<dyn Read + Send>>; 2] = [
        child.stdout.take().map(|s| Box::new(s) as _),
        child.stderr.take().map(|s| Box::new(s) as _),
    ];
    for mut p in pipes.into_iter().flatten() {
        let tx = tx.clone();
        readers.push(std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = p.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        }));
    }
    drop(tx);
    const KEEP: usize = 4 * 1024 * 1024;
    let start = Instant::now();
    let mut out: Vec<u8> = Vec::new();
    let (mut timed_out, mut matched) = (false, false);
    let status = loop {
        while let Ok(chunk) = rx.try_recv() {
            if out.len() < KEEP {
                out.extend(chunk);
            }
        }
        if until.is_some_and(|u| u(&String::from_utf8_lossy(&out))) {
            matched = true;
            let _ = child.kill();
            break child.wait().ok();
        }
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() > limit => {
                timed_out = true;
                let _ = child.kill();
                break child.wait().ok();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => break None,
        }
    };
    // Collect what is left, without waiting on a grandchild that kept the pipe.
    while let Ok(chunk) = rx.recv_timeout(Duration::from_millis(300)) {
        if out.len() < KEEP {
            out.extend(chunk);
        }
    }
    let output = String::from_utf8_lossy(&out).into_owned();
    let matched = matched || until.is_some_and(|u| u(&output));
    Run {
        ok: matched || (until.is_none() && !timed_out && status.is_some_and(|s| s.success())),
        output,
        timed_out,
    }
}

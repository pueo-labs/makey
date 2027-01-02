//! Writes and checks the Raspberry Pi program for a build file, without the rest
//! of `makey make`. Used by `scripts/check-pi-drivers.sh`.
//!
//!   cargo run -p makey-core --example pi_software -- makey.build.json OUT_FOLDER
use makey_core::build::{design, library::library, make::Status, software};
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, out] = args.as_slice() else {
        return Err("usage: pi_software BUILD_FILE OUT_FOLDER".into());
    };
    let d = design::resolve(
        library(),
        &serde_json::from_str(&std::fs::read_to_string(file)?)?,
    )?;
    let out = Path::new(out);
    std::fs::create_dir_all(out)?;
    software::write_sources(&d, out)?;
    let r = software::make_software(&d, out, &out.join("build"))?;
    for c in &r.checks {
        println!("{:?} {}: {}", c.status, c.id, c.summary);
        for line in &c.details {
            println!("    {line}");
        }
    }
    for (name, _) in &r.screens {
        println!("screen {name}");
    }
    if r.checks.iter().any(|c| c.status == Status::Fail) {
        std::process::exit(1);
    }
    Ok(())
}

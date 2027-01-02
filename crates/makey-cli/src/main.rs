use clap::{Parser, Subcommand, ValueEnum};
use makey_core::bench::{
    AgentRunTranscript, grade_agent_workspace, list_benchmark_tasks_report, run_benchmark_suite,
};
use makey_core::build::{library, make};
use makey_core::bundle::run_export;
use makey_core::cad::sync_enclosure_report;
use makey_core::catalog::run_catalog;
use makey_core::check::run_check;
use makey_core::doctor::run_doctor;
use makey_core::estimate::run_estimate;
use makey_core::init::{ProjectTemplate, init_project};
use makey_core::ledger::{apply_patch, inspect_project, preview_diff, undo_last};
use makey_core::mcp::serve_stdio;
use makey_core::plan::run_plan;
use makey_core::reconstruct::run_reconstruct;
use makey_core::sandbox::ProjectSandbox;
use makey_core::schema::EvidenceReport;
use makey_core::slicer::run_preview;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "makey", version, about = "Idea-to-fabrication workbench CLI")]
struct Cli {
    #[arg(long, global = true, default_value = ".")]
    project_root: PathBuf,

    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
enum TemplateArg {
    FleetLanternBaseline,
    FleetLanternCarrier,
    Tier2DeskConsole,
}

#[derive(Subcommand)]
enum Commands {
    /// List the parts an idea can be built from. Words filter the list.
    Parts { query: Vec<String> },
    /// Start a project: writes makey.build.json from an idea and a list of parts.
    New {
        /// What to call it.
        name: String,
        /// What it should do, in your own words.
        #[arg(long, default_value = "")]
        idea: String,
        /// Part to include, as `part`, `id=part` or `id=part:count`. Repeat for more.
        #[arg(long = "with")]
        with: Vec<String>,
        /// Controller to use. `makey parts` lists them.
        #[arg(long, default_value = "auto")]
        board: String,
        /// How many to make, for things that work as a group.
        #[arg(long, default_value_t = 1)]
        copies: u32,
    },
    /// Build everything from makey.build.json and check it with real tools.
    Make {
        /// Show the design, shopping list and cost without writing files.
        #[arg(long)]
        plan: bool,
        #[arg(long)]
        skip_case: bool,
        #[arg(long)]
        skip_firmware: bool,
        #[arg(long)]
        skip_carrier: bool,
    },
    /// Probe optional external EDA/CAD/slicer tools without installing anything.
    Doctor,
    /// List verified development board profiles (embedded + optional project catalog/boards.json).
    Catalog,
    /// Initialize a canonical makey.project.json project from a template.
    Init {
        #[arg(long, value_enum, default_value_t = TemplateArg::FleetLanternBaseline)]
        template: TemplateArg,
        #[arg(long, default_value = "Fleet Status Lantern")]
        name: String,
    },
    /// Inspect project manifest and SHA-256 input digests.
    Inspect,
    /// Compare off-the-shelf baseline vs custom carrier architectures.
    Plan,
    /// Preview a JSON merge patch against makey.project.json without modifying disk.
    Diff {
        #[arg(long)]
        patch_json: String,
    },
    /// Apply a JSON merge patch with expected revision check and undo snapshot.
    Apply {
        #[arg(long)]
        expected_revision: u64,
        #[arg(long)]
        patch_json: String,
    },
    /// Undo the latest manifest change using .makey/history snapshot.
    Undo,
    /// Run independent offline verification across BOM, EDA, CAD meshes, and bundle freshness.
    Check,
    /// Build a deterministic traceable fabrication ZIP bundle inside project root.
    Export {
        #[arg(long, default_value = "bundle")]
        out: PathBuf,
    },
    /// Estimate dated offline landed fabrication costs across baseline, JLCPCB, PCBWay, and local print.
    Estimate {
        #[arg(long, default_value_t = 1)]
        quantity: u32,
    },
    /// Preview local slicing estimate (volume, filament grams, layers, print duration).
    Preview {
        #[arg(long, default_value = "Bambu Lab A1 mini")]
        printer: String,
        #[arg(long, default_value = "Bambu PLA Matte")]
        material: String,
        #[arg(long, default_value_t = 0.20)]
        layer_height_mm: f64,
    },
    /// Regenerate synchronized .scad, .py, .stl, and .3mf enclosure files from manifest.
    SyncCad,
    /// Reconstruct measured object or verify dev-board variant alignment against capture.json.
    Reconstruct {
        #[arg(long, default_value = "capture.json")]
        capture: PathBuf,
        #[arg(long, default_value = "out")]
        out: PathBuf,
    },
    /// Run bounded JSON-RPC stdio MCP server scoped strictly to --project-root.
    Mcp,
    /// Run the frozen two-tier offline benchmark suite, list tasks, or grade an agent workspace.
    Bench {
        #[arg(long, default_value = "makey-deterministic-cli")]
        harness: String,
        #[arg(long, default_value = "human-authored-deterministic-baseline")]
        model: String,
        #[arg(long)]
        out_md: Option<PathBuf>,
        #[arg(long)]
        list_tasks: bool,
        #[arg(long)]
        grade_task: Option<String>,
        #[arg(long)]
        candidate_dir: Option<PathBuf>,
        #[arg(long)]
        transcript: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if matches!(cli.command, Commands::Mcp) {
        let code = match ProjectSandbox::new(&cli.project_root).and_then(|sb| {
            let stdin = std::io::stdin();
            let stdout = std::io::stdout();
            serve_stdio(&sb, stdin.lock(), stdout.lock())
        }) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("MCP server error [{}]: {}", err.code(), err);
                ExitCode::from(1)
            }
        };
        return code;
    }

    if let Some(result) = build_command(&cli) {
        return result.unwrap_or_else(|err| fail(&cli, &err));
    }

    match execute(&cli) {
        Ok(report) => {
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string())
                );
            } else {
                print_human(&report);
            }
            if report.status.is_ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
        Err(err) => fail(&cli, &err),
    }
}

fn fail(cli: &Cli, err: &makey_core::error::MakeyError) -> ExitCode {
    if cli.json {
        print_json(&serde_json::json!({
            "error": true,
            "code": err.code(),
            "message": err.to_string(),
        }));
    } else {
        eprintln!("Error: {err}");
    }
    ExitCode::from(1)
}

fn print_json(value: &impl serde::Serialize) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_string())
    );
}

/// The idea-to-build commands. Exit codes: 0 all checks passed, 2 a check
/// failed or could not run, 1 the request itself was wrong.
fn build_command(cli: &Cli) -> Option<makey_core::error::MakeyResult<ExitCode>> {
    match &cli.command {
        Commands::Parts { query } => {
            // `makey parts | head` closes the pipe early; that is not an error.
            let mut out = std::io::stdout().lock();
            let v = library::list_parts(Some(&query.join(" ")));
            if cli.json {
                print_json(&v);
            } else {
                if v["nothing_matched"] == true {
                    let _ = writeln!(out, "Nothing matches that. Every part:");
                }
                for p in v["parts"].as_array().into_iter().flatten() {
                    let _ = writeln!(
                        out,
                        "{:<9} {:>6}  {}{}",
                        p["part"].as_str().unwrap_or(""),
                        p["price_usd"]
                            .as_f64()
                            .map_or(String::new(), |x| format!("${x:.2}")),
                        p["does"].as_str().unwrap_or(""),
                        if p["in_stock"] == false {
                            " (out of stock)"
                        } else {
                            ""
                        }
                    );
                }
                let _ = writeln!(
                    out,
                    "Prices and stock from {}.",
                    v["catalog_date"].as_str().unwrap_or("?")
                );
            }
            Some(Ok(ExitCode::SUCCESS))
        }
        Commands::New {
            name,
            idea,
            with,
            board,
            copies,
        } => Some(
            make::new_project(&cli.project_root, name, idea, with, board, *copies).map(|path| {
                if cli.json {
                    print_json(&serde_json::json!({"created": path}));
                } else {
                    println!(
                        "Created {}. Next: makey make --plan, then makey make",
                        path.display()
                    );
                }
                ExitCode::SUCCESS
            }),
        ),
        Commands::Make { plan: true, .. } => Some(
            make::load(&cli.project_root)
                .and_then(|f| make::preview(&f))
                .map(|v| {
                    if cli.json {
                        print_json(&v);
                    } else {
                        print_plan(&v);
                    }
                    ExitCode::SUCCESS
                }),
        ),
        Commands::Make {
            skip_case,
            skip_firmware,
            skip_carrier,
            ..
        } => {
            let opts = make::Options {
                skip_case: *skip_case,
                skip_firmware: *skip_firmware,
                skip_carrier: *skip_carrier,
                progress: !cli.json,
            };
            let firmware = cli.project_root.join("firmware");
            if !cli.json && !skip_firmware && firmware.exists() && !firmware.join(".pio").exists() {
                eprintln!("The first firmware build of a project takes a few minutes.");
            }
            Some(make::make(&cli.project_root, opts).map(|r| {
                if cli.json {
                    print_json(&r);
                } else {
                    print_build(&r);
                }
                if r.status == make::Status::Pass {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(2)
                }
            }))
        }
        _ => None,
    }
}

fn print_plan(v: &serde_json::Value) {
    println!(
        "{} on {}",
        v["name"].as_str().unwrap_or(""),
        v["board"].as_str().unwrap_or("")
    );
    for p in v["parts"].as_array().into_iter().flatten() {
        let place = p["address"].as_str().map_or_else(
            || {
                p["pins"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(k, w)| format!("{k}={}", w.as_str().unwrap_or("?")))
                    .collect::<Vec<_>>()
                    .join(" ")
            },
            |a| format!("I2C {a}"),
        );
        println!(
            "  {:<12} {:<12} {place}",
            p["id"].as_str().unwrap_or(""),
            p["part"].as_str().unwrap_or("")
        );
        if let Some(first) = p["do_first"].as_str() {
            println!("    ! {first}");
        }
    }
    println!(
        "  power {} of {} mA; priced parts ${:.2}; case {} mm",
        v["power"]["total_ma"],
        v["power"]["budget_ma"],
        v["shopping"]["priced_total_usd"].as_f64().unwrap_or(0.0),
        v["case_mm"]
            .as_array()
            .into_iter()
            .flatten()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" x ")
    );
    let n = v["cables"].as_array().map_or(0, Vec::len);
    if v["parts"].as_array().is_some_and(|p| !p.is_empty()) {
        println!(
            "  joined by {n} plug-in cable{}{}",
            if n == 1 { "" } else { "s" },
            if v["carrier_pcb"] == true {
                "; needs soldering and a custom circuit board (or set carrier to none and solder wires)"
            } else if v["parts"].to_string().contains("\"SIG\"") {
                "; needs wires soldered to the controller"
            } else if v["parts"]
                .as_array()
                .is_some_and(|ps| ps.iter().any(|p| p["do_first"].is_string()))
            {
                "; small solder jumpers needed, see above"
            } else {
                "; no soldering"
            }
        );
    }
    for n in v["notes"].as_array().into_iter().flatten() {
        println!("  note: {}", n.as_str().unwrap_or(""));
    }
}

fn print_build(r: &make::Report) {
    for c in &r.checks {
        let word = match c.status {
            make::Status::Pass => "ok  ",
            make::Status::Fail => "FAIL",
            make::Status::Skipped => "skip",
        };
        println!("{word} {}", c.summary);
        for d in &c.details {
            println!("       {d}");
        }
    }
    for (name, file) in &r.screens {
        println!("look {file} ({name})");
    }
    for n in &r.notes {
        println!("note {n}");
    }
    for (what, yes) in &r.ready {
        println!(
            "checks passed {}: {}",
            what.replace('_', " "),
            if *yes { "yes" } else { "no" }
        );
    }
    println!("These are computer checks. Nobody has built this design yet.");
    println!("Open {}", r.files["guide"]);
}

fn execute(cli: &Cli) -> makey_core::error::MakeyResult<EvidenceReport> {
    match &cli.command {
        Commands::Doctor => Ok(run_doctor(&cli.project_root)),
        Commands::Catalog => {
            let sandbox = ProjectSandbox::new(&cli.project_root)?;
            run_catalog(&sandbox)
        }
        Commands::Init { template, name } => {
            let tpl = match template {
                TemplateArg::FleetLanternBaseline => ProjectTemplate::FleetLanternBaseline,
                TemplateArg::FleetLanternCarrier => ProjectTemplate::FleetLanternCarrier,
                TemplateArg::Tier2DeskConsole => ProjectTemplate::Tier2DeskConsole,
            };
            init_project(&cli.project_root, tpl, name)
        }
        Commands::Inspect => {
            let sandbox = ProjectSandbox::new(&cli.project_root)?;
            inspect_project(&sandbox)
        }
        Commands::Plan => {
            let sandbox = ProjectSandbox::new(&cli.project_root)?;
            run_plan(&sandbox)
        }
        Commands::Diff { patch_json } => {
            let sandbox = ProjectSandbox::new(&cli.project_root)?;
            let patch: serde_json::Value = serde_json::from_str(patch_json)?;
            preview_diff(&sandbox, &patch)
        }
        Commands::Apply {
            expected_revision,
            patch_json,
        } => {
            let sandbox = ProjectSandbox::new(&cli.project_root)?;
            let patch: serde_json::Value = serde_json::from_str(patch_json)?;
            apply_patch(&sandbox, *expected_revision, &patch)
        }
        Commands::Undo => {
            let sandbox = ProjectSandbox::new(&cli.project_root)?;
            undo_last(&sandbox)
        }
        Commands::Check => {
            let sandbox = ProjectSandbox::new(&cli.project_root)?;
            run_check(&sandbox)
        }
        Commands::Export { out } => {
            let sandbox = ProjectSandbox::new(&cli.project_root)?;
            run_export(&sandbox, out)
        }
        Commands::Estimate { quantity } => {
            let sandbox = ProjectSandbox::new(&cli.project_root)?;
            run_estimate(&sandbox, *quantity)
        }
        Commands::Preview {
            printer,
            material,
            layer_height_mm,
        } => {
            let sandbox = ProjectSandbox::new(&cli.project_root)?;
            run_preview(&sandbox, printer, material, *layer_height_mm)
        }
        Commands::SyncCad => {
            let sandbox = ProjectSandbox::new(&cli.project_root)?;
            sync_enclosure_report(&sandbox)
        }
        Commands::Reconstruct { capture, out } => {
            let sandbox = ProjectSandbox::new(&cli.project_root)?;
            run_reconstruct(&sandbox, capture, out)
        }
        Commands::Mcp | Commands::Parts { .. } | Commands::New { .. } | Commands::Make { .. } => {
            unreachable!("handled directly in main")
        }
        Commands::Bench {
            harness,
            model,
            out_md,
            list_tasks,
            grade_task,
            candidate_dir,
            transcript,
        } => {
            let sandbox = ProjectSandbox::new(&cli.project_root)?;
            if *list_tasks {
                Ok(list_benchmark_tasks_report(&sandbox))
            } else if let Some(task_id) = grade_task {
                let cdir = candidate_dir.as_deref().ok_or_else(|| {
                    makey_core::error::MakeyError::InvalidInput(
                        "--grade-task requires --candidate-dir <path>".to_string(),
                    )
                })?;
                let parsed_tr: Option<AgentRunTranscript> = match transcript {
                    Some(tr_path) => {
                        let bytes = std::fs::read(tr_path)?;
                        Some(serde_json::from_slice(&bytes)?)
                    }
                    None => None,
                };
                grade_agent_workspace(&sandbox, task_id, cdir, parsed_tr.as_ref())
            } else {
                run_benchmark_suite(&sandbox, harness, model, out_md.as_deref())
            }
        }
    }
}

fn print_human(report: &EvidenceReport) {
    println!(
        "[makey {}] status={:?} revision={} root={}",
        report.command, report.status, report.project_revision, report.project_root
    );
    for d in &report.diagnostics {
        println!(
            "  - {:?} [{}] ({}): {}",
            d.severity, d.code, d.design_object, d.message
        );
    }
    for limit in &report.coverage_limits {
        println!("  * coverage_limit: {}", limit);
    }
}

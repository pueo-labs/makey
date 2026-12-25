use clap::{Parser, Subcommand, ValueEnum};
use makey_core::doctor::run_doctor;
use makey_core::init::{ProjectTemplate, init_project};
use makey_core::ledger::{apply_patch, inspect_project, preview_diff, undo_last};
use makey_core::plan::run_plan;
use makey_core::sandbox::ProjectSandbox;
use makey_core::schema::EvidenceReport;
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
}

#[derive(Subcommand)]
enum Commands {
    /// Probe optional external EDA/CAD/slicer tools without installing anything.
    Doctor,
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
}

fn main() -> ExitCode {
    let cli = Cli::parse();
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
        Err(err) => {
            if cli.json {
                let payload = serde_json::json!({
                    "error": true,
                    "code": err.code(),
                    "message": err.to_string(),
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string())
                );
            } else {
                eprintln!("Error [{}]: {}", err.code(), err);
            }
            ExitCode::from(1)
        }
    }
}

fn execute(cli: &Cli) -> makey_core::error::MakeyResult<EvidenceReport> {
    match &cli.command {
        Commands::Doctor => Ok(run_doctor(&cli.project_root)),
        Commands::Init { template, name } => {
            let tpl = match template {
                TemplateArg::FleetLanternBaseline => ProjectTemplate::FleetLanternBaseline,
                TemplateArg::FleetLanternCarrier => ProjectTemplate::FleetLanternCarrier,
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

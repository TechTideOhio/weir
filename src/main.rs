#![forbid(unsafe_code)]

use clap::{Args, Parser, Subcommand};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use weir::ci_template::generate_ci_workflow;
use weir::envelope::HarnessEnvelope;
use weir::gate::evaluate_gate;
use weir::ingest::EvalDataset;
use weir::lockfile::WeirLockfile;
use weir::repo_audit::audit_repository;
use weir::report::{generate_markdown_summary, generate_mermaid_diagram, generate_otel_spans};
use weir::spec::WeirSpec;
use weir::trigger::{check_triggers, get_git_changed_files, read_files_from_list};

#[derive(Parser, Debug)]
#[command(
    name = "weir",
    about = "TideOS Eval Kit (Tool 12): CI deployment regression gate with per-category thresholds, trigger path detection, and PR reporting",
    version
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    #[command(about = "Initialize a starter weir.toml specification and baseline fixtures")]
    Init(InitArgs),

    #[command(about = "Check if changed PR files trigger evaluation paths")]
    Changed(ChangedArgs),

    #[command(
        about = "Evaluate candidate results against baseline with per-category regression thresholds"
    )]
    Gate(GateArgs),

    #[command(about = "Ratchet candidate results as the new baseline and generate lockfile")]
    Baseline(BaselineArgs),

    #[command(
        about = "Render evaluation gate report in terminal table, Markdown, or Mermaid format"
    )]
    Report(ReportArgs),

    #[command(about = "Emit standard GitHub Actions CI regression gate workflow template")]
    CiTemplate(CiTemplateArgs),

    #[command(about = "Generate a sha256-framed-v1 cryptographic lockfile")]
    Lock(LockArgs),

    #[command(about = "Verify lockfile cryptographic integrity against spec and baseline files")]
    Verify(VerifyArgs),

    #[command(
        about = "Audit repository for Soft Factory hygiene, OSS governance, and zero em-dash compliance"
    )]
    Audit(AuditArgs),
}

#[derive(Args, Debug)]
pub struct InitArgs {
    #[arg(short, long, default_value = "weir.toml")]
    pub output: PathBuf,

    #[arg(short, long)]
    pub force: bool,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct ChangedArgs {
    #[arg(short, long, default_value = "weir.toml")]
    pub spec: PathBuf,

    #[arg(long)]
    pub files: Option<String>,

    #[arg(long)]
    pub files_from: Option<PathBuf>,

    #[arg(long, default_value = "origin/main")]
    pub base: String,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct GateArgs {
    #[arg(short, long, default_value = "weir.toml")]
    pub spec: PathBuf,

    #[arg(short, long)]
    pub baseline: Option<PathBuf>,

    #[arg(short, long)]
    pub candidate: PathBuf,

    #[arg(long)]
    pub strict: bool,

    #[arg(long)]
    pub markdown: Option<PathBuf>,

    #[arg(long)]
    pub otel: Option<PathBuf>,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct BaselineArgs {
    #[arg(short, long, default_value = "weir.toml")]
    pub spec: PathBuf,

    #[arg(short, long)]
    pub from: PathBuf,

    #[arg(short, long, default_value = "packs/fixtures/baseline.jsonl")]
    pub output: PathBuf,

    #[arg(short, long, default_value = "weir.lock.json")]
    pub lockfile: PathBuf,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct ReportArgs {
    #[arg(short, long, default_value = "weir.toml")]
    pub spec: PathBuf,

    #[arg(short, long)]
    pub baseline: Option<PathBuf>,

    #[arg(short, long)]
    pub candidate: PathBuf,

    #[arg(short, long, default_value = "markdown")]
    pub format: String,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct CiTemplateArgs {
    #[arg(short, long, default_value = "weir.toml")]
    pub spec: PathBuf,

    #[arg(short, long)]
    pub output: Option<PathBuf>,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct LockArgs {
    #[arg(short, long, default_value = "weir.toml")]
    pub spec: PathBuf,

    #[arg(short, long)]
    pub baseline: Option<PathBuf>,

    #[arg(short, long, default_value = "weir.lock.json")]
    pub output: PathBuf,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct VerifyArgs {
    #[arg(short, long, default_value = "weir.lock.json")]
    pub lockfile: PathBuf,

    #[arg(short, long, default_value = "weir.toml")]
    pub spec: PathBuf,

    #[arg(short, long)]
    pub baseline: Option<PathBuf>,

    #[arg(long)]
    pub json: bool,
}

#[derive(Args, Debug)]
pub struct AuditArgs {
    #[arg(default_value = ".")]
    pub path: PathBuf,

    #[arg(long)]
    pub json: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    match cli.command {
        Commands::Init(args) => handle_init(args),
        Commands::Changed(args) => handle_changed(args),
        Commands::Gate(args) => handle_gate(args),
        Commands::Baseline(args) => handle_baseline(args),
        Commands::Report(args) => handle_report(args),
        Commands::CiTemplate(args) => handle_ci_template(args),
        Commands::Lock(args) => handle_lock(args),
        Commands::Verify(args) => handle_verify(args),
        Commands::Audit(args) => handle_audit(args),
    }
}

fn handle_init(args: InitArgs) -> ExitCode {
    if args.output.exists() && !args.force {
        eprintln!(
            "Specification file already exists at {}. Use --force to overwrite.",
            args.output.display()
        );
        return ExitCode::from(2);
    }

    let default_toml = r#"[suite]
name = "softfactory-ci-gate"
version = "0.1.0"
description = "Throughline Studio / Soft Factory automated evaluation regression gate"
baseline_path = "packs/fixtures/baseline.jsonl"

[triggers]
paths = [
    "prompts/**",
    "**/models.toml",
    "tools/**",
    "retrieval/**",
    "packages/**/prompts/**",
]

[defaults]
max_drop = 0.02
min_n = 20
alpha = 0.05
require_all_categories = true
strict = false

[category.retrieval]
floor = 0.90
max_drop = 0.01
description = "Context attribution and semantic recall over Supabase pgvector knowledge store"

[category.tool_use]
floor = 0.85
max_drop = 0.02
description = "MCP tool-calling schema compliance and argument correctness"

[category.prompt_fidelity]
floor = 0.88
max_drop = 0.02
description = "Prompt adherence and negative constraint obedience"
"#;

    if let Err(e) = fs::write(&args.output, default_toml) {
        eprintln!("Failed to write {}: {}", args.output.display(), e);
        return ExitCode::from(2);
    }

    if args.json {
        let envelope = HarnessEnvelope::success(
            format!(
                "Initialized weir specification at {}",
                args.output.display()
            ),
            vec![args.output.display().to_string()],
            (),
        );
        println!(
            "{}",
            serde_json::to_string_pretty(&envelope).unwrap_or_default()
        );
    } else {
        println!(
            "Initialized weir specification at {}",
            args.output.display()
        );
    }

    ExitCode::SUCCESS
}

fn handle_changed(args: ChangedArgs) -> ExitCode {
    let spec = match load_spec(&args.spec) {
        Ok(s) => s,
        Err(code) => return code,
    };

    let files = if let Some(f_str) = args.files {
        f_str
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    } else if let Some(ref path) = args.files_from {
        match read_files_from_list(path) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("Error reading files list: {e}");
                return ExitCode::from(2);
            }
        }
    } else {
        match get_git_changed_files(&args.base) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("Git diff check failed: {e}");
                return ExitCode::from(2);
            }
        }
    };

    let result = match check_triggers(&spec.triggers.paths, &files) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Trigger check error: {e}");
            return ExitCode::from(2);
        }
    };

    if args.json {
        let summary = if result.triggered {
            format!(
                "Trigger detected: {} files matched {} eval-gated patterns",
                result.matched_files.len(),
                result.matched_patterns.len()
            )
        } else {
            "No eval-gated paths changed in PR (eval run skipped)".to_string()
        };

        let envelope = HarnessEnvelope::success(summary, result.matched_files.clone(), result);
        println!(
            "{}",
            serde_json::to_string_pretty(&envelope).unwrap_or_default()
        );
    } else if result.triggered {
        println!(
            "EVALUATION TRIGGERED: {} changed files match eval-gated paths:",
            result.matched_files.len()
        );
        for f in &result.matched_files {
            println!("  - {f}");
        }
    } else {
        println!("SKIPPED: No changed files match configured eval trigger paths.");
    }

    ExitCode::SUCCESS
}

fn handle_gate(args: GateArgs) -> ExitCode {
    let spec = match load_spec(&args.spec) {
        Ok(s) => s,
        Err(code) => return code,
    };

    let baseline_path = args
        .baseline
        .or_else(|| spec.suite.baseline_path.as_ref().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("packs/fixtures/baseline.jsonl"));

    let baseline = match EvalDataset::from_file(&baseline_path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!(
                "Failed to load baseline dataset from {}: {}",
                baseline_path.display(),
                e
            );
            return ExitCode::from(2);
        }
    };

    let candidate = match EvalDataset::from_file(&args.candidate) {
        Ok(d) => d,
        Err(e) => {
            eprintln!(
                "Failed to load candidate dataset from {}: {}",
                args.candidate.display(),
                e
            );
            return ExitCode::from(2);
        }
    };

    let strict_opt = if args.strict { Some(true) } else { None };
    let report = evaluate_gate(&spec, &baseline, &candidate, strict_opt);

    // Optional Markdown output
    if let Some(ref md_path) = args.markdown {
        let md = generate_markdown_summary(&report, &spec.suite.name);
        if let Err(e) = fs::write(md_path, &md) {
            eprintln!("Failed to write markdown summary: {e}");
        }
    }

    // Optional OpenTelemetry output
    if let Some(ref otel_path) = args.otel {
        let otel_json = generate_otel_spans(&report, &spec.suite.name);
        if let Err(e) = fs::write(
            otel_path,
            serde_json::to_string_pretty(&otel_json).unwrap_or_default(),
        ) {
            eprintln!("Failed to write OpenTelemetry spans: {e}");
        }
    }

    if args.json {
        let summary = report.summary_reason.clone();
        let artifacts = args
            .markdown
            .map(|p| p.display().to_string())
            .into_iter()
            .collect();

        let envelope = if report.passed {
            HarnessEnvelope::success(summary, artifacts, report.clone())
        } else {
            HarnessEnvelope::error(
                summary,
                vec!["Review regressing categories in PR report".to_string()],
                artifacts,
                report.clone(),
            )
        };
        println!(
            "{}",
            serde_json::to_string_pretty(&envelope).unwrap_or_default()
        );
    } else {
        println!("{}", generate_markdown_summary(&report, &spec.suite.name));
    }

    if report.passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn handle_baseline(args: BaselineArgs) -> ExitCode {
    let spec = match load_spec(&args.spec) {
        Ok(s) => s,
        Err(code) => return code,
    };

    let candidate = match EvalDataset::from_file(&args.from) {
        Ok(d) => d,
        Err(e) => {
            eprintln!(
                "Failed to load candidate from {}: {}",
                args.from.display(),
                e
            );
            return ExitCode::from(2);
        }
    };

    // Copy or write candidate as baseline
    if let Some(parent) = args.output.parent() {
        let _ = fs::create_dir_all(parent);
    }

    if let Err(e) = fs::copy(&args.from, &args.output) {
        eprintln!(
            "Failed to copy candidate {} to baseline {}: {}",
            args.from.display(),
            args.output.display(),
            e
        );
        return ExitCode::from(2);
    }

    let lock = match WeirLockfile::generate(&args.spec, &args.output, &spec, &candidate) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Failed to generate lockfile: {e}");
            return ExitCode::from(2);
        }
    };

    if let Err(e) = lock.write_to_file(&args.lockfile) {
        eprintln!(
            "Failed to write lockfile {}: {}",
            args.lockfile.display(),
            e
        );
        return ExitCode::from(2);
    }

    if args.json {
        let envelope = HarnessEnvelope::success(
            format!(
                "Ratcheted baseline to {} and wrote cryptographic lockfile {}",
                args.output.display(),
                args.lockfile.display()
            ),
            vec![
                args.output.display().to_string(),
                args.lockfile.display().to_string(),
            ],
            lock,
        );
        println!(
            "{}",
            serde_json::to_string_pretty(&envelope).unwrap_or_default()
        );
    } else {
        println!(
            "Baseline updated at {}\nLockfile written to {}",
            args.output.display(),
            args.lockfile.display()
        );
    }

    ExitCode::SUCCESS
}

fn handle_report(args: ReportArgs) -> ExitCode {
    let spec = match load_spec(&args.spec) {
        Ok(s) => s,
        Err(code) => return code,
    };

    let baseline_path = args
        .baseline
        .or_else(|| spec.suite.baseline_path.as_ref().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("packs/fixtures/baseline.jsonl"));

    let baseline = match EvalDataset::from_file(&baseline_path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("Failed to load baseline: {e}");
            return ExitCode::from(2);
        }
    };

    let candidate = match EvalDataset::from_file(&args.candidate) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("Failed to load candidate: {e}");
            return ExitCode::from(2);
        }
    };

    let report = evaluate_gate(&spec, &baseline, &candidate, None);

    let output_str = match args.format.to_lowercase().as_str() {
        "mermaid" => generate_mermaid_diagram(&report),
        "otel" => serde_json::to_string_pretty(&generate_otel_spans(&report, &spec.suite.name))
            .unwrap_or_default(),
        _ => generate_markdown_summary(&report, &spec.suite.name),
    };

    if args.json {
        let envelope = HarnessEnvelope::success(
            format!("Rendered report in {} format", args.format),
            vec![],
            output_str,
        );
        println!(
            "{}",
            serde_json::to_string_pretty(&envelope).unwrap_or_default()
        );
    } else {
        println!("{output_str}");
    }

    ExitCode::SUCCESS
}

fn handle_ci_template(args: CiTemplateArgs) -> ExitCode {
    let spec = match load_spec(&args.spec) {
        Ok(s) => s,
        Err(code) => return code,
    };

    let template = generate_ci_workflow(&spec.triggers.paths);

    if let Some(ref out_path) = args.output {
        if let Some(parent) = out_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(e) = fs::write(out_path, &template) {
            eprintln!(
                "Failed to write CI template to {}: {}",
                out_path.display(),
                e
            );
            return ExitCode::from(2);
        }
    }

    if args.json {
        let envelope = HarnessEnvelope::success(
            "Emitted GitHub Actions CI regression gate template",
            args.output
                .map(|p| p.display().to_string())
                .into_iter()
                .collect(),
            template,
        );
        println!(
            "{}",
            serde_json::to_string_pretty(&envelope).unwrap_or_default()
        );
    } else if args.output.is_none() {
        println!("{template}");
    } else if let Some(ref p) = args.output {
        println!("Wrote CI template to {}", p.display());
    }

    ExitCode::SUCCESS
}

fn handle_lock(args: LockArgs) -> ExitCode {
    let spec = match load_spec(&args.spec) {
        Ok(s) => s,
        Err(code) => return code,
    };

    let baseline_path = args
        .baseline
        .or_else(|| spec.suite.baseline_path.as_ref().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("packs/fixtures/baseline.jsonl"));

    let baseline = match EvalDataset::from_file(&baseline_path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("Failed to load baseline: {e}");
            return ExitCode::from(2);
        }
    };

    let lock = match WeirLockfile::generate(&args.spec, &baseline_path, &spec, &baseline) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Failed to generate lockfile: {e}");
            return ExitCode::from(2);
        }
    };

    if let Err(e) = lock.write_to_file(&args.output) {
        eprintln!("Failed to write lockfile {}: {}", args.output.display(), e);
        return ExitCode::from(2);
    }

    if args.json {
        let envelope = HarnessEnvelope::success(
            format!("Generated lockfile at {}", args.output.display()),
            vec![args.output.display().to_string()],
            lock,
        );
        println!(
            "{}",
            serde_json::to_string_pretty(&envelope).unwrap_or_default()
        );
    } else {
        println!("Lockfile written to {}", args.output.display());
    }

    ExitCode::SUCCESS
}

fn handle_verify(args: VerifyArgs) -> ExitCode {
    let lock = match WeirLockfile::read_from_file(&args.lockfile) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Failed to read lockfile {}: {}", args.lockfile.display(), e);
            return ExitCode::from(2);
        }
    };

    let spec = match load_spec(&args.spec) {
        Ok(s) => s,
        Err(code) => return code,
    };

    let baseline_path = args
        .baseline
        .or_else(|| spec.suite.baseline_path.as_ref().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("packs/fixtures/baseline.jsonl"));

    let verify_res = lock.verify(&args.spec, &baseline_path);

    match verify_res {
        Ok(()) => {
            if args.json {
                let envelope = HarnessEnvelope::success(
                    "Cryptographic lockfile verified: zero drift detected",
                    vec![args.lockfile.display().to_string()],
                    true,
                );
                println!(
                    "{}",
                    serde_json::to_string_pretty(&envelope).unwrap_or_default()
                );
            } else {
                println!("[OK] Lockfile verified: zero drift detected across spec and baseline.");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            if args.json {
                let envelope = HarnessEnvelope::error(
                    format!("Cryptographic drift detected: {e}"),
                    vec![
                        "Run 'weir lock' to update lockfile or revert unauthorized edits"
                            .to_string(),
                    ],
                    vec![args.lockfile.display().to_string()],
                    false,
                );
                println!(
                    "{}",
                    serde_json::to_string_pretty(&envelope).unwrap_or_default()
                );
            } else {
                eprintln!("[FAIL] Cryptographic drift detected: {e}");
            }
            ExitCode::from(1)
        }
    }
}

fn handle_audit(args: AuditArgs) -> ExitCode {
    let report = audit_repository(&args.path);

    if args.json {
        let envelope = if report.passed {
            HarnessEnvelope::success(
                format!(
                    "Repository audit passed: {}/{} gates green",
                    report.passed_gates, report.total_gates
                ),
                vec![],
                report.clone(),
            )
        } else {
            HarnessEnvelope::error(
                format!(
                    "Repository audit failed: {}/{} gates passed",
                    report.passed_gates, report.total_gates
                ),
                vec!["Review and resolve failing governance gates".to_string()],
                vec![],
                report.clone(),
            )
        };
        println!(
            "{}",
            serde_json::to_string_pretty(&envelope).unwrap_or_default()
        );
    } else {
        println!(
            "Repository Audit: {}/{} gates passed",
            report.passed_gates, report.total_gates
        );
        for g in &report.gates {
            let mark = if g.passed { "[PASS]" } else { "[FAIL]" };
            println!("  {} {}: {}", mark, g.name, g.details);
        }
    }

    if report.passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn load_spec(path: &Path) -> Result<WeirSpec, ExitCode> {
    WeirSpec::from_file(path).map_err(|e| {
        eprintln!("Failed to load spec {}: {}", path.display(), e);
        ExitCode::from(2)
    })
}

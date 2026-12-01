#![allow(clippy::unwrap_used)]
#![allow(clippy::float_cmp)]
#![allow(clippy::all, clippy::pedantic)]

use std::path::PathBuf;
use weir::ci_template::generate_ci_workflow;
use weir::gate::{evaluate_gate, CategoryVerdict};
use weir::ingest::EvalDataset;
use weir::lockfile::WeirLockfile;
use weir::repo_audit::audit_repository;
use weir::report::generate_markdown_summary;
use weir::spec::WeirSpec;
use weir::stats::{exact_mcnemar_test, wilson_score_interval};
use weir::trigger::check_triggers;

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("packs")
        .join("fixtures")
        .join(name)
}

fn spec_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("packs")
        .join("softfactory.toml")
}

#[test]
fn test_spec_loading_and_thresholds() {
    let spec = WeirSpec::from_file(spec_path()).unwrap();
    assert_eq!(spec.suite.name, "softfactory-ci-gate");
    assert_eq!(spec.triggers.paths.len(), 5);
    assert_eq!(spec.defaults.min_n, 20);

    // Category overrides
    assert_eq!(spec.get_floor("retrieval"), Some(0.90));
    assert_eq!(spec.get_max_drop("retrieval"), 0.01);
    assert_eq!(spec.get_floor("tool_use"), Some(0.85));
    assert_eq!(spec.get_max_drop("tool_use"), 0.02);
}

#[test]
fn test_trigger_detection_globs() {
    let spec = WeirSpec::from_file(spec_path()).unwrap();

    // Matching files
    let changed_gated = vec![
        "apps/studio-api/src/adaptation-studio/prompts.ts".to_string(),
        "config/models.toml".to_string(),
        "docs/README.md".to_string(),
    ];
    let res1 = check_triggers(&spec.triggers.paths, &changed_gated).unwrap();
    assert!(res1.triggered);
    assert_eq!(res1.matched_files.len(), 1); // models.toml matches **/models.toml
    assert_eq!(res1.matched_files[0], "config/models.toml");

    let prompt_changed = vec!["prompts/system_v2.md".to_string()];
    let res2 = check_triggers(&spec.triggers.paths, &prompt_changed).unwrap();
    assert!(res2.triggered);
    assert_eq!(res2.matched_files[0], "prompts/system_v2.md");

    // Non-matching files (e.g. style change only)
    let non_gated = vec!["src/web/studio.css".to_string(), "README.md".to_string()];
    let res3 = check_triggers(&spec.triggers.paths, &non_gated).unwrap();
    assert!(!res3.triggered);
    assert!(res3.matched_files.is_empty());
}

#[test]
fn test_candidate_passing_gate() {
    let spec = WeirSpec::from_file(spec_path()).unwrap();
    let baseline = EvalDataset::from_file(fixture_path("baseline.jsonl")).unwrap();
    let candidate = EvalDataset::from_file(fixture_path("candidate_pass.jsonl")).unwrap();

    let report = evaluate_gate(&spec, &baseline, &candidate, None);
    assert!(report.passed);
    assert_eq!(report.regressing_categories, 0);
    assert_eq!(report.passing_categories, 3);
    assert!(report.overall_delta >= 0.0);

    for (cat_name, cat) in &report.categories {
        assert!(cat.passed_gate, "Category {cat_name} should have passed");
        assert_eq!(cat.verdict, CategoryVerdict::Pass);
    }

    let summary = generate_markdown_summary(&report, &spec.suite.name);
    assert!(summary.contains("SHIP APPROVED"));
}

#[test]
fn test_candidate_hidden_regression_fails_closed() {
    // CRITICAL CORE TEST:
    // candidate_hidden_regression has 92.0% overall pass rate, exactly matching baseline 92.0%.
    // BUT retrieval suffered a -20.0% regression drop (from 96% to 76%), breaching the 90% floor.
    // A naive global gate would pass this! Weir MUST FAIL CLOSED.
    let spec = WeirSpec::from_file(spec_path()).unwrap();
    let baseline = EvalDataset::from_file(fixture_path("baseline.jsonl")).unwrap();
    let candidate =
        EvalDataset::from_file(fixture_path("candidate_hidden_regression.jsonl")).unwrap();

    let report = evaluate_gate(&spec, &baseline, &candidate, None);
    assert!(
        !report.passed,
        "Gate must fail closed on hidden category regression!"
    );
    assert_eq!(report.regressing_categories, 1);
    assert_eq!(report.passing_categories, 2);

    let retrieval = report.categories.get("retrieval").unwrap();
    assert!(!retrieval.passed_gate);
    assert_eq!(retrieval.verdict, CategoryVerdict::FloorBreach);
    assert!(retrieval.delta < -0.15);

    let tool_use = report.categories.get("tool_use").unwrap();
    assert!(tool_use.passed_gate);
    assert!(tool_use.delta > 0.0);

    let summary = generate_markdown_summary(&report, &spec.suite.name);
    assert!(summary.contains("DEPLOYMENT GATED"));
    assert!(summary.contains("Floor breach"));
}

#[test]
fn test_candidate_insufficient_sample_size_fails() {
    let spec = WeirSpec::from_file(spec_path()).unwrap();
    let baseline = EvalDataset::from_file(fixture_path("baseline.jsonl")).unwrap();
    let candidate = EvalDataset::from_file(fixture_path("candidate_insufficient.jsonl")).unwrap();

    let report = evaluate_gate(&spec, &baseline, &candidate, None);
    assert!(!report.passed);

    let retrieval = report.categories.get("retrieval").unwrap();
    assert!(!retrieval.passed_gate);
    assert_eq!(retrieval.verdict, CategoryVerdict::InsufficientData);
}

#[test]
fn test_candidate_missing_category_fails() {
    let spec = WeirSpec::from_file(spec_path()).unwrap();
    let baseline = EvalDataset::from_file(fixture_path("baseline.jsonl")).unwrap();
    let candidate = EvalDataset::from_file(fixture_path("candidate_missing_cat.jsonl")).unwrap();

    let report = evaluate_gate(&spec, &baseline, &candidate, None);
    assert!(!report.passed);

    let retrieval = report.categories.get("retrieval").unwrap();
    assert!(!retrieval.passed_gate);
    assert_eq!(retrieval.verdict, CategoryVerdict::MissingCategory);
}

#[test]
fn test_lockfile_generation_and_tamper_verification() {
    let spec = WeirSpec::from_file(spec_path()).unwrap();
    let baseline = EvalDataset::from_file(fixture_path("baseline.jsonl")).unwrap();

    let lock = WeirLockfile::generate(
        spec_path(),
        fixture_path("baseline.jsonl"),
        &spec,
        &baseline,
    )
    .unwrap();

    assert_eq!(lock.suite_name, "softfactory-ci-gate");
    assert_eq!(lock.categories.len(), 3);
    assert_eq!(lock.lock_version, "sha256-framed-v1");

    // Verification against authentic files
    assert!(lock
        .verify(spec_path(), fixture_path("baseline.jsonl"))
        .is_ok());

    // Counterfactual verification against tampered file
    let tamper_res = lock.verify(
        spec_path(),
        fixture_path("candidate_hidden_regression.jsonl"),
    );
    assert!(tamper_res.is_err());
}

#[test]
fn test_exact_mcnemar_and_wilson_math() {
    let mcn = exact_mcnemar_test(15, 2, 70, 5, 0.05);
    assert!(mcn.p_value < 0.01);
    assert!(mcn.significant);
    assert_eq!(mcn.b_regressions, 15);
    assert_eq!(mcn.c_improvements, 2);

    let w = wilson_score_interval(48, 50, 1.96);
    assert!((w.point - 0.96).abs() < 1e-4);
    assert!(w.lower > 0.85);
    assert!(w.upper <= 1.0);
}

#[test]
fn test_ci_template_generator() {
    let paths = vec!["prompts/**".to_string(), "tools/**".to_string()];
    let yaml = generate_ci_workflow(&paths);
    assert!(yaml.contains("name: Eval Regression Gate"));
    assert!(yaml.contains("prompts/**"));
    assert!(yaml.contains("weir gate"));
}

#[test]
fn test_repository_audit_hygiene() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let audit = audit_repository(&repo_root);

    for g in &audit.gates {
        assert!(g.passed, "Gate '{}' failed: {}", g.name, g.details);
    }
    assert_eq!(audit.passed_gates, audit.total_gates);
    assert!(audit.passed);
}

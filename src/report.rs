use crate::gate::{CategoryVerdict, GateReport};
use serde_json::json;

pub fn generate_markdown_summary(report: &GateReport, suite_name: &str) -> String {
    let mut out = String::new();

    let header_icon = if report.passed {
        "### [PASS] TideOS Weir CI Regression Gate"
    } else {
        "### [BLOCKED] TideOS Weir CI Regression Gate"
    };

    out.push_str(header_icon);
    out.push_str("\n\n");

    if report.passed {
        out.push_str(&format!(
            "> **Decision: SHIP APPROVED.** All {} categories satisfied regression, floor, and sample size constraints.\n\n",
            report.total_categories
        ));
    } else {
        out.push_str(&format!(
            "> [!CAUTION]\n> **Decision: DEPLOYMENT GATED.** Detected {} regressing category(ies) in suite `{}`. Build failed closed to prevent production degradation.\n\n",
            report.regressing_categories,
            suite_name
        ));
    }

    out.push_str(&format!(
        "**Overall Pass Rate**: {:.1}% -> {:.1}% ({:+.1}% overall delta)\n\n",
        report.overall_baseline_rate * 100.0,
        report.overall_candidate_rate * 100.0,
        report.overall_delta * 100.0
    ));

    out.push_str("| Category | Baseline (n) | Candidate (n) | Delta | 95% Wilson CI | Floor | McNemar p | Verdict |\n");
    out.push_str("|---|---|---|---|---|---|---|---|\n");

    for (cat_name, cat) in &report.categories {
        let verdict_badge = match cat.verdict {
            CategoryVerdict::Pass => "**PASS**",
            CategoryVerdict::Regression => "**REGRESSION**",
            CategoryVerdict::FloorBreach => "**FLOOR BREACH**",
            CategoryVerdict::InsufficientData => "**INSUFFICIENT**",
            CategoryVerdict::MissingCategory => "**MISSING**",
            CategoryVerdict::WarningRegression => "**WARNING**",
            CategoryVerdict::NewCategory => "**NEW**",
        };

        let floor_str = cat
            .floor_threshold
            .map(|f| format!("{:.0}%", f * 100.0))
            .unwrap_or_else(|| "-".to_string());

        let p_val_str = cat
            .mcnemar
            .as_ref()
            .map(|m| format!("{:.4}", m.p_value))
            .unwrap_or_else(|| "-".to_string());

        let ci_str = format!(
            "[{:.1}%, {:.1}%]",
            cat.candidate_wilson.lower * 100.0,
            cat.candidate_wilson.upper * 100.0
        );

        out.push_str(&format!(
            "| `{}` | {:.1}% ({}) | {:.1}% ({}) | {:+.1}% | {} | {} | {} | {} |\n",
            cat_name,
            cat.baseline_rate * 100.0,
            cat.baseline_n,
            cat.candidate_rate * 100.0,
            cat.candidate_n,
            cat.delta * 100.0,
            ci_str,
            floor_str,
            p_val_str,
            verdict_badge
        ));
    }

    out.push_str("\n");

    // Add diagnostics for any non-pass categories
    let failing_cats: Vec<_> = report
        .categories
        .iter()
        .filter(|(_, c)| !c.passed_gate)
        .collect();

    if !failing_cats.is_empty() {
        out.push_str("#### Regression Diagnostics\n");
        for (cat_name, cat) in failing_cats {
            out.push_str(&format!("- **`{}`**: {}\n", cat_name, cat.diagnostic));
        }
        out.push_str("\n");
    }

    out.push_str("<details><summary>Why Per-Category Thresholds Matter</summary>\n\n");
    out.push_str("A single global evaluation score permits severe regressions in critical categories (e.g. security boundaries, tool execution, or retrieval precision) to be masked by improvements in low-risk conversational fluency. `weir` enforces isolated per-category floors and maximum drop thresholds with exact McNemar paired significance testing.\n\n");
    out.push_str("</details>\n");

    out
}

pub fn generate_mermaid_diagram(report: &GateReport) -> String {
    let mut out = String::new();
    out.push_str("```mermaid\n");
    out.push_str("xychart-beta\n");
    out.push_str("    title \"Per-Category Pass Rate: Baseline vs Candidate\"\n");

    let categories: Vec<String> = report
        .categories
        .keys()
        .map(|k| format!("\"{k}\""))
        .collect();
    out.push_str(&format!("    x-axis [{}]\n", categories.join(", ")));
    out.push_str("    y-axis \"Pass Rate (%)\" 0 --> 100\n");

    let base_vals: Vec<String> = report
        .categories
        .values()
        .map(|c| format!("{:.1}", c.baseline_rate * 100.0))
        .collect();
    let cand_vals: Vec<String> = report
        .categories
        .values()
        .map(|c| format!("{:.1}", c.candidate_rate * 100.0))
        .collect();

    out.push_str(&format!("    bar [{}]\n", base_vals.join(", ")));
    out.push_str(&format!("    line [{}]\n", cand_vals.join(", ")));
    out.push_str("```\n");
    out
}

pub fn generate_otel_spans(report: &GateReport, suite_name: &str) -> serde_json::Value {
    let mut spans = Vec::new();

    let root_span = json!({
        "name": "weir.gate_evaluation",
        "service": "weir",
        "attributes": {
            "suite.name": suite_name,
            "gate.passed": report.passed,
            "categories.total": report.total_categories,
            "categories.passing": report.passing_categories,
            "categories.regressing": report.regressing_categories,
            "pass_rate.baseline": report.overall_baseline_rate,
            "pass_rate.candidate": report.overall_candidate_rate,
            "pass_rate.delta": report.overall_delta,
        }
    });
    spans.push(root_span);

    for (cat_name, cat) in &report.categories {
        let cat_span = json!({
            "name": format!("weir.category.{}", cat_name),
            "service": "weir",
            "attributes": {
                "category.name": cat_name,
                "category.verdict": format!("{:?}", cat.verdict),
                "category.passed": cat.passed_gate,
                "baseline.n": cat.baseline_n,
                "baseline.rate": cat.baseline_rate,
                "candidate.n": cat.candidate_n,
                "candidate.rate": cat.candidate_rate,
                "delta": cat.delta,
                "diagnostic": cat.diagnostic,
            }
        });
        spans.push(cat_span);
    }

    json!(spans)
}

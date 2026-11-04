use crate::ingest::EvalDataset;
use crate::spec::WeirSpec;
use crate::stats::{
    exact_mcnemar_test, two_proportion_z_test, wilson_score_interval, McNemarResult, WilsonInterval,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CategoryVerdict {
    Pass,
    Regression,
    FloorBreach,
    InsufficientData,
    MissingCategory,
    WarningRegression,
    NewCategory,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryGateReport {
    pub category: String,
    pub verdict: CategoryVerdict,
    pub passed_gate: bool,
    pub baseline_n: usize,
    pub baseline_passed: usize,
    pub baseline_rate: f64,
    pub candidate_n: usize,
    pub candidate_passed: usize,
    pub candidate_rate: f64,
    pub delta: f64,
    pub floor_threshold: Option<f64>,
    pub max_drop_threshold: f64,
    pub paired_count: usize,
    pub mcnemar: Option<McNemarResult>,
    pub candidate_wilson: WilsonInterval,
    pub diagnostic: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateReport {
    pub passed: bool,
    pub total_categories: usize,
    pub passing_categories: usize,
    pub regressing_categories: usize,
    pub overall_baseline_rate: f64,
    pub overall_candidate_rate: f64,
    pub overall_delta: f64,
    pub categories: BTreeMap<String, CategoryGateReport>,
    pub summary_reason: String,
}

pub fn evaluate_gate(
    spec: &WeirSpec,
    baseline: &EvalDataset,
    candidate: &EvalDataset,
    strict_override: Option<bool>,
) -> GateReport {
    let strict = strict_override.unwrap_or(spec.defaults.strict);

    let baseline_cats = baseline.categories();
    let candidate_cats = candidate.categories();
    let all_categories: BTreeSet<String> = baseline_cats.union(&candidate_cats).cloned().collect();

    let mut category_reports = BTreeMap::new();
    let mut regressing_count = 0;
    let mut passing_count = 0;

    let cand_by_id = candidate.records_by_id();

    for cat in &all_categories {
        let max_drop = spec.get_max_drop(cat);
        let floor = spec.get_floor(cat);
        let min_n = spec.get_min_n(cat);
        let alpha = spec.get_alpha(cat);

        let base_stats = baseline.category_stats(cat);
        let cand_stats = candidate.category_stats(cat);

        let (report, passed_gate) = match (base_stats, cand_stats) {
            (Some((b_pass, b_tot, b_rate)), None) => {
                let diag = if spec.defaults.require_all_categories {
                    format!("Missing category: '{cat}' present in baseline (n={b_tot}) but missing in candidate")
                } else {
                    format!("Category '{cat}' omitted in candidate (non-strict)")
                };
                let passed = !spec.defaults.require_all_categories;
                let rep = CategoryGateReport {
                    category: cat.clone(),
                    verdict: CategoryVerdict::MissingCategory,
                    passed_gate: passed,
                    baseline_n: b_tot,
                    baseline_passed: b_pass,
                    baseline_rate: b_rate,
                    candidate_n: 0,
                    candidate_passed: 0,
                    candidate_rate: 0.0,
                    delta: -b_rate,
                    floor_threshold: floor,
                    max_drop_threshold: max_drop,
                    paired_count: 0,
                    mcnemar: None,
                    candidate_wilson: WilsonInterval {
                        lower: 0.0,
                        point: 0.0,
                        upper: 0.0,
                    },
                    diagnostic: diag,
                };
                (rep, passed)
            }
            (None, Some((c_pass, c_tot, c_rate))) => {
                let wilson = wilson_score_interval(c_pass, c_tot, 1.96);
                let (verdict, passed, diag) = if let Some(fl) = floor {
                    if c_rate < fl {
                        (
                            CategoryVerdict::FloorBreach,
                            false,
                            format!(
                                "New category '{cat}' pass rate {:.1}% is below required floor {:.1}%",
                                c_rate * 100.0,
                                fl * 100.0
                            ),
                        )
                    } else {
                        (
                            CategoryVerdict::NewCategory,
                            true,
                            format!("New category '{cat}' passed floor {:.1}%", fl * 100.0),
                        )
                    }
                } else {
                    (
                        CategoryVerdict::NewCategory,
                        true,
                        format!("New category '{cat}' accepted"),
                    )
                };

                let rep = CategoryGateReport {
                    category: cat.clone(),
                    verdict,
                    passed_gate: passed,
                    baseline_n: 0,
                    baseline_passed: 0,
                    baseline_rate: 0.0,
                    candidate_n: c_tot,
                    candidate_passed: c_pass,
                    candidate_rate: c_rate,
                    delta: c_rate,
                    floor_threshold: floor,
                    max_drop_threshold: max_drop,
                    paired_count: 0,
                    mcnemar: None,
                    candidate_wilson: wilson,
                    diagnostic: diag,
                };
                (rep, passed)
            }
            (Some((b_pass, b_tot, b_rate)), Some((c_pass, c_tot, c_rate))) => {
                let delta = c_rate - b_rate;
                let wilson = wilson_score_interval(c_pass, c_tot, 1.96);

                // Find paired cases
                let base_records: Vec<_> = baseline
                    .records
                    .iter()
                    .filter(|r| r.category == *cat)
                    .collect();
                let mut a_both_pass = 0;
                let mut b_cand_regress = 0;
                let mut c_cand_improve = 0;
                let mut d_both_fail = 0;
                let mut paired_count = 0;

                for b_rec in &base_records {
                    if let Some(c_rec) = cand_by_id.get(&b_rec.id) {
                        if c_rec.category == *cat {
                            paired_count += 1;
                            match (b_rec.pass, c_rec.pass) {
                                (true, true) => a_both_pass += 1,
                                (true, false) => b_cand_regress += 1,
                                (false, true) => c_cand_improve += 1,
                                (false, false) => d_both_fail += 1,
                            }
                        }
                    }
                }

                let mcnemar = if paired_count > 0 {
                    Some(exact_mcnemar_test(
                        b_cand_regress,
                        c_cand_improve,
                        a_both_pass,
                        d_both_fail,
                        alpha,
                    ))
                } else {
                    None
                };

                // Check min_n
                if c_tot < min_n {
                    let diag = format!(
                        "Insufficient sample size: n={c_tot} is below required min_n={min_n}"
                    );
                    let rep = CategoryGateReport {
                        category: cat.clone(),
                        verdict: CategoryVerdict::InsufficientData,
                        passed_gate: false,
                        baseline_n: b_tot,
                        baseline_passed: b_pass,
                        baseline_rate: b_rate,
                        candidate_n: c_tot,
                        candidate_passed: c_pass,
                        candidate_rate: c_rate,
                        delta,
                        floor_threshold: floor,
                        max_drop_threshold: max_drop,
                        paired_count,
                        mcnemar,
                        candidate_wilson: wilson,
                        diagnostic: diag,
                    };
                    (rep, false)
                } else if let Some(fl) = floor {
                    if c_rate < fl {
                        let diag = format!(
                            "Floor breach: pass rate {:.1}% fell below required floor {:.1}%",
                            c_rate * 100.0,
                            fl * 100.0
                        );
                        let rep = CategoryGateReport {
                            category: cat.clone(),
                            verdict: CategoryVerdict::FloorBreach,
                            passed_gate: false,
                            baseline_n: b_tot,
                            baseline_passed: b_pass,
                            baseline_rate: b_rate,
                            candidate_n: c_tot,
                            candidate_passed: c_pass,
                            candidate_rate: c_rate,
                            delta,
                            floor_threshold: floor,
                            max_drop_threshold: max_drop,
                            paired_count,
                            mcnemar,
                            candidate_wilson: wilson,
                            diagnostic: diag,
                        };
                        (rep, false)
                    } else {
                        check_regression_step(
                            cat,
                            delta,
                            max_drop,
                            b_tot,
                            b_pass,
                            b_rate,
                            c_tot,
                            c_pass,
                            c_rate,
                            floor,
                            paired_count,
                            mcnemar,
                            wilson,
                            strict,
                            alpha,
                        )
                    }
                } else {
                    check_regression_step(
                        cat,
                        delta,
                        max_drop,
                        b_tot,
                        b_pass,
                        b_rate,
                        c_tot,
                        c_pass,
                        c_rate,
                        floor,
                        paired_count,
                        mcnemar,
                        wilson,
                        strict,
                        alpha,
                    )
                }
            }
            (None, None) => unreachable!(),
        };

        if passed_gate {
            passing_count += 1;
        } else {
            regressing_count += 1;
        }

        category_reports.insert(cat.clone(), report);
    }

    let (_, _, overall_base) = baseline.overall_stats();
    let (_, _, overall_cand) = candidate.overall_stats();
    let overall_delta = overall_cand - overall_base;

    let all_passed = regressing_count == 0;
    let summary_reason = if all_passed {
        format!(
            "All {passing_count} categories passed regression and floor gates (overall: {:.1}% -> {:.1}%, delta: {:+.1}%)",
            overall_base * 100.0,
            overall_cand * 100.0,
            overall_delta * 100.0
        )
    } else {
        format!(
            "Deployment gated: {regressing_count} of {} categories failed regression gate",
            all_categories.len()
        )
    };

    GateReport {
        passed: all_passed,
        total_categories: all_categories.len(),
        passing_categories: passing_count,
        regressing_categories: regressing_count,
        overall_baseline_rate: overall_base,
        overall_candidate_rate: overall_cand,
        overall_delta,
        categories: category_reports,
        summary_reason,
    }
}

fn check_regression_step(
    cat: &str,
    delta: f64,
    max_drop: f64,
    b_tot: usize,
    b_pass: usize,
    b_rate: f64,
    c_tot: usize,
    c_pass: usize,
    c_rate: f64,
    floor: Option<f64>,
    paired_count: usize,
    mcnemar: Option<McNemarResult>,
    wilson: WilsonInterval,
    strict: bool,
    alpha: f64,
) -> (CategoryGateReport, bool) {
    if delta < -max_drop {
        // Drop exceeds allowed tolerance
        let is_significant = if let Some(ref mcn) = mcnemar {
            mcn.significant && mcn.b_regressions > mcn.c_improvements
        } else {
            let p_val = two_proportion_z_test(b_pass, b_tot, c_pass, c_tot);
            p_val < alpha
        };

        if is_significant {
            let p_str = mcnemar
                .as_ref()
                .map(|m| format!("p={:.4}", m.p_value))
                .unwrap_or_else(|| "p<0.05".to_string());
            let diag = format!(
                "Statistically significant regression: drop {:+.1}% exceeds allowed {:.1}% ({p_str})",
                delta * 100.0,
                max_drop * 100.0
            );
            let rep = CategoryGateReport {
                category: cat.to_string(),
                verdict: CategoryVerdict::Regression,
                passed_gate: false,
                baseline_n: b_tot,
                baseline_passed: b_pass,
                baseline_rate: b_rate,
                candidate_n: c_tot,
                candidate_passed: c_pass,
                candidate_rate: c_rate,
                delta,
                floor_threshold: floor,
                max_drop_threshold: max_drop,
                paired_count,
                mcnemar,
                candidate_wilson: wilson,
                diagnostic: diag,
            };
            (rep, false)
        } else if strict {
            let diag = format!(
                "Regression drop {:+.1}% exceeds allowed {:.1}% (strict mode enabled)",
                delta * 100.0,
                max_drop * 100.0
            );
            let rep = CategoryGateReport {
                category: cat.to_string(),
                verdict: CategoryVerdict::Regression,
                passed_gate: false,
                baseline_n: b_tot,
                baseline_passed: b_pass,
                baseline_rate: b_rate,
                candidate_n: c_tot,
                candidate_passed: c_pass,
                candidate_rate: c_rate,
                delta,
                floor_threshold: floor,
                max_drop_threshold: max_drop,
                paired_count,
                mcnemar,
                candidate_wilson: wilson,
                diagnostic: diag,
            };
            (rep, false)
        } else {
            let p_str = mcnemar
                .as_ref()
                .map(|m| format!("p={:.4}", m.p_value))
                .unwrap_or_else(|| "p>=0.05".to_string());
            let diag = format!(
                "Warning: regression drop {:+.1}% (tolerance {:.1}%) observed but not statistically significant ({p_str})",
                delta * 100.0,
                max_drop * 100.0
            );
            let rep = CategoryGateReport {
                category: cat.to_string(),
                verdict: CategoryVerdict::WarningRegression,
                passed_gate: true,
                baseline_n: b_tot,
                baseline_passed: b_pass,
                baseline_rate: b_rate,
                candidate_n: c_tot,
                candidate_passed: c_pass,
                candidate_rate: c_rate,
                delta,
                floor_threshold: floor,
                max_drop_threshold: max_drop,
                paired_count,
                mcnemar,
                candidate_wilson: wilson,
                diagnostic: diag,
            };
            (rep, true)
        }
    } else {
        let diag = format!(
            "Pass: delta {:+.1}% within allowed tolerance {:.1}%",
            delta * 100.0,
            max_drop * 100.0
        );
        let rep = CategoryGateReport {
            category: cat.to_string(),
            verdict: CategoryVerdict::Pass,
            passed_gate: true,
            baseline_n: b_tot,
            baseline_passed: b_pass,
            baseline_rate: b_rate,
            candidate_n: c_tot,
            candidate_passed: c_pass,
            candidate_rate: c_rate,
            delta,
            floor_threshold: floor,
            max_drop_threshold: max_drop,
            paired_count,
            mcnemar,
            candidate_wilson: wilson,
            diagnostic: diag,
        };
        (rep, true)
    }
}

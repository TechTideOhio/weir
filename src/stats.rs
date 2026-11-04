use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McNemarResult {
    pub b_regressions: usize,
    pub c_improvements: usize,
    pub a_concordant_pass: usize,
    pub d_concordant_fail: usize,
    pub discordant_total: usize,
    pub chi_squared: f64,
    pub p_value: f64,
    pub significant: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WilsonInterval {
    pub lower: f64,
    pub point: f64,
    pub upper: f64,
}

pub fn wilson_score_interval(successes: usize, total: usize, z: f64) -> WilsonInterval {
    if total == 0 {
        return WilsonInterval {
            lower: 0.0,
            point: 0.0,
            upper: 0.0,
        };
    }

    let n = total as f64;
    let p = (successes as f64) / n;
    let z2 = z * z;

    let center = (p + z2 / (2.0 * n)) / (1.0 + z2 / n);
    let term1 = (p * (1.0 - p)) / n;
    let term2 = z2 / (4.0 * n * n);
    let margin = (z / (1.0 + z2 / n)) * (term1 + term2).sqrt();

    WilsonInterval {
        lower: (center - margin).max(0.0),
        point: p,
        upper: (center + margin).min(1.0),
    }
}

pub fn exact_mcnemar_test(
    b_regressions: usize,
    c_improvements: usize,
    a_concordant_pass: usize,
    d_concordant_fail: usize,
    alpha: f64,
) -> McNemarResult {
    let n_disc = b_regressions + c_improvements;

    if n_disc == 0 {
        return McNemarResult {
            b_regressions,
            c_improvements,
            a_concordant_pass,
            d_concordant_fail,
            discordant_total: 0,
            chi_squared: 0.0,
            p_value: 1.0,
            significant: false,
        };
    }

    // Continuity-corrected Edwards Chi-squared
    let diff = (b_regressions as f64 - c_improvements as f64).abs();
    let chi_squared = if diff > 1.0 {
        (diff - 1.0).powi(2) / (n_disc as f64)
    } else {
        0.0
    };

    // Exact two-sided binomial test under p = 0.5
    let k = b_regressions.min(c_improvements);
    let mut cumulative_prob = 0.0;

    for i in 0..=k {
        cumulative_prob += binomial_pmf(n_disc, i, 0.5);
    }

    let mut p_val = cumulative_prob * 2.0;
    if k * 2 == n_disc {
        p_val = 1.0;
    }
    p_val = p_val.min(1.0);

    let significant = p_val < alpha;

    McNemarResult {
        b_regressions,
        c_improvements,
        a_concordant_pass,
        d_concordant_fail,
        discordant_total: n_disc,
        chi_squared,
        p_value: p_val,
        significant,
    }
}

pub fn binomial_pmf(n: usize, k: usize, p: f64) -> f64 {
    if k > n {
        return 0.0;
    }
    if p <= 0.0 {
        return if k == 0 { 1.0 } else { 0.0 };
    }
    if p >= 1.0 {
        return if k == n { 1.0 } else { 0.0 };
    }

    // Use log-gamma/log-combinations to prevent integer overflow
    let log_comb = log_combinations(n, k);
    let log_prob = log_comb + (k as f64) * p.ln() + ((n - k) as f64) * (1.0 - p).ln();
    log_prob.exp()
}

fn log_combinations(n: usize, k: usize) -> f64 {
    if k == 0 || k == n {
        return 0.0;
    }
    log_factorial(n) - log_factorial(k) - log_factorial(n - k)
}

fn log_factorial(n: usize) -> f64 {
    let mut sum = 0.0;
    for i in 2..=n {
        sum += (i as f64).ln();
    }
    sum
}

pub fn two_proportion_z_test(k1: usize, n1: usize, k2: usize, n2: usize) -> f64 {
    if n1 == 0 || n2 == 0 {
        return 1.0;
    }
    let p1 = (k1 as f64) / (n1 as f64);
    let p2 = (k2 as f64) / (n2 as f64);
    let pooled = ((k1 + k2) as f64) / ((n1 + n2) as f64);

    if pooled <= 0.0 || pooled >= 1.0 {
        return 1.0;
    }

    let se = (pooled * (1.0 - pooled) * (1.0 / (n1 as f64) + 1.0 / (n2 as f64))).sqrt();
    if se <= 0.0 {
        return 1.0;
    }

    let z = (p1 - p2).abs() / se;
    // Two-tailed normal CDF approximation: 2 * (1 - Phi(z))
    2.0 * normal_sf(z)
}

fn normal_sf(z: f64) -> f64 {
    // Survival function 1 - Phi(z) using Abramowitz and Stegun approximation 7.1.26
    if z < 0.0 {
        return 1.0 - normal_sf(-z);
    }
    let p = 0.327_591_1;
    let a1 = 0.254_829_592;
    let a2 = -0.284_496_736;
    let a3 = 1.421_413_741;
    let a4 = -1.453_152_027;
    let a5 = 1.061_405_429;

    let t = 1.0 / (1.0 + p * (z / std::f64::consts::SQRT_2));
    let poly = t * (a1 + t * (a2 + t * (a3 + t * (a4 + t * a5))));
    let erfc = poly * (-z * z / 2.0).exp();
    0.5 * erfc
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn test_wilson_interval() {
        let ci = wilson_score_interval(90, 100, 1.96);
        assert!((ci.point - 0.90).abs() < 1e-4);
        assert!(ci.lower > 0.80);
        assert!(ci.upper < 0.96);
    }

    #[test]
    fn test_mcnemar_exact() {
        // 12 regressions vs 2 improvements: clear regression
        let res = exact_mcnemar_test(12, 2, 80, 6, 0.05);
        assert!(res.p_value < 0.05);
        assert!(res.significant);

        // 2 regressions vs 2 improvements: no regression
        let neutral = exact_mcnemar_test(2, 2, 80, 6, 0.05);
        assert!((neutral.p_value - 1.0).abs() < 1e-6);
        assert!(!neutral.significant);
    }
}

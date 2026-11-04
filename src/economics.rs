use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateEconomics {
    pub total_eval_cases: usize,
    pub candidate_eval_cost_usd: f64,
    pub prevented_incident_value_usd: f64,
    pub net_economic_value_usd: f64,
    pub roi_multiple: f64,
}

impl GateEconomics {
    pub fn calculate(
        total_eval_cases: usize,
        cost_per_eval_case_usd: f64,
        regressing_categories_detected: usize,
        estimated_production_incident_cost_usd: f64,
    ) -> Self {
        let eval_cost = (total_eval_cases as f64) * cost_per_eval_case_usd;

        let prevented_value = if regressing_categories_detected > 0 {
            estimated_production_incident_cost_usd * (regressing_categories_detected as f64)
        } else {
            0.0
        };

        let net_value = prevented_value - eval_cost;
        let roi_multiple = if eval_cost > 0.0 {
            prevented_value / eval_cost
        } else {
            0.0
        };

        Self {
            total_eval_cases,
            candidate_eval_cost_usd: eval_cost,
            prevented_incident_value_usd: prevented_value,
            net_economic_value_usd: net_value,
            roi_multiple,
        }
    }
}

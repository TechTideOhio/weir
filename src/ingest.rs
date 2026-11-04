use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IngestError {
    #[error("failed to read file {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("failed to parse JSON at line {line}: {source}")]
    JsonLine {
        line: usize,
        source: serde_json::Error,
    },
    #[error("dataset contains zero valid records")]
    EmptyDataset,
    #[error("missing required fields in record at index {index}")]
    MalformedRecord { index: usize },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalRecord {
    pub id: String,
    pub category: String,
    pub pass: bool,
    pub score: f64,
    pub latency_ms: Option<f64>,
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct EvalDataset {
    pub records: Vec<EvalRecord>,
}

impl EvalDataset {
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, IngestError> {
        let p = path.as_ref();
        let text = fs::read_to_string(p).map_err(|e| IngestError::Io {
            path: p.display().to_string(),
            source: e,
        })?;
        Self::from_str(&text)
    }

    pub fn from_str(content: &str) -> Result<Self, IngestError> {
        let trimmed = content.trim();
        if trimmed.starts_with('{') && !trimmed.contains('\n') {
            // Check if it is a single JSON document (e.g. HarnessEnvelope)
            if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                if let Some(records) = extract_records_from_value(&val) {
                    if !records.is_empty() {
                        return Ok(Self { records });
                    }
                }
            }
        }

        let mut records = Vec::new();
        for (idx, line) in content.lines().enumerate() {
            let line_trim = line.trim();
            if line_trim.is_empty() {
                continue;
            }

            let val: Value =
                serde_json::from_str(line_trim).map_err(|e| IngestError::JsonLine {
                    line: idx + 1,
                    source: e,
                })?;

            if let Some(rec) = parse_eval_record(&val, idx) {
                records.push(rec);
            }
        }

        if records.is_empty() {
            return Err(IngestError::EmptyDataset);
        }

        Ok(Self { records })
    }

    pub fn categories(&self) -> BTreeSet<String> {
        self.records.iter().map(|r| r.category.clone()).collect()
    }

    pub fn records_by_category(&self) -> BTreeMap<String, Vec<&EvalRecord>> {
        let mut map: BTreeMap<String, Vec<&EvalRecord>> = BTreeMap::new();
        for r in &self.records {
            map.entry(r.category.clone()).or_default().push(r);
        }
        map
    }

    pub fn records_by_id(&self) -> BTreeMap<String, &EvalRecord> {
        let mut map: BTreeMap<String, &EvalRecord> = BTreeMap::new();
        for r in &self.records {
            map.insert(r.id.clone(), r);
        }
        map
    }

    pub fn category_stats(&self, category: &str) -> Option<(usize, usize, f64)> {
        let recs: Vec<&EvalRecord> = self
            .records
            .iter()
            .filter(|r| r.category == category)
            .collect();
        if recs.is_empty() {
            return None;
        }
        let total = recs.len();
        let passed = recs.iter().filter(|r| r.pass).count();
        let rate = (passed as f64) / (total as f64);
        Some((passed, total, rate))
    }

    pub fn overall_stats(&self) -> (usize, usize, f64) {
        let total = self.records.len();
        if total == 0 {
            return (0, 0, 0.0);
        }
        let passed = self.records.iter().filter(|r| r.pass).count();
        let rate = (passed as f64) / (total as f64);
        (passed, total, rate)
    }
}

fn extract_records_from_value(val: &Value) -> Option<Vec<EvalRecord>> {
    let target = if let Some(data) = val.get("data") {
        data
    } else {
        val
    };

    let arrays_to_check = [
        "records",
        "cases",
        "results",
        "evals",
        "trajectories",
        "items",
    ];
    for key in arrays_to_check {
        if let Some(Value::Array(arr)) = target.get(key) {
            let mut list = Vec::new();
            for (i, item) in arr.iter().enumerate() {
                if let Some(r) = parse_eval_record(item, i) {
                    list.push(r);
                }
            }
            if !list.is_empty() {
                return Some(list);
            }
        }
    }
    None
}

fn parse_eval_record(val: &Value, fallback_idx: usize) -> Option<EvalRecord> {
    let obj = val.as_object()?;

    let id = obj
        .get("id")
        .or_else(|| obj.get("case_id"))
        .or_else(|| obj.get("name"))
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
        .unwrap_or_else(|| format!("case_{fallback_idx:04}"));

    let category = obj
        .get("category")
        .or_else(|| obj.get("stratum"))
        .or_else(|| obj.get("tag"))
        .or_else(|| obj.get("suite"))
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
        .unwrap_or_else(|| "default".to_string());

    let (pass, score) = if let Some(pass_val) = obj.get("pass").and_then(Value::as_bool) {
        (pass_val, if pass_val { 1.0 } else { 0.0 })
    } else if let Some(verdict) = obj.get("verdict").and_then(Value::as_str) {
        let p = verdict.eq_ignore_ascii_case("pass") || verdict.eq_ignore_ascii_case("success");
        (p, if p { 1.0 } else { 0.0 })
    } else if let Some(score_num) = obj.get("score").and_then(Value::as_f64) {
        (score_num >= 0.7, score_num)
    } else {
        (true, 1.0)
    };

    let latency_ms = obj.get("latency_ms").and_then(Value::as_f64);
    let cost_usd = obj.get("cost_usd").and_then(Value::as_f64);

    Some(EvalRecord {
        id,
        category,
        pass,
        score,
        latency_ms,
        cost_usd,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn test_jsonl_parsing() {
        let data = r#"
{"id": "r1", "category": "retrieval", "pass": true}
{"id": "r2", "category": "retrieval", "pass": false}
{"id": "t1", "category": "tool_use", "pass": true}
"#;
        let dataset = EvalDataset::from_str(data).unwrap();
        assert_eq!(dataset.records.len(), 3);
        assert_eq!(dataset.categories().len(), 2);

        let (passed, total, rate) = dataset.category_stats("retrieval").unwrap();
        assert_eq!(passed, 1);
        assert_eq!(total, 2);
        assert!((rate - 0.5).abs() < 1e-6);
    }
}

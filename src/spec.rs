use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SpecError {
    #[error("failed to read specification file {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("failed to parse TOML specification: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("validation error: {0}")]
    Validation(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuiteHeader {
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub baseline_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerConfig {
    #[serde(default = "default_trigger_paths")]
    pub paths: Vec<String>,
}

fn default_trigger_paths() -> Vec<String> {
    vec![
        "prompts/**".to_string(),
        "**/models.toml".to_string(),
        "tools/**".to_string(),
        "retrieval/**".to_string(),
        "packages/**/prompts/**".to_string(),
    ]
}

impl Default for TriggerConfig {
    fn default() -> Self {
        Self {
            paths: default_trigger_paths(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefaultGatingConfig {
    #[serde(default = "default_max_drop")]
    pub max_drop: f64,
    pub floor: Option<f64>,
    #[serde(default = "default_min_n")]
    pub min_n: usize,
    #[serde(default = "default_alpha")]
    pub alpha: f64,
    #[serde(default = "default_require_all_categories")]
    pub require_all_categories: bool,
    #[serde(default)]
    pub strict: bool,
}

fn default_max_drop() -> f64 {
    0.02
}

fn default_min_n() -> usize {
    20
}

fn default_alpha() -> f64 {
    0.05
}

fn default_require_all_categories() -> bool {
    true
}

impl Default for DefaultGatingConfig {
    fn default() -> Self {
        Self {
            max_drop: default_max_drop(),
            floor: None,
            min_n: default_min_n(),
            alpha: default_alpha(),
            require_all_categories: default_require_all_categories(),
            strict: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CategoryConfig {
    pub floor: Option<f64>,
    pub max_drop: Option<f64>,
    pub min_n: Option<usize>,
    pub alpha: Option<f64>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeirSpec {
    pub suite: SuiteHeader,
    #[serde(default)]
    pub triggers: TriggerConfig,
    #[serde(default)]
    pub defaults: DefaultGatingConfig,
    #[serde(default)]
    pub category: BTreeMap<String, CategoryConfig>,
}

impl WeirSpec {
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, SpecError> {
        let p = path.as_ref();
        let text = fs::read_to_string(p).map_err(|e| SpecError::Io {
            path: p.display().to_string(),
            source: e,
        })?;
        Self::from_str(&text)
    }

    pub fn from_str(toml_str: &str) -> Result<Self, SpecError> {
        let spec: Self = toml::from_str(toml_str)?;
        spec.validate()?;
        Ok(spec)
    }

    pub fn validate(&self) -> Result<(), SpecError> {
        if self.suite.name.trim().is_empty() {
            return Err(SpecError::Validation(
                "suite.name must not be empty".to_string(),
            ));
        }
        if self.defaults.max_drop < 0.0 || self.defaults.max_drop > 1.0 {
            return Err(SpecError::Validation(
                "defaults.max_drop must be between 0.0 and 1.0".to_string(),
            ));
        }
        if let Some(floor) = self.defaults.floor {
            if !(0.0..=1.0).contains(&floor) {
                return Err(SpecError::Validation(
                    "defaults.floor must be between 0.0 and 1.0".to_string(),
                ));
            }
        }
        for (cat_name, cat) in &self.category {
            if let Some(floor) = cat.floor {
                if !(0.0..=1.0).contains(&floor) {
                    return Err(SpecError::Validation(format!(
                        "category.{cat_name}.floor must be between 0.0 and 1.0"
                    )));
                }
            }
            if let Some(drop) = cat.max_drop {
                if !(0.0..=1.0).contains(&drop) {
                    return Err(SpecError::Validation(format!(
                        "category.{cat_name}.max_drop must be between 0.0 and 1.0"
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn get_floor(&self, category: &str) -> Option<f64> {
        self.category
            .get(category)
            .and_then(|c| c.floor)
            .or(self.defaults.floor)
    }

    pub fn get_max_drop(&self, category: &str) -> f64 {
        self.category
            .get(category)
            .and_then(|c| c.max_drop)
            .unwrap_or(self.defaults.max_drop)
    }

    pub fn get_min_n(&self, category: &str) -> usize {
        self.category
            .get(category)
            .and_then(|c| c.min_n)
            .unwrap_or(self.defaults.min_n)
    }

    pub fn get_alpha(&self, category: &str) -> f64 {
        self.category
            .get(category)
            .and_then(|c| c.alpha)
            .unwrap_or(self.defaults.alpha)
    }
}

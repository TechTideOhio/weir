use crate::ingest::EvalDataset;
use crate::spec::WeirSpec;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LockfileError {
    #[error("failed to read file {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("failed to parse lockfile JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("lockfile drift detected: {0}")]
    Drift(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryLockEntry {
    pub records_count: usize,
    pub pass_rate: f64,
    pub floor_threshold: Option<f64>,
    pub max_drop_threshold: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeirLockfile {
    pub lock_version: String,
    pub suite_name: String,
    pub suite_version: String,
    pub spec_sha256: String,
    pub baseline_sha256: String,
    pub baseline_records_count: usize,
    pub categories: BTreeMap<String, CategoryLockEntry>,
    pub overall_lock_digest: String,
}

pub fn hash_file_framed(path: impl AsRef<Path>) -> Result<String, LockfileError> {
    let p = path.as_ref();
    let bytes = fs::read(p).map_err(|e| LockfileError::Io {
        path: p.display().to_string(),
        source: e,
    })?;
    let mut hasher = Sha256::new();
    hasher.update(b"sha256-framed-v1\n");
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(&bytes);
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn hash_bytes_framed(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"sha256-framed-v1\n");
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

impl WeirLockfile {
    pub fn generate(
        spec_path: impl AsRef<Path>,
        baseline_path: impl AsRef<Path>,
        spec: &WeirSpec,
        baseline: &EvalDataset,
    ) -> Result<Self, LockfileError> {
        let spec_sha = hash_file_framed(spec_path)?;
        let base_sha = hash_file_framed(baseline_path)?;

        let mut categories = BTreeMap::new();
        for cat in baseline.categories() {
            if let Some((_, total, rate)) = baseline.category_stats(&cat) {
                categories.insert(
                    cat.clone(),
                    CategoryLockEntry {
                        records_count: total,
                        pass_rate: rate,
                        floor_threshold: spec.get_floor(&cat),
                        max_drop_threshold: spec.get_max_drop(&cat),
                    },
                );
            }
        }

        let mut lock = Self {
            lock_version: "sha256-framed-v1".to_string(),
            suite_name: spec.suite.name.clone(),
            suite_version: spec.suite.version.clone(),
            spec_sha256: spec_sha,
            baseline_sha256: base_sha,
            baseline_records_count: baseline.records.len(),
            categories,
            overall_lock_digest: String::new(),
        };

        // Compute overall digest
        let serialized = serde_json::to_string(&lock)?;
        lock.overall_lock_digest = hash_bytes_framed(serialized.as_bytes());

        Ok(lock)
    }

    pub fn write_to_file(&self, path: impl AsRef<Path>) -> Result<(), LockfileError> {
        let p = path.as_ref();
        let json = serde_json::to_string_pretty(self)?;
        fs::write(p, json).map_err(|e| LockfileError::Io {
            path: p.display().to_string(),
            source: e,
        })?;
        Ok(())
    }

    pub fn read_from_file(path: impl AsRef<Path>) -> Result<Self, LockfileError> {
        let p = path.as_ref();
        let content = fs::read_to_string(p).map_err(|e| LockfileError::Io {
            path: p.display().to_string(),
            source: e,
        })?;
        let lock: Self = serde_json::from_str(&content)?;
        Ok(lock)
    }

    pub fn verify(
        &self,
        spec_path: impl AsRef<Path>,
        baseline_path: impl AsRef<Path>,
    ) -> Result<(), LockfileError> {
        let current_spec_sha = hash_file_framed(spec_path)?;
        if current_spec_sha != self.spec_sha256 {
            return Err(LockfileError::Drift(format!(
                "Spec digest mismatch: expected {}, found {}",
                self.spec_sha256, current_spec_sha
            )));
        }

        let current_base_sha = hash_file_framed(baseline_path)?;
        if current_base_sha != self.baseline_sha256 {
            return Err(LockfileError::Drift(format!(
                "Baseline digest mismatch: expected {}, found {}",
                self.baseline_sha256, current_base_sha
            )));
        }

        Ok(())
    }
}

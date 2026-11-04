use regex::Regex;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TriggerError {
    #[error("failed to read file list from {path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("regex compile error for pattern {pattern}: {source}")]
    Regex {
        pattern: String,
        source: regex::Error,
    },
    #[error("git diff command execution failed: {0}")]
    Git(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerResult {
    pub triggered: bool,
    pub total_files_scanned: usize,
    pub matched_files: Vec<String>,
    pub matched_patterns: Vec<String>,
    pub unmatched_files: Vec<String>,
    pub configured_patterns: Vec<String>,
}

pub fn glob_to_regex(glob: &str) -> Result<Regex, regex::Error> {
    let normalized = glob.replace('\\', "/");
    let mut pattern = String::from("^");
    let mut chars = normalized.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '*' => {
                if chars.peek() == Some(&'*') {
                    chars.next();
                    if chars.peek() == Some(&'/') {
                        chars.next();
                        pattern.push_str("(?:.*/)?");
                    } else {
                        pattern.push_str(".*");
                    }
                } else {
                    pattern.push_str("[^/]*");
                }
            }
            '?' => {
                pattern.push_str("[^/]");
            }
            '.' | '+' | '(' | ')' | '{' | '}' | '[' | ']' | '^' | '$' | '|' => {
                pattern.push('\\');
                pattern.push(c);
            }
            _ => {
                pattern.push(c);
            }
        }
    }
    pattern.push('$');
    Regex::new(&pattern)
}

pub fn check_triggers(
    patterns: &[String],
    changed_files: &[String],
) -> Result<TriggerResult, TriggerError> {
    let mut compiled_patterns = Vec::new();
    for p in patterns {
        let re = glob_to_regex(p).map_err(|e| TriggerError::Regex {
            pattern: p.clone(),
            source: e,
        })?;
        compiled_patterns.push((p.clone(), re));
    }

    let mut matched_files = Vec::new();
    let mut matched_patterns = std::collections::BTreeSet::new();
    let mut unmatched_files = Vec::new();

    for file in changed_files {
        let normalized = file.trim().replace('\\', "/");
        if normalized.is_empty() {
            continue;
        }

        let mut matched = false;
        for (pat_str, re) in &compiled_patterns {
            if re.is_match(&normalized) {
                matched = true;
                matched_patterns.insert(pat_str.clone());
            }
        }

        if matched {
            matched_files.push(normalized);
        } else {
            unmatched_files.push(normalized);
        }
    }

    let triggered = !matched_files.is_empty();

    Ok(TriggerResult {
        triggered,
        total_files_scanned: changed_files.len(),
        matched_files,
        matched_patterns: matched_patterns.into_iter().collect(),
        unmatched_files,
        configured_patterns: patterns.to_vec(),
    })
}

pub fn read_files_from_list(path: impl AsRef<Path>) -> Result<Vec<String>, TriggerError> {
    let p = path.as_ref();
    let content = fs::read_to_string(p).map_err(|e| TriggerError::Io {
        path: p.display().to_string(),
        source: e,
    })?;
    let files: Vec<String> = content
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    Ok(files)
}

pub fn get_git_changed_files(base_ref: &str) -> Result<Vec<String>, TriggerError> {
    let output = std::process::Command::new("git")
        .args(["diff", "--name-only", base_ref])
        .output()
        .map_err(|e| TriggerError::Git(format!("Failed to spawn git diff: {e}")))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(TriggerError::Git(format!(
            "git diff failed with code {:?}: {}",
            output.status.code(),
            err
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let files: Vec<String> = stdout
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

    Ok(files)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn test_glob_matching() {
        let re1 = glob_to_regex("prompts/**").unwrap();
        assert!(re1.is_match("prompts/v1/system.md"));
        assert!(re1.is_match("prompts/eval.json"));
        assert!(!re1.is_match("src/prompts.rs"));

        let re2 = glob_to_regex("**/models.toml").unwrap();
        assert!(re2.is_match("models.toml"));
        assert!(re2.is_match("config/models.toml"));
        assert!(re2.is_match("apps/api/config/models.toml"));
        assert!(!re2.is_match("config/models.json"));

        let re3 = glob_to_regex("packages/**/prompts/**").unwrap();
        assert!(re3.is_match("packages/core/prompts/judge.txt"));
        assert!(!re3.is_match("packages/core/src/main.rs"));
    }

    #[test]
    fn test_trigger_detection() {
        let patterns = vec![
            "prompts/**".to_string(),
            "**/models.toml".to_string(),
            "tools/**".to_string(),
        ];
        let files = vec![
            "src/main.rs".to_string(),
            "prompts/judge.md".to_string(),
            "docs/README.md".to_string(),
        ];

        let result = check_triggers(&patterns, &files).unwrap();
        assert!(result.triggered);
        assert_eq!(result.matched_files, vec!["prompts/judge.md".to_string()]);
        assert_eq!(result.matched_patterns, vec!["prompts/**".to_string()]);
        assert_eq!(result.unmatched_files.len(), 2);
    }
}

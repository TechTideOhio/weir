# Changelog

All notable changes to `weir` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-11-04

### Added
- Initial release of `weir` as Tool 12 of The Complete TideOS Eval Kit.
- PR trigger path scanner detecting changes across prompts, models, tools, and retrieval configurations.
- Multi-category regression gate with exact McNemar paired test and Wilson score intervals.
- Zero-global-score masking design: independent per-category evaluation preventing cross-category hiding.
- PR comment and GitHub Actions `$GITHUB_STEP_SUMMARY` Markdown report generation.
- Cryptographic `sha256-framed-v1` lockfile generation and verification.
- Repository hygiene auditor enforcing OSS governance and typography rules.
- Preconfigured CI template emitter for automated GitHub Actions PR gating.
- Canonical `HarnessEnvelope<T>` JSON envelope output across all subcommands.

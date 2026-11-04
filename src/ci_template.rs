pub fn generate_ci_workflow(paths: &[String]) -> String {
    let mut path_lines = String::new();
    for p in paths {
        path_lines.push_str(&format!("      - '{p}'\n"));
    }

    format!(
        r#"name: Eval Regression Gate

on:
  pull_request:
    branches: [main]
    paths:
{path_lines}

jobs:
  eval-gate:
    name: Weir Per-Category Regression Gate
    runs-on: ubuntu-latest
    permissions:
      contents: read
      pull-requests: write

    steps:
      - name: Checkout Repository
        uses: actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683
        with:
          fetch-depth: 0

      - name: Setup Rust Toolchain
        uses: dtolnay/rust-toolchain@683b588c487a69d01f6c6ddf40f036ff682cc2c8
        with:
          toolchain: stable

      - name: Build / Install weir
        run: |
          cargo install --path Tools/weir || cargo build --release --manifest-path Tools/weir/Cargo.toml

      - name: Check Triggered Paths
        run: |
          weir changed --base origin/main

      - name: Run Candidate Evaluation Suite
        run: |
          echo "Running eval runner for changed paths..."
          # Replace with your project eval command, e.g.:
          # pnpm run eval:ci --output candidate_results.jsonl

      - name: Evaluate Weir Regression Gate
        id: gate
        run: |
          weir gate \
            --spec weir.toml \
            --baseline packs/fixtures/baseline.jsonl \
            --candidate candidate_results.jsonl \
            --markdown weir-summary.md

      - name: Publish Step Summary
        if: always()
        run: |
          if [ -f weir-summary.md ]; then
            cat weir-summary.md >> $GITHUB_STEP_SUMMARY
          fi
"#
    )
}

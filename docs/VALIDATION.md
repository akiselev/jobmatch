# Validation and release checks

## Checks performed on this source bundle

The construction environment did not contain a Rust compiler/Cargo installation and outbound package downloads were unavailable. As a result, this bundle has **not** been represented as compiler-validated.

The following checks were performed locally on the generated source:

- parsed `Cargo.toml` and all example JSON files;
- created the complete SQLite schema with SQLite 3.46, including the FTS5 table;
- inserted a representative job and exercised the FTS5/BM25/status-filter query shape;
- syntax-checked both shell scripts with `bash -n`;
- checked Rust source delimiter balance while ignoring strings/comments;
- checked the `fastembed` 5.17.4 APIs and model enum names used here against the current upstream source;
- checked that the migration and documented JSON profile shape agree with the implementation.

These checks catch packaging/schema/interface errors but are not a substitute for `cargo check`.

## Required first check on a Rust machine

Run from the repository root:

```bash
./scripts/check.sh
```

That executes formatting verification, `cargo check --all-targets`, the non-ML test configuration, and the default ONNX-backed tests. To validate the optional Qwen/Candle adapter too:

```bash
JOBMATCH_CHECK_QWEN3=1 ./scripts/check.sh
```

The first default-feature build may download ONNX Runtime build artifacts. The first model invocation downloads the selected model into the model cache.

## Runtime smoke test

After the build checks:

```bash
cargo run -- init
cargo run -- profile import default examples/profile.json --replace
cargo run -- sync jobdisco
cargo run -- index --model bge-small-en-v1.5-q
cargo run -- model doctor --model bge-small-en-v1.5-q --reranker bge-reranker-base
cargo run -- rank --profile default --top 20 --jsonl
```

If the production corpus is large, run `index --limit 100` first to validate model inference before starting the complete indexing pass.

## Degree-gate change validation

The lexical/non-ML configuration was compiled and exercised with
`cargo test --locked --no-default-features`: 9 passing tests (7 unit tests, the
existing SQLite smoke test, and a CLI integration test using a synthetic
profile and postings). The CLI test covers optional gating, scoring-budget
backfill, maintained visibility of review/alternative/preferred/no-statement
postings, and verbatim degree evidence in `explain`. The default ONNX and optional
Qwen configurations were not exercised in this validation.

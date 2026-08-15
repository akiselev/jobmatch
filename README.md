# jobmatch

`jobmatch` is a local-first Rust CLI that ranks a large corpus of job postings against a **candidate knowledge base**, not merely a resume file. It is designed to sit directly downstream of [`jobdisco`](https://github.com/akiselev/jobdisco) and upstream of an agent/human review funnel.

```text
Common Crawl / ATS / career sites
            |
            v
        jobdisco
   discovery + corpus
            |
            | jobdisco job export
            v
        jobmatch
 candidate facts + retrieval
 evidence scoring + reranking
            |
            | JSON / JSONL
            v
        Pi harness
  review -> tailor -> apply
```

The core question is not "does this resume look like this job description?". It is:

> For each important job requirement, what evidence do we possess that the candidate can do it, and how attractive/actionable is this job overall?

## Highlights

- Rust CLI with SQLite/WAL state under XDG/platform application directories.
- Direct ingestion from `jobdisco job export` or any compatible JSONL snapshot.
- Candidate profiles represented as hundreds or thousands of typed facts: roles, skills, employment evidence, projects, achievements, domains, preferences, constraints, and education.
- SQLite FTS5/BM25 lexical retrieval.
- Optional local dense embeddings through `fastembed-rs` + ONNX Runtime.
- Optional Qwen3-Embedding-0.6B / 512d through Candle (`--features qwen3`).
- Exact flat cosine scan over cached job vectors: simple and deterministic for tens/hundreds of thousands of jobs.
- Reciprocal-rank fusion of lexical and dense retrieval.
- Requirement extraction and requirement -> candidate-fact evidence scoring.
- BGE cross-encoder reranking through ONNX Runtime on only the top candidate set.
- Versioned ranking policies.
- Persisted score runs and human/agent feedback for later learning-to-rank.
- JSON/JSONL interfaces intended to be safe for coding/search agents to consume.

## Build

Default build: ONNX embedding and reranker support.

```bash
cargo build --release
cargo install --path .
```

CPU-first Qwen3 support:

```bash
cargo build --release --features qwen3
```

A deliberately small no-ML build is also possible. It retains FTS5 and structural/evidence scoring:

```bash
cargo build --release --no-default-features
```

## Quick start with jobdisco

```bash
jobmatch init

# Copy the complete jobdisco corpus into jobmatch's independent SQLite DB.
jobmatch sync jobdisco

# Populate candidate knowledge. See examples/profile.json.
jobmatch profile import default examples/profile.json --replace

# Download the default quantized ONNX model on first use and embed stale jobs.
jobmatch index --model bge-small-en-v1.5-q --profile default

# Rank. The reranker is downloaded lazily on first use.
jobmatch rank \
  --profile default \
  --model bge-small-en-v1.5-q \
  --top 100 \
  --jsonl > shortlist.jsonl
```

For a cheap first pass that does not load ML models:

```bash
jobmatch rank --profile default --no-dense --no-rerank --top 200 --jsonl
```

Inspect one job and the evidence jobmatch found:

```bash
jobmatch explain --profile default job_012345
jobmatch --json score --profile default job_012345
```

Record funnel feedback:

```bash
jobmatch feedback add job_012345 accepted --profile default --reason strong-fit
jobmatch feedback add job_999999 rejected --profile default --reason wrong-seniority
jobmatch feedback add job_777777 interview --profile default
```

## Why jobmatch is separate from jobdisco

`jobdisco` owns the durable discovery corpus and workflow metadata. Matching is a different subsystem with different dependencies, caches, model versions, profile state, experiments, and feedback. Keeping a separate DB means:

- discovery can run without any ML runtime;
- changing an embedding/reranker cannot corrupt discovery state;
- one `jobdisco` corpus can be evaluated against multiple candidate profiles;
- ranking experiments can be deleted/rebuilt independently;
- agents retain a stable JSON boundary between the two programs.

A normal sync is safe to repeat. `jobdisco`'s `content_hash` is retained. `jobmatch index` only embeds a job when `(job id, model, content_hash)` is stale or absent.

## Candidate facts

A resume is a presentation artifact, not the source of truth. Store atomic evidence in the profile:

```bash
jobmatch fact add default \
  --kind skill \
  --text 'TypeScript' \
  --source resume

jobmatch fact add default \
  --kind experience \
  --text 'Migrated a large production JavaScript frontend to TypeScript and improved build/test tooling.' \
  --source employment:metabase \
  --tag frontend \
  --tag typescript

jobmatch fact add default \
  --kind target-role \
  --text 'Senior frontend engineer; senior software engineer working on developer tools' \
  --source preference
```

Fact kinds:

- `target-role`: role families the candidate is intentionally seeking.
- `skill`: technologies, methods, tools, and explicit capabilities.
- `experience`: employment/project evidence that demonstrates a capability.
- `project`: substantial side/open-source/research project evidence.
- `achievement`: particularly strong quantified or differentiating evidence.
- `domain`: domains such as payments, healthcare, CAD, developer tooling.
- `preference`: positive signals such as remote work or systems-heavy products.
- `constraint`: strong eligibility or practical constraints. Current v0.1 structural scoring stores these; hard policy enforcement should still be passed as rank flags where implemented.
- `education`: degrees/certifications/coursework.
- `other`: useful context that does not fit another category.

`weight` describes how important/reliable that evidence should be during matching. `confidence` describes how certain the system is that the fact itself is true. Agents should keep those concepts distinct.

## Ranking pipeline

Default flow:

```text
all active jobs
    |
    +-- FTS5/BM25 -------------------------+
    |                                      |
    +-- dense exact cosine scan -----------+--> reciprocal-rank fusion
                                                   |
                                                   v
                                           top score_k (500)
                                                   |
                                      structured feature scoring
                                      requirement -> fact evidence
                                                   |
                                                   v
                                           top rerank_k (100)
                                                   |
                                         BGE cross-encoder
                                                   |
                                                   v
                                             top N output
```

Important defaults:

- lexical retrieval: top 5,000
- dense retrieval: top 5,000
- structural/evidence scoring: top 500
- cross-encoder reranking: top 100
- returned shortlist: top 100

These are tunable because early stages should optimize recall. For a corpus of 20k-100k jobs, the default exact dense scan avoids introducing approximate-nearest-neighbor recall errors. Add ANN only after measurements show the flat scan is a bottleneck.

## Default score

`default-v1` is intentionally interpretable:

```text
lexical_fit                 0.10
semantic_fit                0.17
title_role_fit              0.12
skill_fit                   0.16
experience_evidence_fit     0.23
domain_fit                  0.06
interest_fit                0.07
remote_fit                  0.04
reranker_fit                0.05
missing required penalty   -0.08 each
```

The score is a prioritization heuristic, not a calibrated probability. Each component is exposed in JSON. Do not make irreversible application decisions from `rank_score` alone.

Requirement evidence is extracted conservatively from bullet-like lines and requirement/preference language. Every extracted requirement is matched against candidate evidence facts, and the best supporting fact is returned. This v0.1 implementation uses lexical concept overlap for explainability and low cost; the storage/output format is deliberately compatible with adding an embedding or cross-encoder evidence matcher later.

## Models

Run:

```bash
jobmatch model list
```

The default is `bge-small-en-v1.5-q`: a quantized 384-dimensional ONNX encoder that is reasonable on old CPUs. Alternatives include BGE Base, GTE Base, BGE-M3, and a very small MiniLM baseline.

The default cross-encoder is `bge-reranker-v2-m3`.

With the `qwen3` Cargo feature:

```bash
jobmatch index --model qwen3-embedding-0.6b:512
jobmatch rank --model qwen3-embedding-0.6b:512
```

Models are downloaded on first use. The ONNX models use jobmatch's cache directory. `fastembed` also honors its standard `HF_HOME`, `HF_ENDPOINT`, and `FASTEMBED_CACHE_DIR` environment behavior.

Before a large indexing pass:

```bash
jobmatch model doctor --model bge-small-en-v1.5-q --reranker bge-reranker-v2-m3
```

## Jobdisco synchronization

Direct:

```bash
jobmatch sync jobdisco
```

Equivalent pipeline with an inspectable intermediate file:

```bash
jobdisco job export --all --limit 1000000 > jobs.jsonl
jobmatch sync jsonl jobs.jsonl
```

Active jobs only:

```bash
jobmatch sync jobdisco --active-only
```

A filtered workflow status:

```bash
jobmatch sync jobdisco --status new
```

Do not use `--authoritative` for a filtered or truncated JSONL snapshot. Authoritative mode marks locally known jobs absent from the snapshot inactive.

The current jobdisco CLI does not expose a cursor/change-feed command. A full export therefore remains the simplest synchronization contract. Because embeddings use content hashes, a full sync does **not** imply a full re-index.

## Agent documentation

Start with [`AGENTS.md`](AGENTS.md). Detailed interfaces:

- [`docs/AGENT_WORKFLOW.md`](docs/AGENT_WORKFLOW.md): operational procedure for a Pi/job-search agent.
- [`docs/JOBDISCO_INTEGRATION.md`](docs/JOBDISCO_INTEGRATION.md): corpus ownership and synchronization semantics.
- [`docs/SCORING.md`](docs/SCORING.md): scoring, evidence, thresholds, and interpretation.
- [`docs/MODELS.md`](docs/MODELS.md): runtime/model choices and CPU-oriented deployment.
- [`docs/PROFILE_SCHEMA.md`](docs/PROFILE_SCHEMA.md): candidate-fact design and ingestion rules.
- [`docs/JSON_CONTRACT.md`](docs/JSON_CONTRACT.md): machine-readable command/output contract.
- [`docs/EVALUATION.md`](docs/EVALUATION.md)
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)
- [`docs/VALIDATION.md`](docs/VALIDATION.md): building a personalized benchmark and eventually learning-to-rank.

## Data paths

```bash
jobmatch paths
```

`--home /some/path` or `JOBMATCH_HOME=/some/path` gives agents/tests a completely isolated state directory.

## Development status

This archive is an initial production-oriented implementation. Important next steps are deliberately measurable rather than architectural rewrites:

1. build a labeled personal evaluation set from accept/reject/review outcomes;
2. measure recall at each cascade gate;
3. benchmark BGE/GTE/Qwen/BGE-M3 on that set;
4. add semantic requirement-to-evidence matching if it produces measurable gains;
5. add JobBERT/WorkRB-derived role and skill normalization features;
6. train a small learning-to-rank model from accumulated feedback;
7. add an incremental `jobdisco job changes --after-event ...` source when jobdisco exposes one.

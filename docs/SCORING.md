# Scoring and evidence

## Retrieval and scoring are separate

A job can fail to appear because it did not survive retrieval, or it can survive retrieval and receive a low fit score. Keep those stages distinct when evaluating the system.

### Retrieval

1. FTS5/BM25 retrieves jobs with exact lexical overlap.
2. Dense embedding cosine retrieves semantic neighbors when vectors exist.
3. Reciprocal-rank fusion combines their rankings.

RRF uses rank position rather than raw score because BM25 and cosine are not directly comparable.

### Structured scoring

For the top `score_k` fused jobs, jobmatch computes:

- `lexical_fit`
- `semantic_fit`
- `title_role_fit`
- `skill_fit`
- `experience_evidence_fit`
- `domain_fit`
- `interest_fit`
- `remote_fit`
- `reranker_fit`

The default policy is a weighted sum minus a penalty for heuristically unmatched required requirements.

## Requirement extraction

v0.1 extracts candidate requirements from:

- bullet lines;
- lines containing phrases such as `required`, `must`, `minimum`, `at least`, `proficient`, and `years of`;
- preferred markers such as `nice to have`, `bonus`, and `preferred`.

It intentionally does not pretend this heuristic is a formal parser.

Each requirement is matched to candidate facts of kinds:

- experience
- project
- achievement
- skill
- education

The strongest supporting fact is returned.

## Missing requirements

`missing_required` means:

> the current low-cost evidence matcher did not find candidate evidence above its threshold.

It does **not** mean:

> the candidate definitely lacks this qualification.

Agents should treat it as a review signal. The extractor can split or classify text incorrectly, and evidence may be absent from the current profile.

## Score calibration

Scores are bounded to 0..1 for ergonomics but are not probabilities. Do not interpret `0.82` as an 82% chance of interview.

Compare ranks within the same model/policy configuration. When evaluating across runs, retain:

- embedding model
- reranker
- policy
- profile version/fact corpus
- corpus timestamp

`score_runs` persists model, reranker, policy and options. A future profile hash should be added before training personalized models.

## Why exact dense scan

For 100,000 jobs at 384 dimensions, FP32 vectors are roughly 154 MB before SQLite/storage overhead. A flat scan is entirely reasonable for an interactive batch-ranking CLI and has exact recall.

Approximate nearest-neighbor indexing should be added only if measured latency makes it useful. It should then be benchmarked on recall@K, not merely query latency.

## Policy customization

Export the default policy:

```bash
jobmatch policy show default > policy.json
```

Edit values and store it:

```bash
jobmatch policy put high-interest policy.json
jobmatch rank --policy high-interest ...
```

Keep policy changes versioned. A policy should capture preference/utility tradeoffs, not fabricate evidence.

## Optional posting-side degree gate

Use this when a search must specifically avoid mandatory college-degree postings
that do not explicitly accept practical/professional experience in place of the
degree:

```bash
jobmatch rank --degree-gate --no-dense --no-rerank --top 250 --jsonl
```

It is off by default, independent of the numeric ranking policy and candidate
facts, and does not assume anything about the candidate's credentials. It only
vetoes `required_without_experience_alternative`. Preferred degrees, explicit
experience alternatives, no stated degree, and ambiguous postings remain in the
retrieval candidate set. The gate continues through fused candidates to fill
`score_k` where possible; normal retrieval limits still apply. Diagnostics report
how many scoring candidates were excluded. The assessment and verbatim posting
excerpts are available in each row's `metadata.degree_requirement` and via
`jobmatch explain JOB_ID`, including jobs excluded by the gate.

The classifier is intentionally conservative. Flattened HTML, odd abbreviations,
missing/incomplete job descriptions, and alternatives separated across paragraphs
can be ambiguous. A `review` outcome must be checked at the official posting
before making a degree eligibility claim. Even `not_stated` is only an
observation on the imported text, not proof the employer lacks a requirement.
Explicit experience equivalency does not prove the candidate satisfies the
required amount or domain of experience. Never use this gate for automatic
rejection, workflow-state edits, applications, or credential inference.

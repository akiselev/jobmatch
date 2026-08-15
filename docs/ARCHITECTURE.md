# Architecture

`jobmatch` is a local-first ranking subsystem between `jobdisco` and the higher-level job-search agent.

```text
jobdisco (discover + normalize + workflow metadata)
        |
        | JSONL: `jobdisco job export`
        v
jobmatch (candidate context + retrieval + evidence + ranking)
        |
        | JSON/JSONL ranked jobs with explanations
        v
Pi / ai-job-search (review, tailor, apply, human gates)
```

## Boundary

`jobdisco` remains the source of truth for discovered jobs and workflow state. `jobmatch` keeps a read-oriented local snapshot plus model-derived data. It does not scrape employers, submit applications, or silently mutate `jobdisco` statuses.

The snapshot is keyed by the stable job ID and preserves `jobdisco`'s `content_hash`. Embeddings are keyed by `(entity kind, entity ID, model, content hash)`, so a repeated full sync does not require recomputing unchanged vectors.

## Candidate representation

The candidate is represented as atomic, provenance-bearing facts rather than one resume string. Facts have a kind, text, weight, confidence, source, and tags. This lets agents retain context that does not fit in a conventional resume and lets scoring explain which fact supported which requirement.

Keep factual evidence separate from preferences and constraints. Agents should not turn an inference into an `experience` fact unless there is evidence for it; use a lower confidence or a distinct source for inferred context.

## Ranking cascade

The default pipeline is deliberately asymmetric in cost:

1. SQLite FTS5/BM25 retrieves a broad lexical candidate set.
2. Cached dense job embeddings are scanned exactly and retrieve a semantic set.
3. Reciprocal-rank fusion merges lexical and semantic retrieval without assuming comparable raw scores.
4. Structured scoring evaluates role/title fit, skills, requirement-to-fact evidence, domain, preferences, and remote fit for the fused set.
5. An optional cross-encoder reranks only the highest-ranked subset.
6. A versioned ranking policy produces the final score and a complete score run is persisted.

Early stages optimize recall. The expensive reranker never needs to evaluate the entire corpus.

## Vector storage

Version 0.1 stores vectors as little-endian `f32` BLOBs in SQLite and performs exact cosine scans. This is intentionally simple and deterministic for tens of thousands to low hundreds of thousands of jobs. An mmap vector store or ANN index can replace this behind the store boundary if profiling shows that exact scans are materially expensive.

## Requirement evidence

Requirement extraction in 0.1 is deterministic and conservative: bullet-like lines and sentences containing requirement/preference markers are selected. Evidence is matched against candidate `experience`, `project`, `achievement`, `skill`, and `education` facts.

This is an explainability feature and ranking signal, not a claim that a posting's requirements have been perfectly parsed. `missing_required` is therefore a triage signal. Agents must inspect evidence before treating it as a hard disqualification.

## Failure semantics

`sync jobdisco` is non-authoritative. Rows successfully emitted by `jobdisco job export` can be upserted, but absence is never interpreted as deletion. This protects against truncated exports and subprocess failures.

`sync jsonl --authoritative` is the explicit complete-snapshot operation. Only that mode marks previously active rows absent from the supplied snapshot inactive.

Model download/inference failures fail the command and leave previously cached embeddings intact. Index writes are per vector; rerunning `index` resumes by selecting only missing/stale `(model, content_hash)` entries.

## Extension points

The primary extension seams are:

- `ml.rs`: additional embedding and reranking backends;
- `scoring.rs`: additional interpretable features;
- `text.rs`: improved requirement/technical-token extraction;
- `store.rs`: alternate vector/search storage;
- ranking policies: user-specific objective weighting;
- feedback: future learning-to-rank training data.

A future JobBERT/work-domain encoder should become another feature source or model adapter rather than replacing the generic retrieval pipeline. A learned personalized ranker should consume the interpretable component vector and feedback history, preserving the JSON contract exposed to agents.

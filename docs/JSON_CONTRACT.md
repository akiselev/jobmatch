# JSON and agent contract

## General rules

- `--json` is a global flag for control/single-result commands where a human form exists.
- `rank --jsonl` prints one `RankedJob` per stdout line.
- stdout is data; progress/diagnostics go to stderr.
- stable job IDs come from jobdisco.
- stable fact IDs come from jobmatch.

## Rank row

Representative shape:

```json
{
  "job_id": "job_...",
  "company": "Example",
  "title": "Senior Software Engineer",
  "canonical_url": "https://...",
  "apply_url": "https://...",
  "rank_score": 0.78,
  "components": {
    "lexical_fit": 0.8,
    "semantic_fit": 0.85,
    "title_role_fit": 0.9,
    "skill_fit": 0.7,
    "experience_evidence_fit": 0.74,
    "domain_fit": 0.5,
    "interest_fit": 0.6,
    "remote_fit": 1.0,
    "reranker_fit": 0.81
  },
  "evidence": [
    {
      "requirement": "Strong TypeScript experience",
      "required": true,
      "score": 0.76,
      "fact_id": "fact_...",
      "fact_text": "..."
    }
  ],
  "missing_required": [],
  "metadata": {
    "active": true,
    "status": "new",
    "location": "Remote",
    "run_id": "run_..."
  }
}
```

Agents should key on named fields, not field order.

## Exit behavior

Commands use non-zero exit codes for errors through Rust `Result` propagation. Agents should check exit status before consuming output.

## Compatibility

Input parsing for jobdisco rows ignores unknown JSON fields. This lets jobdisco extend its job schema without breaking jobmatch.

Output schema is expected to grow additively during 0.x. Agents should ignore fields they do not understand.

# Agent workflow

This document describes the intended operating loop for an agent using `jobdisco` and `jobmatch` as tools in a job-search harness.

## 1. Discovery is upstream

An agent should begin by making sure jobdisco has reasonably fresh discovery state. The exact discovery cadence is independent of matching.

```bash
jobdisco --json stats
jobdisco scan due --limit 64
```

If discovery is being bootstrapped:

```bash
jobdisco scan common-crawl --crawl latest --only greenhouse,lever,ashby,workable
jobdisco scan due --limit 128
```

The agent does not need to understand ATS pagination, browser rendering, Common Crawl, or jobdisco's SQLite schema.

## 2. Synchronize

```bash
jobmatch --json sync jobdisco
```

Expected JSON:

```json
{
  "seen": 18542,
  "inserted": 413,
  "updated": 61,
  "unchanged": 18068,
  "marked_inactive": 0
}
```

A high unchanged count is normal.

## 3. Index changed jobs

```bash
jobmatch --json index --model bge-small-en-v1.5-q
```

Indexing is content-addressed by jobdisco's job `content_hash` plus model ID. It is safe to run after every synchronization.

If the agent wants to compare models, index both independently:

```bash
jobmatch index --model bge-small-en-v1.5-q
jobmatch index --model gte-base-en-v1.5-q
```

## 4. Broad ranking

Use a broad shortlist first:

```bash
jobmatch rank \
  --profile default \
  --status new \
  --top 250 \
  --lexical-k 5000 \
  --dense-k 5000 \
  --score-k 500 \
  --rerank-k 100 \
  --jsonl
```

The agent should assume retrieval gates are recall-oriented. The rank is designed to save expensive reasoning, not eliminate all human/LLM judgment.

## 5. Agent adjudication

For each promising rank row:

```bash
jobmatch --json score --profile default JOB_ID
jobdisco --json job get JOB_ID
```

The first command explains candidate fit. The second is the source-of-truth posting/workflow record.

Recommended agent adjudication fields:

```json
{
  "job_id": "job_...",
  "decision": "accept|reject|defer|human-review",
  "decision_confidence": 0.0,
  "reasons": [],
  "manual_checks": [],
  "candidate_facts_to_verify": []
}
```

Do not invent candidate evidence. If the job looks good but candidate context is incomplete, flag the missing context rather than creating a supportive fact.

## 6. Write workflow decisions to jobdisco

Accepted lead:

```bash
jobdisco --json job status accepted JOB_ID
jobdisco --json job tag JOB_ID --add match:accepted --add funnel:lead
```

Rejected lead:

```bash
jobdisco --json job status rejected JOB_ID
jobdisco --json job note JOB_ID --text 'Rejected in lead review: role is primarily people management.'
```

Deferred:

```bash
jobdisco --json job status deferred JOB_ID
```

Do not overload jobmatch feedback as the operational workflow state.

## 7. Record ranking labels

Also record useful supervision in jobmatch:

```bash
jobmatch feedback add JOB_ID accepted --profile default --reason strong-fit
jobmatch feedback add JOB_ID rejected --profile default --reason wrong-role-family
```

Later funnel outcomes are higher-value labels:

```bash
jobmatch feedback add JOB_ID recruiter-response --profile default
jobmatch feedback add JOB_ID screen --profile default
jobmatch feedback add JOB_ID interview --profile default
jobmatch feedback add JOB_ID offer --profile default
```

These events should eventually feed a time-aware learning-to-rank model.

## 8. Tailoring is downstream

Only accepted jobs should enter expensive tailoring. A tailoring agent can use `result.evidence` to retrieve the candidate facts that best address requirements.

Suggested sequence:

1. `jobmatch score JOB_ID --json`
2. collect high-scoring `fact_id`s from `evidence`
3. retrieve any additional profile facts with `jobmatch fact list default --json`
4. fetch source job with `jobdisco job get JOB_ID --json`
5. generate targeted resume/CV artifacts
6. human bulk review
7. transition jobdisco status to `ready` or back to `deferred/rejected`

## 9. Repeated operation

A normal recurring cycle can be scripted as:

```bash
set -euo pipefail
jobdisco scan due --limit 64
jobmatch sync jobdisco
jobmatch index --model bge-small-en-v1.5-q
jobmatch rank --profile default --status new --top 250 --jsonl
```

Avoid automatically running application submission from this script. Lead generation, tailoring, and submission remain distinct funnel stages.

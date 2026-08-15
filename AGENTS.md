# AGENTS.md — operating jobmatch with jobdisco

This file is normative guidance for autonomous agents using `jobdisco` + `jobmatch`.

## System ownership

Treat each program as an authority for a different concern:

- `jobdisco`: **what jobs exist** and discovery/workflow state attached to postings.
- `jobmatch`: **how well a job matches one candidate profile, why, and what ranking experiments/feedback exist**.
- job-search/Pi harness: **what action to take**: review, reject, tailor, apply, wait, ask human.

Never edit the jobdisco SQLite DB directly from a jobmatch/search agent. Never treat jobmatch's copied `jobs` table as discovery source-of-truth.

## Standard agent cycle

Use this sequence for a normal ranking cycle:

```bash
# 1. Refresh discovery outside jobmatch as appropriate.
jobdisco scan due --limit 64

# 2. Synchronize normalized jobs.
jobmatch --json sync jobdisco

# 3. Embed only new/changed postings.
jobmatch --json index --model bge-small-en-v1.5-q

# 4. Rank new workflow-state jobs.
jobmatch rank \
  --profile default \
  --model bge-small-en-v1.5-q \
  --status new \
  --top 250 \
  --jsonl > /tmp/jobmatch-shortlist.jsonl

# 5. Agent reasons deeply only about the shortlist.
```

Do **not** send all tens of thousands of job descriptions to an LLM. `jobmatch` is the recall-preserving narrowing stage.

## Candidate profile maintenance

The profile is a durable knowledge base. Add facts when reliable new candidate information appears.

Good fact:

```json
{"kind":"experience","text":"Rewrote a production expression parser and its frontend integration while working at Metabase.","source":"resume+candidate","confidence":1.0,"tags":["parser","frontend"]}
```

Bad fact:

```json
{"kind":"experience","text":"Probably world-class at compiler architecture and could run a 100-person org.","source":"agent-inference","confidence":0.9}
```

Rules:

1. Prefer atomic evidence. One fact should normally support one coherent claim.
2. Preserve provenance in `source`.
3. Do not convert a job requirement into a candidate fact merely because it would improve a match.
4. Agent-inferred facts must use lower confidence unless verified from primary candidate evidence.
5. Keep `skill` facts concise and `experience/project/achievement` facts evidentiary.
6. Keep negative constraints explicit rather than encoding them as missing skills.
7. Do not delete historical evidence because it is not on the current one-page resume.
8. Do not add every noun from a repository README as a candidate skill. Demonstrated use is different from textual occurrence.

## Ranking semantics

`rank_score` is **not** probability of interview, offer, or candidate qualification. It is a policy-weighted priority score.

Always inspect:

- `components`
- `evidence`
- `missing_required`
- job location/remote/compensation metadata

For high-value jobs, fetch the original job from jobdisco and perform a deeper agent review before changing workflow state.

## Human-in-the-loop boundary

Recommended pipeline:

```text
jobdisco corpus
   -> jobmatch top ~250
   -> cheap agent adjudication
   -> ~50-100 candidate leads
   -> human bulk review
   -> tailoring
   -> human review of strongest tailored applications
   -> submission funnel
```

A high match score is not permission to submit. The surrounding Pi harness decides which actions are human-gated.

## Updating jobdisco workflow state

When a downstream review decides a job is worth entering the application funnel, write the workflow state back through **jobdisco's CLI**, not jobmatch:

```bash
jobdisco --json job status accepted job_ABC job_DEF
jobdisco --json job tag job_ABC --add match:high --add source:jobmatch
jobdisco --json job note job_ABC --text 'jobmatch run run_...; strong TypeScript/frontend evidence; review location manually'
```

Then later:

```bash
jobdisco --json job status tailoring job_ABC
jobdisco --json job status ready job_ABC
jobdisco --json job status applying job_ABC
jobdisco --json job status submitted job_ABC
```

`jobmatch feedback` is different. It records labels useful for evaluating/ranking models:

```bash
jobmatch feedback add job_ABC accepted --profile default
jobmatch feedback add job_DEF rejected --profile default --reason irrelevant-domain
jobmatch feedback add job_GHI interview --profile default
```

Use both where appropriate.

## Cheap mode

When model loading is undesirable:

```bash
jobmatch rank --profile default --no-dense --no-rerank --top 500 --jsonl
```

Use cheap mode for sanity checks, CI, offline operation before model caches exist, or broad recall sweeps. Do not silently compare its score distribution to an ML-backed run as though scores were calibrated identically.

## Model-backed mode

Before ranking with a dense model, index it:

```bash
jobmatch index --model bge-small-en-v1.5-q
```

Changing models creates a separate embedding namespace. It does not overwrite older embeddings.

```bash
jobmatch index --model gte-base-en-v1.5-q
jobmatch rank --model gte-base-en-v1.5-q --jsonl
```

This makes A/B evaluation straightforward.

## Output handling

Prefer `--json` for single-result/control commands and `--jsonl` for rank output.

Do not parse human-aligned tables.

Treat stderr as diagnostics/progress only. Machine data is on stdout.

A rank row contains:

- stable `job_id`
- `rank_score`
- named component scores
- requirement evidence with candidate `fact_id`
- `missing_required`
- URLs
- score `run_id` in metadata

Use stable IDs when passing jobs between agents.

## Failure behavior

If `jobmatch sync jobdisco` fails because `jobdisco` exits non-zero, rows emitted before failure may already be synchronized. This is safe because upserts are idempotent and the direct sync does not mark missing rows inactive. Fix the discovery/export failure and rerun sync.

If model download/load fails, retry after fixing connectivity/cache/runtime. A fallback lexical run is explicitly requested with `--no-dense --no-rerank`; do not pretend it is the same model run.

## Do not do these things

- Do not query jobdisco's SQLite file directly.
- Do not mark a job rejected solely because one heuristic requirement extractor reports a missing requirement.
- Do not infer protected/sensitive candidate traits for ranking.
- Do not train on feedback without preserving chronology; future outcomes leaking into old evaluation sets will give false results.
- Do not optimize precision at an early retrieval gate at the expense of recall.
- Do not use `sync jsonl --authoritative` on a truncated/filtered snapshot.
- Do not re-embed the full corpus after every sync; `index` already checks content hashes.

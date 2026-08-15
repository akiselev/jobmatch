# jobdisco integration

## Boundary

`jobdisco` is authoritative for normalized postings and discovery/workflow state. `jobmatch` holds a disposable/materialized copy of fields needed to rank.

The v0.1 integration deliberately uses the existing public CLI contract:

```bash
jobdisco job export --all --limit 1000000
```

`jobmatch sync jobdisco` launches that command and streams JSONL into a SQLite transaction.

## Fields consumed

`jobmatch` accepts the current normalized job fields and ignores future unknown fields:

- `id`
- `tenant_id`
- `ats`
- `tenant_key`
- `external_id`
- `canonical_url`
- `apply_url`
- `company`
- `title`
- `description`
- `location`
- `remote`
- `department`
- `employment_type`
- `compensation`
- `published_at`
- `active`
- `status`
- `tags`
- `notes`
- `raw`
- `content_hash`

The stable `id` is the cross-system key. `content_hash` is the model-cache invalidation key.

## Idempotency

Synchronization performs an upsert. Re-exporting an unchanged corpus is safe.

Embedding cache identity is:

```text
(kind, entity_id, model) -> (content_hash, vector)
```

`jobmatch index` selects active jobs where no vector exists for the requested model or where the stored vector's content hash differs from the current posting.

## Active/inactive state

When direct jobdisco export includes all jobs, each row's `active` field is copied. Direct synchronization does not infer absence because the export is user-limitable.

`sync jsonl --authoritative` is available for controlled complete snapshots. It marks locally active jobs absent from the snapshot inactive. Never use authoritative mode with:

- `--status` filtered export;
- an active-only export;
- a truncated export;
- a hand-picked subset.

## Workflow state

The jobdisco `status` value is copied into jobmatch so ranking can be filtered:

```bash
jobmatch rank --status new
```

Changing state remains a jobdisco operation:

```bash
jobdisco --json job status accepted JOB_ID
```

The next jobmatch sync observes that change.

## Proposed future change feed

A preferable future interface is an event cursor such as:

```bash
jobdisco job changes --after-event 189332 --jsonl
```

A change record should include at minimum:

```json
{
  "event_id": 189333,
  "kind": "job_upsert",
  "job_id": "job_...",
  "content_hash": "...",
  "active": true,
  "job": {}
}
```

and tombstone/state-change events when needed.

That improvement is not required for jobmatch correctness. Full JSONL synchronization is deliberately retained as the compatibility baseline.

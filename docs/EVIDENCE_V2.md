# Evidence-first ranking (v2)
Keep the old rank command for comparison. The v2 command is local and bounded:
```sh
cargo build --release --locked --no-default-features --features openrouter
jobmatch sync jsonl jobs.ndjson
jobmatch --json rank-v2 --profile default --degree-gate --top 0
jobmatch rank-v2 --profile default --degree-gate --top 0 --jsonl
```
All active jobs are scored before top-K, including review and ineligible rows in separate ordered lanes. `--top 0` returns all. No embeddings or network calls are made by default (explicit `--no-network` also accepted). Degree gating is a user policy, so pass `--degree-gate` explicitly; no personal education credentials are inferred.

JSONL uses the existing RankedJob row contract. `metadata.eligibility` provides status (`eligible`, `review`, `ineligible`), reason and evidence array with exact UTF-8 byte offsets and source quote. Eligible means no configured veto, **not** that all qualifications are satisfied. `metadata.public_classification` contains a versioned local parser role family, typed claim array, cache key/hit, remote_state and validated decision. Typed claim categories include education, years_experience, authorization, license_or_certification, travel, work_arrangement and qualification; modality is required/preferred/unknown. The local parser handles common section headings and identifies source lines, not logical requirements in arbitrary prose. Long or unusual formats may need human review. RequirementEvidence rows show lexical overlap, not proof, and unmatched qualifications stay unknown (not hard missing). Legacy `missing_required` remains empty in v2 for this reason. Relevance uses explicit weights: 40% title role, 35% skills, 10% domains, 10% experience/project/achievement overlap, 5% preferences. No unknown penalty, no score of actual qualification, no implied application recommendation.

## Optional OpenRouter Jev audit
```sh
# Set OPENROUTER_API_KEY securely in server-side secret storage/environment.
jobmatch rank-v2 --profile default --degree-gate --top 0 --jsonl \
  --openrouter --max-requests 100 --max-input-chars 1000000
```
Requires binary built with `openrouter` feature. Runtime opt-in and positive per-invocation budgets mandatory. `max-input-chars`, despite name, counts serialized request UTF-8 bytes including questions. Requests including failures consume budget. There is no retry and first request error disables further calls in that run; local classification remains available. Use dedicated OpenRouter key with provider-side spending cap to bound actual billing beyond request/byte caps. No user credentials or API keys provided in command-line arguments, no logs of bodies, no redirects/proxy, fixed HTTPS endpoint. Only the posting's title/company/description/employer-provided location/remote/department/employment type/compensation go outbound; raw JSON, notes, profile, feedback and applications never go outbound. Run against public-only job snapshots. No remote answer alone can veto; disagreement with local degree evidence surfaces review. Remote decision role is descriptive metadata only, not proof.

The provider request uses [Decisions v1](https://openrouter.ai/docs/guides/features/decisions-schema) with pinned model `typesafe/jev-1.16` and two constrained choice questions. Accept model identity (or dated snapshot suffix), exact known choices, optional confidence within [0,1], and validated usage metadata; store only normalized answer/provenance, not response bodies. Local and remote classifications are cached separately in SQLite by exact input and version/battery/model digest. Cache hits cost no remote calls. Failed results not cached. This worker assumes one rank invocation per scheduling slot; coordinate operations to avoid duplicate concurrent requests. No candidate data is used to form the public cache key. No model training.

Validation: unit tests validate exact evidence spans, public input isolation, response schema and non-authoritative model outcomes; CLI test covers all active jobs, caching, no-network default, positive relevance, degree veto, review. Real paid provider request not exercised in tests. Use labeled public snapshot holdouts for effectiveness and real billing evaluation separately.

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

## Configurable Jev decision variants (schema v1)

Export the two-part decision battery and validate before activating a variant:
```sh
jobmatch evaluation-config default > default.json
cp default.json concise.json
# Set variant to "concise" and edit instructions/criterion descriptions.
jobmatch evaluation-config validate concise.json
jobmatch rank-v2 --profile default --degree-gate --top 0 --jsonl \
  --evaluation-config concise.json --openrouter --max-requests 100 --max-input-chars 1000000
```

The standalone validator does not open a job database. Its successful JSON reply is
`{"valid":true,"digest":"<64-hex BLAKE3>","config":{...}}`; malformed input returns nonzero.
The config format is:
- `schema_version: 1`, `model: "typesafe/jev-1.16"` (this version pins that model), `variant` (local-only identifier, 1–64 ASCII letters, digits, dot, underscore, hyphen).
- `questions.role_family` and `questions.degree_status` each have `instructions` and `criteria` (a map of stable choice IDs to editable descriptions). The exact complete default JSON is available from the export command. Both questions are inherently type `choice`; question types, IDs, and choice IDs cannot be changed.
- Required fields must be nonblank; instructions ≤2048 UTF-8 bytes; every choice description ≤768 UTF-8 bytes; full file ≤32 KiB. Unknown, duplicate or missing fields/choices are rejected, as are unsupported version/model and invalid control characters. No extra questions or free-form notes in schema v1.

Variant identifier and canonical config hash are local metadata; **question and criterion wording are sent to the provider when OpenRouter is enabled**, together with only the exact public-posting projection described above. Never put personal profile facts, private notes, credentials or application materials in the prompt. Local degree gate and numeric relevance are independent of the variant. A remote degree disagreement can route to review, not create or override a hard veto. A classifier's confidence measures its own uncertainty, not correctness.

Canonical digest is BLAKE3 over serialized typed fields (including schema/model/variant and complete instructions/criteria; independent of input key order and whitespace). The remote cache key additionally covers the entire public state and battery identifier. Different variants cannot reuse each other's decisions, even with identical wording. Legacy v2 default cache entries are migrated on hit only for the **exact** default config, preserving prior billed usage without a new request. Local parser cache is unchanged. Response metadata includes `evaluation_config_digest`, `evaluation_variant`, `evaluation_model`, `public_input_digest`. Validated optional per-choice distributions are preserved (known complete key set, each probability in [0,1], sum within 0.05 of one). Missing confidence, distributions, output token count or cost are unknown/null, never zero. `remote_state=classified` denotes a newly incurred response and `cached` historical usage/cost; never sum cached charges into new spend. Provider failure/byte budget fallback has no decision; compare coverage separately.

### Fixed-sample comparisons
Use an explicit identical sample for both variants. `--sample-job-id` is repeatable, 1–250 unique IDs, and fails before remote work if any ID is missing or top-K would truncate the sample. `--top 0` returns all sample rows. Example:
```sh
jobmatch rank-v2 --profile default --degree-gate --top 0 --jsonl \
  --sample-job-id job-a --sample-job-id job-b --evaluation-config default.json
jobmatch rank-v2 --profile default --degree-gate --top 0 --jsonl \
  --sample-job-id job-a --sample-job-id job-b --evaluation-config concise.json
```
Each invocation is offline by default; opt in and set separate request and byte caps for each paid comparison. Sample results have `metadata.comparison_only=true` and ephemeral comparison run ID; no production score run is saved. Public caches can be populated. Use an isolated/public snapshot database for comparisons, particularly if you want no private candidate context in the local output. Compare only matching `public_input_digest` for each ID; mutable postings can change between invocations. A variant comparison is descriptive unless adjudicated against independently labeled cases, with reliability/coverage and cost accounted for. No paid requests are used in repository tests.

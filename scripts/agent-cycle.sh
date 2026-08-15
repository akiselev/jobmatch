#!/usr/bin/env bash
set -euo pipefail

PROFILE="${JOBMATCH_PROFILE:-default}"
MODEL="${JOBMATCH_MODEL:-bge-small-en-v1.5-q}"
TOP="${JOBMATCH_TOP:-250}"

jobdisco scan due --limit "${JOBDISCO_SCAN_LIMIT:-64}"
jobmatch --json sync jobdisco
jobmatch --json index --model "$MODEL"
jobmatch rank --profile "$PROFILE" --model "$MODEL" --status new --top "$TOP" --jsonl

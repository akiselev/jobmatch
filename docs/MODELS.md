# Models and runtimes

## Default deployment

The default Cargo feature enables `fastembed-rs`, which uses ONNX Runtime for the supported BGE/GTE/MiniLM embedding and BGE reranking models.

Recommended first configuration on an older CPU:

```text
embedding: bge-small-en-v1.5-q
reranker:  bge-reranker-v2-m3
```

The embedding model runs over every changed job once. The reranker runs only over `rerank_k` jobs per ranking pass.

## Available model IDs

Use `jobmatch model list` for the compiled catalog.

Embedding options implemented in v0.1:

- `bge-small-en-v1.5-q`
- `bge-small-en-v1.5`
- `bge-base-en-v1.5-q`
- `all-minilm-l6-v2-q`
- `gte-base-en-v1.5-q`
- `bge-m3`
- `qwen3-embedding-0.6b:512` when built with `qwen3`

Rerankers:

- `bge-reranker-v2-m3`
- `bge-reranker-base`

## Qwen3

Build:

```bash
cargo build --release --features qwen3
```

Then:

```bash
jobmatch index --model qwen3-embedding-0.6b:512
jobmatch rank --model qwen3-embedding-0.6b:512
```

This path uses Candle through fastembed rather than ONNX Runtime. The 512-dimensional representation is intentional: Qwen3 embedding supports reduced Matryoshka dimensions, and 512 provides a sensible storage/quality experiment point.

Do not assume it beats smaller BGE/GTE models on this candidate's actual corpus. Evaluate it.

## Model cache

`jobmatch paths` shows the model cache directory.

ONNX fastembed initialization receives this cache path directly. Fastembed/Hugging Face environment variables may also be used for mirrors/shared caches.

## CPU strategy

For long-running job-search automation:

1. use a quantized small bi-encoder for corpus indexing/retrieval;
2. cache all job embeddings by content hash;
3. exact-scan the vectors;
4. run a larger cross-encoder only over the top ~100;
5. invoke an LLM only after jobmatch has reduced the corpus to a tractable shortlist.

This architecture usually matters more than choosing a slightly higher-scoring embedding benchmark winner.

## Job-domain models

JobBERT/WorkRB and ConFit-style approaches are intentionally not hard-wired into v0.1.

Planned experimental adapters should be feature extractors, not architectural forks:

- title/occupation normalization
- job-to-skill extraction/normalization
- job/skill semantic similarity
- personalized candidate/job bi-encoder

Each added model should demonstrate incremental gain on the personalized evaluation suite before becoming a default dependency.

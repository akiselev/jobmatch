use anyhow::{Context, Result};
use std::path::Path;

#[derive(Debug, Clone, serde::Serialize)]
pub struct ModelDescriptor {
    pub id: &'static str,
    pub backend: &'static str,
    pub purpose: &'static str,
    pub notes: &'static str,
    pub compiled: bool,
}

pub fn model_catalog() -> Vec<ModelDescriptor> {
    vec![
        ModelDescriptor { id:"bge-small-en-v1.5-q", backend:"ONNX Runtime / fastembed", purpose:"dense embedding", notes:"Default CPU model; 384d quantized BGE", compiled:cfg!(feature="onnx") },
        ModelDescriptor { id:"bge-small-en-v1.5", backend:"ONNX Runtime / fastembed", purpose:"dense embedding", notes:"FP32 BGE small", compiled:cfg!(feature="onnx") },
        ModelDescriptor { id:"bge-base-en-v1.5-q", backend:"ONNX Runtime / fastembed", purpose:"dense embedding", notes:"Larger quantized BGE encoder", compiled:cfg!(feature="onnx") },
        ModelDescriptor { id:"all-minilm-l6-v2-q", backend:"ONNX Runtime / fastembed", purpose:"dense embedding", notes:"Very small/fast 384d baseline", compiled:cfg!(feature="onnx") },
        ModelDescriptor { id:"gte-base-en-v1.5-q", backend:"ONNX Runtime / fastembed", purpose:"dense embedding", notes:"Strong general retrieval alternative", compiled:cfg!(feature="onnx") },
        ModelDescriptor { id:"bge-m3", backend:"ONNX Runtime / fastembed", purpose:"dense embedding", notes:"Multilingual 1024d BGE-M3 dense encoder", compiled:cfg!(feature="onnx") },
        ModelDescriptor { id:"qwen3-embedding-0.6b:512", backend:"Candle / fastembed", purpose:"dense embedding", notes:"Optional Qwen3 0.6B Matryoshka embedding at 512 dimensions", compiled:cfg!(feature="qwen3") },
        ModelDescriptor { id:"bge-reranker-v2-m3", backend:"ONNX Runtime / fastembed", purpose:"cross-encoder reranking", notes:"Default second-stage reranker", compiled:cfg!(feature="onnx") },
        ModelDescriptor { id:"bge-reranker-base", backend:"ONNX Runtime / fastembed", purpose:"cross-encoder reranking", notes:"Smaller reranker baseline", compiled:cfg!(feature="onnx") },
    ]
}

#[cfg(feature = "onnx")]
mod enabled {
    use super::*;
    use fastembed::{EmbeddingModel, RerankInitOptions, RerankerModel, TextEmbedding, TextInitOptions, TextRerank};

    pub enum EmbeddingEngine {
        Onnx { id: String, model: TextEmbedding, query_prefix: Option<&'static str> },
        #[cfg(feature = "qwen3")]
        Qwen { id: String, model: fastembed::Qwen3TextEmbedding },
    }

    impl EmbeddingEngine {
        pub fn new(spec: &str, cache_dir: &Path) -> Result<Self> {
            #[cfg(feature = "qwen3")]
            if spec.starts_with("qwen3-embedding-0.6b") {
                use candle_core::{DType, Device};
                let dims = spec.split(':').nth(1).and_then(|v| v.parse::<usize>().ok()).unwrap_or(512);
                let device = Device::Cpu;
                let model = fastembed::Qwen3TextEmbedding::from_hf("Qwen/Qwen3-Embedding-0.6B", &device, DType::F32, dims)
                    .context("load Qwen3 embedding model")?;
                return Ok(Self::Qwen { id: format!("qwen3-embedding-0.6b:{dims}"), model });
            }

            let (model_name, canonical, query_prefix) = match spec {
                "bge-small-en-v1.5-q" => (EmbeddingModel::BGESmallENV15Q, "bge-small-en-v1.5-q", Some("Represent this sentence for searching relevant passages: ")),
                "bge-small-en-v1.5" => (EmbeddingModel::BGESmallENV15, "bge-small-en-v1.5", Some("Represent this sentence for searching relevant passages: ")),
                "bge-base-en-v1.5-q" => (EmbeddingModel::BGEBaseENV15Q, "bge-base-en-v1.5-q", Some("Represent this sentence for searching relevant passages: ")),
                "all-minilm-l6-v2-q" => (EmbeddingModel::AllMiniLML6V2Q, "all-minilm-l6-v2-q", None),
                "gte-base-en-v1.5-q" => (EmbeddingModel::GTEBaseENV15Q, "gte-base-en-v1.5-q", None),
                "bge-m3" => (EmbeddingModel::BGEM3, "bge-m3", None),
                other if other.starts_with("qwen3-") => anyhow::bail!("{other} requires a build with --features qwen3"),
                other => anyhow::bail!("unknown embedding model '{other}'; run `jobmatch model list`"),
            };
            let options = TextInitOptions::new(model_name)
                .with_cache_dir(cache_dir.to_path_buf())
                .with_show_download_progress(true);
            let model = TextEmbedding::try_new(options).with_context(|| format!("load embedding model {canonical}"))?;
            Ok(Self::Onnx { id: canonical.to_string(), model, query_prefix })
        }

        pub fn id(&self) -> &str {
            match self {
                Self::Onnx { id, .. } => id,
                #[cfg(feature = "qwen3")]
                Self::Qwen { id, .. } => id,
            }
        }

        pub fn embed_documents(&mut self, docs: &[String], batch_size: usize) -> Result<Vec<Vec<f32>>> {
            if docs.is_empty() { return Ok(Vec::new()); }
            match self {
                Self::Onnx { model, .. } => model.embed(docs.to_vec(), Some(batch_size)).context("embed documents"),
                #[cfg(feature = "qwen3")]
                Self::Qwen { model, .. } => {
                    let refs: Vec<&str> = docs.iter().map(String::as_str).collect();
                    model.embed(&refs).context("embed documents with Qwen3")
                }
            }
        }

        pub fn embed_query(&mut self, text: &str) -> Result<Vec<f32>> {
            match self {
                Self::Onnx { model, query_prefix, .. } => {
                    let input = if let Some(prefix) = query_prefix { format!("{prefix}{text}") } else { text.to_string() };
                    let mut result = model.embed(vec![input], Some(1)).context("embed query")?;
                    result.pop().context("embedding backend returned no query vector")
                }
                #[cfg(feature = "qwen3")]
                Self::Qwen { model, .. } => {
                    let input = format!("query: {text}");
                    let mut result = model.embed(&[input.as_str()]).context("embed query with Qwen3")?;
                    result.pop().context("Qwen3 returned no query vector")
                }
            }
        }
    }

    pub struct RerankEngine {
        id: String,
        model: TextRerank,
    }

    impl RerankEngine {
        pub fn new(spec: &str, cache_dir: &Path) -> Result<Self> {
            let (model_name, id) = match spec {
                "bge-reranker-v2-m3" => (RerankerModel::BGERerankerV2M3, "bge-reranker-v2-m3"),
                "bge-reranker-base" => (RerankerModel::BGERerankerBase, "bge-reranker-base"),
                other => anyhow::bail!("unknown reranker '{other}'; run `jobmatch model list`"),
            };
            let options = RerankInitOptions::new(model_name)
                .with_cache_dir(cache_dir.to_path_buf())
                .with_show_download_progress(true);
            let model = TextRerank::try_new(options).with_context(|| format!("load reranker {id}"))?;
            Ok(Self { id:id.into(), model })
        }

        pub fn id(&self) -> &str { &self.id }

        pub fn scores(&mut self, query: &str, docs: &[String], batch_size: usize) -> Result<Vec<f32>> {
            if docs.is_empty() { return Ok(Vec::new()); }
            let results = self.model.rerank(query.to_string(), docs.to_vec(), false, Some(batch_size)).context("rerank documents")?;
            let mut scores = vec![0.0; docs.len()];
            for result in results { if result.index < scores.len() { scores[result.index] = result.score; } }
            Ok(scores)
        }
    }

    pub use EmbeddingEngine as PublicEmbeddingEngine;
    pub use RerankEngine as PublicRerankEngine;
}

#[cfg(feature = "onnx")]
pub use enabled::{PublicEmbeddingEngine as EmbeddingEngine, PublicRerankEngine as RerankEngine};

#[cfg(not(feature = "onnx"))]
pub struct EmbeddingEngine;

#[cfg(not(feature = "onnx"))]
impl EmbeddingEngine {
    pub fn new(_spec: &str, _cache_dir: &Path) -> Result<Self> { anyhow::bail!("jobmatch was built without ONNX support; rebuild with default features") }
    pub fn id(&self) -> &str { "disabled" }
    pub fn embed_documents(&mut self, _docs: &[String], _batch_size: usize) -> Result<Vec<Vec<f32>>> { anyhow::bail!("ML support disabled") }
    pub fn embed_query(&mut self, _text: &str) -> Result<Vec<f32>> { anyhow::bail!("ML support disabled") }
}

#[cfg(not(feature = "onnx"))]
pub struct RerankEngine;

#[cfg(not(feature = "onnx"))]
impl RerankEngine {
    pub fn new(_spec: &str, _cache_dir: &Path) -> Result<Self> { anyhow::bail!("jobmatch was built without ONNX support") }
    pub fn id(&self) -> &str { "disabled" }
    pub fn scores(&mut self, _query: &str, _docs: &[String], _batch_size: usize) -> Result<Vec<f32>> { anyhow::bail!("ML support disabled") }
}

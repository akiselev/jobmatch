use crate::model::FactKind;
use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "jobmatch", version, about = "Local-first candidate/job matching for jobdisco corpora")]
pub struct Cli {
    #[arg(long, global = true, help = "Emit JSON/JSONL where supported")]
    pub json: bool,

    #[arg(long, global = true, env = "JOBMATCH_HOME", help = "Override jobmatch data directory")]
    pub home: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    Init,
    Paths,
    Stats,
    Profile { #[command(subcommand)] command: ProfileCommand },
    Fact { #[command(subcommand)] command: FactCommand },
    Sync { #[command(subcommand)] command: SyncCommand },
    Index(IndexArgs),
    Rank(RankArgs),
    RankV2(RankV2Args),
    EvaluationConfig { #[command(subcommand)] command: EvaluationConfigCommand },
    Score(ScoreArgs),
    Explain(ScoreArgs),
    Feedback { #[command(subcommand)] command: FeedbackCommand },
    Model { #[command(subcommand)] command: ModelCommand },
    Policy { #[command(subcommand)] command: PolicyCommand },
}

#[derive(Subcommand, Debug)]
pub enum ProfileCommand {
    Create {
        name: String,
    },
    List,
    Show {
        name: String,
    },
    Import {
        name: String,
        file: PathBuf,
        #[arg(long)]
        replace: bool,
    },
    Export {
        name: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Delete {
        name: String,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum FactCommand {
    Add(FactAddArgs),
    Import {
        profile: String,
        file: PathBuf,
    },
    List {
        profile: String,
        #[arg(long, value_enum)]
        kind: Option<FactKind>,
    },
    Get {
        id: String,
    },
    Remove {
        #[arg(required = true)]
        ids: Vec<String>,
    },
}

#[derive(Args, Debug)]
pub struct FactAddArgs {
    pub profile: String,
    #[arg(long, value_enum)]
    pub kind: FactKind,
    #[arg(long)]
    pub text: String,
    #[arg(long)]
    pub weight: Option<f32>,
    #[arg(long, default_value_t = 1.0)]
    pub confidence: f32,
    #[arg(long, default_value = "manual")]
    pub source: String,
    #[arg(long)]
    pub tag: Vec<String>,
}

#[derive(Subcommand, Debug)]
pub enum SyncCommand {
    Jobdisco(SyncJobdiscoArgs),
    Jsonl(SyncJsonlArgs),
}

#[derive(Args, Debug)]
pub struct SyncJobdiscoArgs {
    #[arg(long, default_value = "jobdisco")]
    pub executable: PathBuf,
    #[arg(long, default_value_t = 1_000_000)]
    pub limit: usize,
    #[arg(long)]
    pub status: Option<String>,
    #[arg(long, help = "Do not pass --all; import only active jobs")]
    pub active_only: bool,
}

#[derive(Args, Debug)]
pub struct SyncJsonlArgs {
    pub file: PathBuf,
    #[arg(long, help = "Mark locally known jobs absent from this snapshot inactive")]
    pub authoritative: bool,
}

#[derive(Args, Debug)]
pub struct IndexArgs {
    #[arg(long, default_value = "bge-small-en-v1.5-q")]
    pub model: String,
    #[arg(long, default_value_t = 64)]
    pub batch_size: usize,
    #[arg(long, default_value_t = 0, help = "0 means all stale/unindexed active jobs")]
    pub limit: usize,
    #[arg(long)]
    pub force: bool,
    #[arg(long, help = "Also embed candidate facts for this profile")]
    pub profile: Option<String>,
}

#[derive(Args, Debug, Clone)]
pub struct RankArgs {
    #[arg(long, default_value = "default")]
    pub profile: String,
    #[arg(long, default_value = "bge-small-en-v1.5-q")]
    pub model: String,
    #[arg(long, default_value = "bge-reranker-v2-m3")]
    pub reranker: String,
    #[arg(long, default_value_t = 100)]
    pub top: usize,
    #[arg(long, default_value_t = 5_000)]
    pub lexical_k: usize,
    #[arg(long, default_value_t = 5_000)]
    pub dense_k: usize,
    #[arg(long, default_value_t = 500)]
    pub score_k: usize,
    #[arg(long, default_value_t = 100)]
    pub rerank_k: usize,
    #[arg(long, help = "Disable dense retrieval even when ML support is compiled")]
    pub no_dense: bool,
    #[arg(long, help = "Disable cross-encoder reranking")]
    pub no_rerank: bool,
    #[arg(long)]
    pub remote_only: bool,
    #[arg(long)]
    pub status: Option<String>,
    #[arg(long)]
    pub include_inactive: bool,
    #[arg(long, help = "Exclude jobs containing this term; repeatable")]
    pub exclude: Vec<String>,
    #[arg(long, help = "Exclude clear mandatory college-degree requirements with no stated experience alternative; retain uncertain postings for review")]
    pub degree_gate: bool,
    #[arg(long, default_value = "default")]
    pub policy: String,
    #[arg(long, help = "Emit one JSON object per line")]
    pub jsonl: bool,
}

#[derive(Args, Debug, Clone)]
pub struct RankV2Args {
    #[arg(long, default_value = "default")]
    pub profile: String,
    #[arg(long, default_value_t = 250, help = "0 returns all active jobs, including review and ineligible rows")]
    pub top: usize,
    #[arg(long)]
    pub degree_gate: bool,
    #[arg(long)]
    pub jsonl: bool,
    #[arg(long, conflicts_with = "openrouter", help = "Explicitly disable network (default)")]
    pub no_network: bool,
    #[arg(long, help = "Opt into public-posting-only OpenRouter Jev decisions; requires openrouter build feature")]
    pub openrouter: bool,
    #[arg(long, default_value_t = 0, help = "Maximum uncached remote requests per run, failures included")]
    pub max_requests: usize,
    #[arg(long, default_value_t = 0, help = "Maximum total serialized request bytes per run, failures included")]
    pub max_input_chars: usize,
    #[arg(long, help = "Validated structured public-posting decision variant JSON")]
    pub evaluation_config: Option<PathBuf>,
    #[arg(long, help = "Compare on exact selected job IDs; repeatable, no production score run")]
    pub sample_job_id: Vec<String>,
}

#[derive(Subcommand, Debug)]
pub enum EvaluationConfigCommand {
    Default,
    Validate { file: PathBuf },
}

#[derive(Args, Debug, Clone)]
pub struct ScoreArgs {
    pub job_id: String,
    #[arg(long, default_value = "default")]
    pub profile: String,
    #[arg(long, default_value = "bge-small-en-v1.5-q")]
    pub model: String,
    #[arg(long, default_value = "default")]
    pub policy: String,
}

#[derive(Subcommand, Debug)]
pub enum FeedbackCommand {
    Add {
        job_id: String,
        outcome: String,
        #[arg(long, default_value = "default")]
        profile: String,
        #[arg(long)]
        reason: Option<String>,
    },
    List {
        #[arg(long, default_value = "default")]
        profile: String,
        #[arg(long, default_value_t = 500)]
        limit: usize,
    },
}

#[derive(Subcommand, Debug)]
pub enum ModelCommand {
    List,
    Doctor {
        #[arg(long, default_value = "bge-small-en-v1.5-q")]
        model: String,
        #[arg(long)]
        reranker: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum PolicyCommand {
    List,
    Show { name: String },
    Put { name: String, file: PathBuf },
}

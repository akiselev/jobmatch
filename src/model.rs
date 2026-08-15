use chrono::{DateTime, Utc};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt, str::FromStr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "snake_case")]
#[clap(rename_all = "kebab-case")]
pub enum FactKind {
    TargetRole,
    Skill,
    Experience,
    Project,
    Achievement,
    Domain,
    Preference,
    Constraint,
    Education,
    Other,
}

impl FactKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TargetRole => "target_role",
            Self::Skill => "skill",
            Self::Experience => "experience",
            Self::Project => "project",
            Self::Achievement => "achievement",
            Self::Domain => "domain",
            Self::Preference => "preference",
            Self::Constraint => "constraint",
            Self::Education => "education",
            Self::Other => "other",
        }
    }

    pub fn default_weight(self) -> f32 {
        match self {
            Self::TargetRole => 1.35,
            Self::Skill => 1.25,
            Self::Experience => 1.20,
            Self::Project => 1.05,
            Self::Achievement => 1.10,
            Self::Domain => 0.95,
            Self::Preference => 0.80,
            Self::Constraint => 1.50,
            Self::Education => 0.70,
            Self::Other => 0.60,
        }
    }
}

impl fmt::Display for FactKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for FactKind {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Ok(match value.to_ascii_lowercase().replace('-', "_").as_str() {
            "target_role" | "target" | "role" => Self::TargetRole,
            "skill" => Self::Skill,
            "experience" | "employment" => Self::Experience,
            "project" => Self::Project,
            "achievement" => Self::Achievement,
            "domain" => Self::Domain,
            "preference" => Self::Preference,
            "constraint" => Self::Constraint,
            "education" => Self::Education,
            "other" => Self::Other,
            other => anyhow::bail!("unknown fact kind: {other}"),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    #[serde(default)]
    pub metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateFact {
    pub id: String,
    pub profile: String,
    pub kind: FactKind,
    pub text: String,
    #[serde(default = "one")]
    pub weight: f32,
    #[serde(default = "one")]
    pub confidence: f32,
    #[serde(default = "default_source")]
    pub source: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

fn one() -> f32 { 1.0 }
fn default_source() -> String { "manual".to_string() }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateFactInput {
    #[serde(default)]
    pub id: Option<String>,
    pub kind: FactKind,
    pub text: String,
    #[serde(default)]
    pub weight: Option<f32>,
    #[serde(default)]
    pub confidence: Option<f32>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileImport {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub metadata: serde_json::Value,
    #[serde(default)]
    pub facts: Vec<CandidateFactInput>,
}

/// Subset/superset-compatible representation of a `jobdisco job export` row.
/// Unknown fields are deliberately ignored so jobmatch remains forward-compatible.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRecord {
    pub id: String,
    #[serde(default)]
    pub tenant_id: String,
    #[serde(default)]
    pub ats: serde_json::Value,
    #[serde(default)]
    pub tenant_key: String,
    #[serde(default)]
    pub external_id: String,
    pub canonical_url: String,
    #[serde(default)]
    pub apply_url: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub remote: Option<bool>,
    #[serde(default)]
    pub department: Option<String>,
    #[serde(default)]
    pub employment_type: Option<String>,
    #[serde(default)]
    pub compensation: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default = "default_true")]
    pub active: bool,
    #[serde(default)]
    pub status: serde_json::Value,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub raw: serde_json::Value,
    #[serde(default)]
    pub content_hash: String,
}

fn default_true() -> bool { true }

impl JobRecord {
    pub fn searchable_text(&self) -> String {
        let mut out = String::with_capacity(self.title.len() + self.description.len() + 256);
        out.push_str(&self.title);
        out.push('\n');
        out.push_str(&self.company);
        out.push('\n');
        if let Some(v) = &self.department { out.push_str(v); out.push('\n'); }
        if let Some(v) = &self.location { out.push_str(v); out.push('\n'); }
        out.push_str(&self.description);
        out
    }

    pub fn stable_content_hash(&self) -> String {
        if !self.content_hash.is_empty() {
            return self.content_hash.clone();
        }
        blake3::hash(self.searchable_text().as_bytes()).to_hex().to_string()
    }

    pub fn status_string(&self) -> String {
        match &self.status {
            serde_json::Value::String(v) => v.clone(),
            serde_json::Value::Null => "new".into(),
            other => other.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ScoreComponents {
    pub lexical_fit: f32,
    pub semantic_fit: f32,
    pub title_role_fit: f32,
    pub skill_fit: f32,
    pub experience_evidence_fit: f32,
    pub domain_fit: f32,
    pub interest_fit: f32,
    pub remote_fit: f32,
    pub reranker_fit: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequirementEvidence {
    pub requirement: String,
    pub required: bool,
    pub score: f32,
    pub fact_id: Option<String>,
    pub fact_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedJob {
    pub job_id: String,
    pub company: String,
    pub title: String,
    pub canonical_url: String,
    pub apply_url: String,
    pub rank_score: f32,
    pub components: ScoreComponents,
    pub evidence: Vec<RequirementEvidence>,
    pub missing_required: Vec<String>,
    pub metadata: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankingPolicy {
    pub name: String,
    pub lexical_fit: f32,
    pub semantic_fit: f32,
    pub title_role_fit: f32,
    pub skill_fit: f32,
    pub experience_evidence_fit: f32,
    pub domain_fit: f32,
    pub interest_fit: f32,
    pub remote_fit: f32,
    pub reranker_fit: f32,
    pub missing_required_penalty: f32,
}

impl Default for RankingPolicy {
    fn default() -> Self {
        Self {
            name: "default-v1".into(),
            lexical_fit: 0.10,
            semantic_fit: 0.17,
            title_role_fit: 0.12,
            skill_fit: 0.16,
            experience_evidence_fit: 0.23,
            domain_fit: 0.06,
            interest_fit: 0.07,
            remote_fit: 0.04,
            reranker_fit: 0.05,
            missing_required_penalty: 0.08,
        }
    }
}

impl RankingPolicy {
    pub fn score(&self, c: &ScoreComponents, missing_required: usize) -> f32 {
        let positive = self.lexical_fit * c.lexical_fit
            + self.semantic_fit * c.semantic_fit
            + self.title_role_fit * c.title_role_fit
            + self.skill_fit * c.skill_fit
            + self.experience_evidence_fit * c.experience_evidence_fit
            + self.domain_fit * c.domain_fit
            + self.interest_fit * c.interest_fit
            + self.remote_fit * c.remote_fit
            + self.reranker_fit * c.reranker_fit;
        (positive - self.missing_required_penalty * missing_required as f32).clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Feedback {
    pub job_id: String,
    pub profile: String,
    pub outcome: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

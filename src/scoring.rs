use crate::{
    degree::assess_degree,
    model::{CandidateFact, FactKind, JobRecord, RankedJob, RankingPolicy, RequirementEvidence, ScoreComponents},
    text::{jaccard, split_requirements, token_set, weighted_containment},
};
use std::collections::{BTreeMap, HashMap, HashSet};

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() { return 0.0; }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (x,y) in a.iter().zip(b) {
        dot += x*y;
        na += x*x;
        nb += y*y;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom <= f32::EPSILON { 0.0 } else { (dot/denom).clamp(-1.0,1.0) }
}

pub fn cosine_to_unit(v: f32) -> f32 {
    ((v + 1.0) * 0.5).clamp(0.0, 1.0)
}

pub fn sigmoid(v: f32) -> f32 {
    1.0 / (1.0 + (-v).exp())
}

/// Reciprocal-rank fusion over already-ranked lists. Input list scores are ignored;
/// only rank position is used, which makes lexical BM25 and dense cosine comparable.
pub fn rrf(lists: &[Vec<(String, f32)>], k: f32) -> Vec<(String, f32)> {
    let mut scores: HashMap<String, f32> = HashMap::new();
    for list in lists {
        for (rank, (id, _)) in list.iter().enumerate() {
            *scores.entry(id.clone()).or_default() += 1.0 / (k + rank as f32 + 1.0);
        }
    }
    let mut out: Vec<_> = scores.into_iter().collect();
    out.sort_by(|a,b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out
}

pub fn score_job(
    job: &JobRecord,
    facts: &[CandidateFact],
    lexical_fit: f32,
    semantic_fit: f32,
    reranker_fit: f32,
    policy: &RankingPolicy,
) -> RankedJob {
    let job_tokens = token_set(&job.searchable_text());
    let title_tokens = token_set(&job.title);

    let title_role_fit = facts.iter()
        .filter(|f| f.kind == FactKind::TargetRole)
        .map(|f| {
            let target = token_set(&f.text);
            (0.65 * weighted_containment(&target, &title_tokens) + 0.35 * jaccard(&target, &title_tokens)) * f.confidence
        })
        .fold(0.0f32, f32::max)
        .clamp(0.0,1.0);

    let skill_fit = weighted_fact_coverage(facts, FactKind::Skill, &job_tokens);
    let domain_fit = weighted_fact_coverage(facts, FactKind::Domain, &job_tokens);
    let interest_fit = weighted_fact_coverage(facts, FactKind::Preference, &job_tokens);
    let remote_fit = remote_fit(job, facts);

    let (evidence, experience_evidence_fit, missing_required) = requirement_evidence(job, facts);

    let components = ScoreComponents {
        lexical_fit: lexical_fit.clamp(0.0,1.0),
        semantic_fit: semantic_fit.clamp(0.0,1.0),
        title_role_fit,
        skill_fit,
        experience_evidence_fit,
        domain_fit,
        interest_fit,
        remote_fit,
        reranker_fit: reranker_fit.clamp(0.0,1.0),
    };
    let rank_score = policy.score(&components, missing_required.len());
    let mut metadata = BTreeMap::new();
    metadata.insert("active".into(), serde_json::Value::Bool(job.active));
    metadata.insert("status".into(), serde_json::Value::String(job.status_string()));
    if let Some(location) = &job.location { metadata.insert("location".into(), location.clone().into()); }
    if let Some(remote) = job.remote { metadata.insert("remote".into(), remote.into()); }
    if let Some(comp) = &job.compensation { metadata.insert("compensation".into(), comp.clone().into()); }
    metadata.insert("content_hash".into(), job.stable_content_hash().into());
    metadata.insert("degree_requirement".into(), serde_json::to_value(assess_degree(&job.description)).expect("serializable degree assessment"));

    RankedJob {
        job_id: job.id.clone(),
        company: job.company.clone(),
        title: job.title.clone(),
        canonical_url: job.canonical_url.clone(),
        apply_url: job.apply_url.clone(),
        rank_score,
        components,
        evidence,
        missing_required,
        metadata,
    }
}

pub fn rescore_with_reranker(result: &mut RankedJob, reranker_fit: f32, policy: &RankingPolicy) {
    result.components.reranker_fit = reranker_fit.clamp(0.0,1.0);
    result.rank_score = policy.score(&result.components, result.missing_required.len());
}

fn weighted_fact_coverage(facts: &[CandidateFact], kind: FactKind, job_tokens: &HashSet<String>) -> f32 {
    let relevant: Vec<_> = facts.iter().filter(|f| f.kind == kind).collect();
    if relevant.is_empty() { return 0.5; }
    let mut total = 0.0;
    let mut matched = 0.0;
    for fact in relevant {
        let weight = fact.weight.max(0.0) * fact.confidence.clamp(0.0,1.0);
        let ft = token_set(&fact.text);
        // Multi-token facts such as "distributed systems" should receive partial credit.
        let coverage = weighted_containment(&ft, job_tokens);
        total += weight;
        matched += weight * coverage;
    }
    if total <= f32::EPSILON { 0.0 } else { (matched/total).clamp(0.0,1.0) }
}

fn remote_fit(job: &JobRecord, facts: &[CandidateFact]) -> f32 {
    let wants_remote = facts.iter()
        .filter(|f| matches!(f.kind, FactKind::Preference | FactKind::Constraint))
        .any(|f| f.text.to_ascii_lowercase().contains("remote"));
    if !wants_remote { return 0.5; }
    match job.remote {
        Some(true) => 1.0,
        Some(false) => 0.0,
        None => 0.35,
    }
}

fn requirement_evidence(job: &JobRecord, facts: &[CandidateFact]) -> (Vec<RequirementEvidence>, f32, Vec<String>) {
    let requirements = split_requirements(&job.description, 24);
    let evidence_facts: Vec<_> = facts.iter().filter(|f| matches!(
        f.kind,
        FactKind::Experience | FactKind::Project | FactKind::Achievement | FactKind::Skill | FactKind::Education
    )).collect();

    if requirements.is_empty() {
        let job_tokens = token_set(&job.description);
        let fallback = evidence_facts.iter().map(|f| {
            let ft = token_set(&f.text);
            weighted_containment(&ft, &job_tokens) * f.weight * f.confidence
        }).fold(0.0f32, f32::max).clamp(0.0,1.0);
        return (Vec::new(), fallback, Vec::new());
    }

    let mut evidence = Vec::with_capacity(requirements.len());
    let mut weighted_sum = 0.0;
    let mut total_weight = 0.0;
    let mut missing = Vec::new();

    for (requirement, required) in requirements {
        let req_tokens = token_set(&requirement);
        let mut best_score = 0.0f32;
        let mut best_fact: Option<&CandidateFact> = None;
        for fact in &evidence_facts {
            let ft = token_set(&fact.text);
            // Containment is asymmetric: we care whether the requirement's concepts
            // appear in candidate evidence, not whether every word in a long evidence fact matches.
            let lexical = 0.72 * weighted_containment(&req_tokens, &ft) + 0.28 * jaccard(&req_tokens, &ft);
            let score = lexical * fact.confidence.clamp(0.0,1.0) * fact.weight.min(1.5) / 1.5;
            if score > best_score { best_score = score; best_fact = Some(*fact); }
        }
        let threshold = if required { 0.20 } else { 0.14 };
        if required && best_score < threshold { missing.push(requirement.clone()); }
        let weight = if required { 1.0 } else { 0.45 };
        weighted_sum += best_score * weight;
        total_weight += weight;
        evidence.push(RequirementEvidence {
            requirement,
            required,
            score: best_score.clamp(0.0,1.0),
            fact_id: best_fact.map(|f| f.id.clone()),
            fact_text: best_fact.map(|f| f.text.clone()),
        });
    }

    evidence.sort_by(|a,b| b.required.cmp(&a.required).then_with(|| b.score.total_cmp(&a.score)));
    let coverage = if total_weight <= f32::EPSILON { 0.0 } else { (weighted_sum/total_weight).clamp(0.0,1.0) };
    (evidence, coverage, missing)
}

pub fn normalize_rrf_score(score: f32, max_score: f32) -> f32 {
    if max_score <= f32::EPSILON { 0.0 } else { (score/max_score).clamp(0.0,1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cosine_identity() {
        assert!((cosine(&[1.0,2.0], &[1.0,2.0]) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn rrf_merges_lists() {
        let a = vec![("a".into(),1.0),("b".into(),0.5)];
        let b = vec![("b".into(),1.0),("c".into(),0.5)];
        let r = rrf(&[a,b],60.0);
        assert_eq!(r[0].0,"b");
    }
}

//! Return only recognized public job terms. Never serialize the source facts.
use regex::Regex;
use std::{collections::HashSet, sync::OnceLock};

fn terms(s: &str) -> HashSet<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)\b(?:rust|python|typescript|javascript|react|node\.js|linux|gstreamer|webrtc|rtp|cuda|tensorrt|yocto|ros2?|kubernetes|docker|aws|azure|postgresql|sql|git|java|golang|scala|pytorch|tensorflow|fpga|lidar|robotics|embedded software|computer vision|machine learning|real-time systems|solidworks|autocad|matlab|simulation|hitl|terraform|kafka|redis|fastapi|django|vue|angular|mongodb|openai|graphql)\b|\bc\+\+").unwrap());
    re.find_iter(s)
        .map(|m| m.as_str().to_ascii_lowercase())
        .collect()
}
pub fn overlap(posting: &str, profile: &str) -> serde_json::Value {
    let known = terms(profile);
    let (mut matched, mut unknown): (Vec<_>, Vec<_>) =
        terms(posting).into_iter().partition(|k| known.contains(k));
    matched.sort();
    unknown.sort();
    serde_json::json!({"matched":matched,"unknown":unknown})
}
#[test]
fn terms_are_posting_scoped() {
    let v = overlap("Rust and C++ on Linux", "private marker Rust C++ SQL");
    assert_eq!(
        v,
        serde_json::json!({"matched":["c++","rust"],"unknown":["linux"]})
    );
}

use crate::model::{CandidateFact, FactKind};

/// The inbox only awards points from full-confidence, positive profile facts.
/// A matching term from a project still does not establish duration or seniority.
pub fn confirmed_terms(facts: &[CandidateFact]) -> (String, String) {
    let mut known = Vec::new();
    let mut experience = Vec::new();
    for fact in facts
        .iter()
        .filter(|f| f.confidence == 1.0 && f.weight > 0.0)
    {
        match fact.kind {
            FactKind::Experience | FactKind::Project | FactKind::Achievement => {
                experience.push(fact.text.as_str());
                known.push(fact.text.as_str());
            }
            FactKind::Skill => known.push(fact.text.as_str()),
            _ => {}
        }
    }
    (known.join(" "), experience.join(" "))
}

#[test]
fn confirmed_facts_only() {
    let facts = [
        (FactKind::Skill, "Rust", 1.0),
        (FactKind::Experience, "Python", 1.0),
        (FactKind::Skill, "Java", 0.9),
        (FactKind::TargetRole, "SQL", 1.0),
    ]
    .map(|(kind, text, confidence)| CandidateFact {
        id: "fixture".into(),
        profile: "test".into(),
        kind,
        text: text.into(),
        confidence,
        weight: 1.0,
        source: "manual".into(),
        tags: vec![],
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    });
    assert_eq!(
        confirmed_terms(&facts),
        ("Rust Python".into(), "Python".into())
    );
}

/// Distinct work patterns, independent of named technologies. Only emit
/// labels also evidenced by the posting. Never return candidate text.
pub fn work_patterns(posting: &str, experience: &str) -> serde_json::Value {
    static PATTERNS: OnceLock<Vec<(&str, Regex)>> = OnceLock::new();
    let rules = PATTERNS.get_or_init(|| {
        [
            ("API integration", r"\b(apis?|restful|graphql|webhooks?)\b"),
            ("full-stack development", r"\b(full[ -]?stack|front[ -]?end|back[ -]?end|web applications?)\b"),
            ("hardware integration", r"\b(hardware|electronics|electromechanical|mechatronics|sensors?|instrumentation)\b"),
            ("real-time systems", r"\b(real[ -]?time|low.latency|high.performance|systems programming)\b"),
            ("automation", r"\b(automation|automated testing|test automation|automating)\b"),
            ("CAD and design tools", r"\b([em]?cad|design automation|computational geometry|parametric modeling)\b"),
            ("applied AI", r"\b(llms?|large language models?|ai agents?|generative ai|agentic)\b"),
            ("media pipelines", r"\b(video|media pipelines?|streaming|multimedia|video encoding)\b"),
        ].into_iter().map(|(name, pat)| (name,Regex::new(&format!("(?i){pat}")).unwrap())).collect()
    });
    let mut matched = Vec::new();
    let mut unknown = Vec::new();
    for (label, re) in rules {
        if re.is_match(posting) {
            if re.is_match(experience) {
                matched.push(label);
            } else {
                unknown.push(label);
            }
        }
    }
    serde_json::json!({"matched":matched,"unknown":unknown})
}

#[test]
fn work_matches_are_posting_scoped() {
    let matches = work_patterns(
        "Build APIs and work on hardware",
        "private marker API design and video",
    );
    assert_eq!(
        matches,
        serde_json::json!({"matched":["API integration"],"unknown":["hardware integration"]})
    );
}

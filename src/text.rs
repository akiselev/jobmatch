use crate::model::{CandidateFact, FactKind};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

fn token_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[A-Za-z][A-Za-z0-9_+#.\-/]{1,31}").unwrap())
}

fn stopwords() -> &'static HashSet<&'static str> {
    static STOP: OnceLock<HashSet<&'static str>> = OnceLock::new();
    STOP.get_or_init(|| {
        [
            "the","and","for","with","that","this","from","your","you","our","are","will","have","has","had","into","about","using","use","used","who","what","when","where","why","how","but","not","all","any","can","may","their","they","them","we","a","an","to","of","in","on","at","as","or","be","is","it","by","if","than","then","such","other","more","most","some","work","working","role","job","team","teams","years","year","experience","skills","skill","strong","ability","required","preferred","including","across","through","within","build","building","develop","developing","software","engineer","engineering",
        ].into_iter().collect()
    })
}

pub fn tokens(text: &str) -> Vec<String> {
    token_re().find_iter(text)
        .map(|m| normalize_token(m.as_str()))
        .filter(|t| t.len() >= 2 && !stopwords().contains(t.as_str()))
        .collect()
}

pub fn normalize_token(token: &str) -> String {
    token.trim_matches(|c: char| !c.is_ascii_alphanumeric() && !"+#._-/".contains(c))
        .to_ascii_lowercase()
}

pub fn weighted_profile_terms(facts: &[CandidateFact], max_terms: usize) -> Vec<String> {
    let mut scores: HashMap<String, f32> = HashMap::new();
    for fact in facts {
        let kind_boost = match fact.kind {
            FactKind::Skill => 2.2,
            FactKind::TargetRole => 2.0,
            FactKind::Experience => 1.5,
            FactKind::Project | FactKind::Achievement => 1.3,
            FactKind::Domain => 1.25,
            FactKind::Preference => 0.8,
            FactKind::Constraint | FactKind::Education | FactKind::Other => 0.5,
        };
        let base = kind_boost * fact.weight * fact.confidence;
        let mut local_seen = HashSet::new();
        for token in tokens(&fact.text) {
            if local_seen.insert(token.clone()) {
                *scores.entry(token).or_default() += base;
            }
        }
    }
    let mut pairs: Vec<_> = scores.into_iter().collect();
    pairs.sort_by(|a,b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    pairs.into_iter().take(max_terms).map(|(term,_)| term).collect()
}

pub fn fts_or_query(terms: &[String]) -> String {
    terms.iter()
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" OR ")
}

pub fn token_set(text: &str) -> HashSet<String> {
    tokens(text).into_iter().collect()
}

pub fn jaccard(a: &HashSet<String>, b: &HashSet<String>) -> f32 {
    if a.is_empty() || b.is_empty() { return 0.0; }
    let intersection = a.intersection(b).count() as f32;
    let union = a.union(b).count() as f32;
    if union == 0.0 { 0.0 } else { intersection / union }
}

pub fn weighted_containment(needle: &HashSet<String>, haystack: &HashSet<String>) -> f32 {
    if needle.is_empty() { return 0.0; }
    needle.intersection(haystack).count() as f32 / needle.len() as f32
}

pub fn split_requirements(description: &str, max: usize) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let required_markers = ["must", "required", "requirements", "need", "minimum", "at least", "proficient", "expert", "strong experience", "years of", "you have", "we're looking", "we are looking"];
    let preferred_markers = ["preferred", "nice to have", "bonus", "ideally", "plus", "desirable"];

    for raw in description.lines() {
        let line = raw.trim().trim_start_matches(|c: char| matches!(c, '-'|'*'|'•'|'–'|'—'|'·')).trim();
        if line.len() < 12 || line.len() > 500 { continue; }
        let lower = line.to_ascii_lowercase();
        let trimmed = raw.trim_start();
        let bullet = trimmed.starts_with('-') || trimmed.starts_with('*') || trimmed.starts_with('•');
        let looks_like_requirement = bullet
            || required_markers.iter().any(|m| lower.contains(m))
            || preferred_markers.iter().any(|m| lower.contains(m));
        if !looks_like_requirement { continue; }
        let required = !preferred_markers.iter().any(|m| lower.contains(m));
        if !out.iter().any(|(existing,_)| existing == line) {
            out.push((line.to_string(), required));
            if out.len() >= max { break; }
        }
    }

    if out.len() < 3 {
        for sentence in description.split(|c| matches!(c, '.'|'!'|'?')) {
            let sentence = sentence.trim();
            if sentence.len() < 20 || sentence.len() > 500 { continue; }
            let lower = sentence.to_ascii_lowercase();
            if required_markers.iter().any(|m| lower.contains(m)) || preferred_markers.iter().any(|m| lower.contains(m)) {
                let required = !preferred_markers.iter().any(|m| lower.contains(m));
                if !out.iter().any(|(existing,_)| existing == sentence) {
                    out.push((sentence.to_string(), required));
                    if out.len() >= max { break; }
                }
            }
        }
    }
    out
}

pub fn profile_query_text(facts: &[CandidateFact]) -> String {
    let mut target = Vec::new();
    let mut skills = Vec::new();
    let mut evidence = Vec::new();
    for fact in facts {
        match fact.kind {
            FactKind::TargetRole => target.push(fact.text.as_str()),
            FactKind::Skill => skills.push(fact.text.as_str()),
            FactKind::Experience | FactKind::Project | FactKind::Achievement => evidence.push(fact.text.as_str()),
            _ => {}
        }
    }
    format!(
        "Target roles: {}\nSkills: {}\nEvidence: {}",
        target.join("; "),
        skills.join("; "),
        evidence.into_iter().take(24).collect::<Vec<_>>().join("; ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requirements_find_bullets() {
        let d = "Requirements\n- 5+ years TypeScript experience\n- Strong React skills\nNice to have\n- Rust experience";
        let r = split_requirements(d, 10);
        assert!(r.len() >= 3);
    }

    #[test]
    fn tokenization_keeps_technical_terms() {
        let t = tokens("Rust, C++, C#, Node.js and TypeScript");
        assert!(t.iter().any(|x| x == "c++"));
        assert!(t.iter().any(|x| x == "c#"));
        assert!(t.iter().any(|x| x == "node.js"));
    }
}

//! Return only recognized public job terms. Never serialize the source facts.
use regex::Regex;
use std::{collections::HashSet, sync::OnceLock};

fn terms(s: &str) -> HashSet<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)\b(?:rust|python|typescript|javascript|react|node\.js|linux|gstreamer|webrtc|rtp|cuda|tensorrt|yocto|ros2?|kubernetes|docker|aws|azure|postgresql|sql|git|java|golang|scala|pytorch|tensorflow|fpga|lidar|robotics|embedded software|computer vision|machine learning|real-time systems|solidworks|autocad|matlab|simulation|hitl)\b|\bc\+\+").unwrap());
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

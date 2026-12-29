//! Conservative posting-side degree requirement screening.
//!
//! This is an opt-in review aid, not a candidate credential inference or a
//! formal parsing of employer qualifications. Only explicit mandatory language
//! with no apparent alternative is excluded; uncertain evidence stays visible.

use regex::Regex;
use serde::Serialize;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DegreeStatus {
    RequiredWithoutExperienceAlternative,
    ExperienceAlternative,
    PreferredOrNotRequired,
    NotStated,
    Review,
}

#[derive(Debug, Clone, Serialize)]
pub struct DegreeAssessment {
    pub status: DegreeStatus,
    /// Verbatim excerpts from the posting description (not candidate data).
    pub evidence: Vec<String>,
}

impl DegreeAssessment {
    pub fn excludes(&self) -> bool {
        self.status == DegreeStatus::RequiredWithoutExperienceAlternative
    }
}

#[derive(Clone, Copy, Default)]
enum Section {
    #[default]
    Unspecified,
    Required,
    Preferred,
    Other,
}

macro_rules! re {
    ($pattern:literal) => {{
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| Regex::new($pattern).expect("valid degree classifier regex"))
    }};
}

fn degree_pattern() -> &'static Regex {
    // Keep short acronyms case-sensitive. Do not confuse a temperature,
    // a degree of autonomy, or high school diploma with a college degree.
    re!(
        r"(?i)\b(?:(?:bachelor|master|associate)(?:[’\x27]s|s)?\s+or\s+(?:higher|above)\s+degree\b|(?:(?:bachelor(?:['’]s|s)?|master(?:['’]s|s)?|associate(?:['’]s|s)?|doctoral|doctorate)(?:\s+or\s+(?:bachelor(?:['’]s|s)?|master(?:['’]s|s)?|associate(?:['’]s|s)?|doctoral|doctorate))*|college|university|undergraduate|graduate|(?:four|4)[ -]year|(?:two|2)[ -]year|academic)\s+degree\b|(?:bachelor(?:['’]s|s)?|master(?:['’]s|s)?|associate(?:['’]s|s)?)\s+(?:in|of)\s+|doctorate\b|(?-i:B\.?Sc\.?|M\.?Sc\.?|B\.?S\.?|B\.?A\.?|M\.?S\.?|M\.?A\.?|M\.?B\.?A\.?|B\.?Eng\.?|M\.?Eng\.?|Ph\.?D\.?|A\.?A\.?|A\.?S\.?)\b|degree\s+(?:in|from)\s+)"
    )
}

fn header_pattern() -> &'static Regex {
    // Known labels also appear in jobdisco's whitespace-flattened HTML text.
    re!(
        r"(?i)\b(?:required qualifications|basic requirements|basic qualifications|minimum qualifications|minimum requirements|required education|education required|minimum education|education requirements|preferred qualifications|preferred skills (?:and|&) experience|preferred education|preferred requirements|nice to have|qualifications\s*:|requirements\s*:|responsibilities\s*:|job responsibilities|what you(?:['’]ll| will) do|about (?:us|the company)|benefits\s*:)\b|(?i)\b(?:qualifications|requirements|responsibilities|benefits)\s*:"
    )
}

fn section_kind(label: &str) -> Section {
    let lower = label.to_lowercase();
    if lower.starts_with("preferred") || lower.starts_with("nice") {
        Section::Preferred
    } else if lower.starts_with("responsib")
        || lower.starts_with("job responsib")
        || lower.starts_with("what you")
        || lower.starts_with("about ")
        || lower.starts_with("benefits")
    {
        Section::Other
    } else {
        Section::Required
    }
}

/// Split sentence/list boundaries but retain dotted degree abbreviations such
/// as B.S. in the original text, and preserve all evidence as source excerpts.
fn parts(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        let hard = matches!(ch, '\n' | '\r' | '•' | '●' | '▪' | ';');
        let followed_by_space = text[i + ch.len_utf8()..]
            .chars()
            .next()
            .is_some_and(char::is_whitespace);
        let dotted_abbrev =
            ch == '.' && text[..i].chars().rev().take(2).collect::<Vec<_>>().get(1) == Some(&'.');
        let sentence = matches!(ch, '.' | '!' | '?') && followed_by_space && !dotted_abbrev;
        if hard || sentence {
            let end = if hard { i } else { i + ch.len_utf8() };
            if !text[start..end].trim().is_empty() {
                out.push(text[start..end].trim());
            }
            start = i + ch.len_utf8();
        }
    }
    if !text[start..].trim().is_empty() {
        out.push(text[start..].trim());
    }
    out
}

fn evidence_excerpt(text: &str, at: usize) -> String {
    // Keep exact text within a bounded window. These are not generated claims.
    let before: String = text[..at]
        .chars()
        .rev()
        .take(100)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let after: String = text[at..].chars().take(240).collect();
    format!("{before}{after}").trim().to_owned()
}

fn explicit_alternative(text: &str) -> bool {
    // Require a relationship to the degree; mere experience elsewhere is not enough.
    re!(r"(?i)\b(?:or|and/or)\s+(?:(?:an?|the)\s+)?(?:(?:(?:equivalent|comparable|substantial|extensive|relevant|related|demonstrated|practical|professional|work|industry|hands[- ]on|direct|technical|qualifying)\s+){0,5}experience\b|(?:an?\s+)?(?:equivalent|comparable)\s+combination\s+of\s+(?:education\s+and\s+experience|experience\s+and\s+education)|(?:at\s+least\s+)?(?:\d+\+?|one|two|three|four|five|six|seven|eight|nine|ten)\s*(?:years?|yrs?)\s+(?:of\s+)?(?:(?:equivalent|comparable|relevant|related|practical|professional|work|industry|hands[- ]on|direct|technical)\s+){0,5}experience\b)|\bexperience\s+(?:may|can|will)\s+(?:be\s+)?(?:substitute|substituted|accepted)\b|\bexperience\s+in\s+lieu\s+of\s+(?:an?\s+|the\s+)?degree\b").is_match(text)
}

fn unlinked_or_ambiguous_alternative(text: &str) -> bool {
    re!(r"(?i)\bor\s+(?:its\s+|the\s+|an?\s+)?equivalent\b|\b(?:substitute|substitution|substituted|in lieu of|waiv(?:e|ed|er)|alternative qualification)\b").is_match(text)
}

fn no_degree_required(text: &str) -> bool {
    re!(r"(?i)\bno\s+(?:(?:specific|formal|college|university|academic)\s+){0,3}degree\s+(?:is\s+)?(?:required|necessary|needed)\b|\bdegree\s+(?:is\s+)?not\s+(?:required|necessary|needed|mandatory)\b|\b(?:do not|don['’]t|does not|doesn['’]t)\s+require\s+(?:an?\s+)?(?:(?:college|university|formal|academic)\s+)?degree\b|\b(?:degree|education)\s+optional\b").is_match(text)
}

fn preference(text: &str) -> bool {
    re!(r"(?i)\b(?:preferred|desirable|nice to have|a plus|not required|optional|ideally)\b")
        .is_match(text)
}

fn explicit_required(prefix: &str, suffix: &str) -> bool {
    // Require explicit degree-local grammar to avoid treating a later, unrelated
    // "required" as a degree requirement in flattened text.
    re!(r"(?i)(?:\b(?:must\s+(?:hold|have|possess|possess\s+at\s+least)|(?:is|are)\s+required\s+to\s+(?:have|hold|possess)|requires?|minimum\s+(?:of\s+)?|at\s+least|mandatory|required)\s+(?:(?:an?|the|a\s+minimum\s+of)\s+)?|\brequired\s+education\s*:\s*)$").is_match(prefix)
        || re!(r"(?i)^\s*(?:[,:–—-]|\([^)]{0,70}\))?\s*(?:in\s+(?:[\p{L}\p{N}/&-]+\s+){1,9})?(?:is\s+|are\s+)?(?:required|mandatory|essential|is a must)\b").is_match(suffix)
}

fn leading_requirement(prefix: &str) -> bool {
    re!(r"(?i)^\s*[-*–—·\d.)]*\s*(?:(?:minimum\s+(?:of\s+)?|at\s+least\s+|an?\s+|the\s+|required\s+education\s*:\s*|education\s*:\s*|completed\s+|earned\s+|relevant\s+))*$").is_match(prefix)
}

fn classify_clause(text: &str, section: Section) -> Option<(DegreeStatus, String)> {
    let stripped = text.trim().trim_start_matches(':').trim();
    if stripped.is_empty() {
        return None;
    }
    // Standalone credential waiver language may not name a degree type.
    if no_degree_required(stripped) {
        let at = stripped.to_ascii_lowercase().find("degree").unwrap_or(0);
        let conflict = degree_pattern().find(stripped).is_some_and(|degree| {
            let before = &stripped[..degree.start()];
            let after = &stripped[degree.end()..];
            !re!(r"(?i)\bno\s*$").is_match(before)
                && re!(r"(?i)\b(?:required|mandatory)\b.{0,80}\bno\s+").is_match(after)
                && explicit_required(before, after)
        });
        return Some((
            if conflict {
                DegreeStatus::Review
            } else {
                DegreeStatus::PreferredOrNotRequired
            },
            evidence_excerpt(stripped, at),
        ));
    }
    let found = degree_pattern().find(stripped)?;
    let prefix = &stripped[..found.start()];
    let suffix = &stripped[found.end()..];
    // Limit the candidate sentence to the vicinity of the degree in case the
    // description is flattened. Preserve other clauses for manual review.
    let local = evidence_excerpt(stripped, found.start());

    if matches!(section, Section::Other) {
        return Some((DegreeStatus::Review, local));
    }

    if explicit_alternative(&local) {
        // An unrelated alternative preceding the degree, or a separate
        // "experience in X or equivalent experience" clause, must not qualify.
        let degree_first = !explicit_alternative(prefix);
        let separated_experience = re!(r"(?i)\b(?:and|plus|with)\s+(?:(?:at\s+least\s+)?\d+\+?\s+years?\s+of\s+)?(?:\w+\s+){0,5}experience\b").is_match(suffix)
            && re!(r"(?i)\bor\s+(?:an?\s+)?equivalent\s+experience\b").is_match(suffix);
        let unrelated_requirement = re!(r"(?i)\b(?:ability to|skills? in|proficiency in|availability|work weekends|prior experience|years? of experience)\b[^.;]{0,80}\bor\s+(?:an?\s+)?(?:equivalent|relevant|comparable|professional)\s+experience").is_match(suffix);
        if degree_first && !separated_experience && !unrelated_requirement {
            return Some((DegreeStatus::ExperienceAlternative, local));
        }
        return Some((DegreeStatus::Review, local));
    }
    if unlinked_or_ambiguous_alternative(&local) {
        return Some((DegreeStatus::Review, local));
    }
    let required = explicit_required(prefix, suffix)
        || (matches!(section, Section::Required) && leading_requirement(prefix));
    let preferred = preference(&local) || matches!(section, Section::Preferred);
    // Conflicting markers require human inspection, not an exclusion.
    if required && preferred {
        return Some((DegreeStatus::Review, local));
    }
    if required {
        // Another degree in the same clause may be a separate alternative or
        // preference. Do not infer the logic of an unstructured conjunction.
        if degree_pattern().find(suffix).is_some() && !explicit_required(prefix, suffix) {
            return Some((DegreeStatus::Review, local));
        }
        return Some((DegreeStatus::RequiredWithoutExperienceAlternative, local));
    }
    if preferred {
        return Some((DegreeStatus::PreferredOrNotRequired, local));
    }
    // Degree mentions in duties/company description are not requirements. The
    // evidence is retained as review rather than used as a veto.
    Some((DegreeStatus::Review, local))
}

pub fn assess_degree(description: &str) -> DegreeAssessment {
    use DegreeStatus::*;
    let mut section = Section::Unspecified;
    let mut findings: Vec<(DegreeStatus, String)> = Vec::new();
    let mut possible_continuation = false;

    let mut push = |text: &str, section: Section| {
        if let Some(finding) = classify_clause(text, section) {
            possible_continuation = finding.0 == RequiredWithoutExperienceAlternative;
            if !findings.contains(&finding) {
                findings.push(finding);
            }
        } else if possible_continuation
            && (explicit_alternative(text) || unlinked_or_ambiguous_alternative(text))
        {
            let starts_alternative = re!(r"(?i)^\s*[-*–—·]*\s*(?:or|and/or)\b").is_match(text);
            // A strong continuation immediately after a mandatory degree can
            // disambiguate an otherwise multiline alternative; otherwise review.
            let status = if starts_alternative && explicit_alternative(text) {
                ExperienceAlternative
            } else {
                Review
            };
            let finding = (status, evidence_excerpt(text, 0));
            if !findings.contains(&finding) {
                findings.push(finding);
            }
            if status == ExperienceAlternative {
                if let Some((prev_status, _)) = findings
                    .iter_mut()
                    .rev()
                    .find(|(s, _)| *s == RequiredWithoutExperienceAlternative)
                {
                    *prev_status = ExperienceAlternative;
                }
            }
            possible_continuation = false;
        } else {
            possible_continuation = false;
        }
    };

    for part in parts(description) {
        let label = part.trim_end_matches(':').trim().to_ascii_lowercase();
        // Plain heading on an independent line.
        if matches!(
            label.as_str(),
            "qualifications"
                | "requirements"
                | "minimum qualifications"
                | "basic requirements"
                | "basic qualifications"
                | "required qualifications"
                | "preferred qualifications"
                | "nice to have"
                | "responsibilities"
                | "benefits"
        ) {
            section = section_kind(&label);
            continue;
        }
        let mut start = 0;
        for header in header_pattern().find_iter(part) {
            push(&part[start..header.start()], section);
            section = section_kind(header.as_str());
            start = header.end();
        }
        push(&part[start..], section);
    }

    let has = |status| findings.iter().any(|(s, _)| *s == status);
    let mandatory = has(RequiredWithoutExperienceAlternative);
    let alternative = has(ExperienceAlternative);
    let review = has(Review);
    let preferred = has(PreferredOrNotRequired);

    let status = if mandatory && (alternative || review || preferred) {
        Review
    } else if mandatory {
        RequiredWithoutExperienceAlternative
    } else if review || description.trim().is_empty() {
        Review
    } else if alternative {
        ExperienceAlternative
    } else if preferred {
        PreferredOrNotRequired
    } else {
        NotStated
    };
    DegreeAssessment {
        status,
        evidence: findings
            .into_iter()
            .map(|(_, text)| text)
            .take(12)
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use DegreeStatus::*;

    #[test]
    fn screening_under_real_headings() {
        let degree = "Bachelor’s or higher degree in Computer Science, Electrical Engineering, or a related technical discipline.";
        assert_eq!(assess_degree(&format!("Basic Requirements:\n• {degree}\n• 2+ years of professional experience in real-time systems.\nPreferred Qualifications:\n• Linux")).status, RequiredWithoutExperienceAlternative);
        assert_eq!(assess_degree("Preferred Qualifications:\n• Bachelor’s degree in Engineering").status, PreferredOrNotRequired);
        assert_eq!(assess_degree("Basic Requirements:\n• Bachelor’s degree in Engineering or equivalent practical experience").status, ExperienceAlternative);
    }

    #[test]
    fn recognizes_explicit_degree_requirements_and_equivalents() {
        for (text, expected) in [
            (
                "Bachelor’s degree in computer science is required.",
                RequiredWithoutExperienceAlternative,
            ),
            (
                "Must have a bachelor's degree.",
                RequiredWithoutExperienceAlternative,
            ),
            (
                "Minimum qualifications: Bachelor's degree in engineering. Python experience.",
                RequiredWithoutExperienceAlternative,
            ),
            (
                "Requirements\n- B.S. in Computer Science\n- Python",
                RequiredWithoutExperienceAlternative,
            ),
            (
                "Bachelor's degree or equivalent practical experience",
                ExperienceAlternative,
            ),
            (
                "A Bachelor’s degree in a relevant discipline, or equivalent experience, is required.",
                ExperienceAlternative,
            ),
            (
                "Bachelor's degree or 6+ years of relevant experience.",
                ExperienceAlternative,
            ),
            (
                "Bachelor's degree or an equivalent combination of education and experience.",
                ExperienceAlternative,
            ),
            (
                "Bachelor's degree in engineering preferred.",
                PreferredOrNotRequired,
            ),
            (
                "Preferred qualifications\nBachelor's degree",
                PreferredOrNotRequired,
            ),
            ("No college degree required.", PreferredOrNotRequired),
            (
                "We require a high school diploma, coding experience, and a high degree of autonomy.",
                NotStated,
            ),
            ("Bachelor's degree or equivalent.", Review),
            (
                "Bachelor's degree in engineering and 3 years of experience or equivalent experience.",
                Review,
            ),
            (
                "Required qualifications\nBachelor's degree\nOR equivalent experience.",
                ExperienceAlternative,
            ),
            (
                "Qualifications\n- Bachelor’s or Master’s degree in Computer Science or related discipline.\nPreferred Qualifications\n- Compiler experience.",
                RequiredWithoutExperienceAlternative,
            ),
            (
                "Minimum qualifications: Bachelor's or Master's degree in an engineering field or equivalent practical experience.",
                ExperienceAlternative,
            ),
            (
                "Preferred Qualifications\n- Bachelor's or Master's degree in an engineering field.",
                PreferredOrNotRequired,
            ),
            (
                "Bachelor's or Master's degree in engineering.",
                Review,
            ),
            ("Bachelor's degree in engineering", Review),
            (
                "Bachelor's degree required, ability to work weekends or equivalent experience.",
                Review,
            ),
            (
                "Education required: Bachelor's degree in electrical engineering.",
                RequiredWithoutExperienceAlternative,
            ),
            ("", Review),
        ] {
            let assessment = assess_degree(text);
            assert_eq!(
                assessment.status, expected,
                "{text}: {:?}",
                assessment.evidence
            );
            assert_eq!(
                assessment.excludes(),
                expected == RequiredWithoutExperienceAlternative
            );
        }
    }

    #[test]
    fn does_not_turn_unrelated_degree_mentions_into_vetoes() {
        for text in [
            "Responsibilities: Work with employees with a bachelor's degree. Python required.",
            "We sponsor employees pursuing a master's degree. Python required.",
            "Minimum qualifications: Python required. Work with a bachelor's degree student.",
            "Company benefits: reimbursement for a bachelor's degree. Strong Rust experience required.",
            "Benefits: Tuition reimbursement requires a bachelor's degree.",
            "Bachelor's degree required, no college degree required.",
            "Preferred qualifications: bachelor's degree. Required: five years Python.",
            "Bachelor's degree required. No college degree required.",
            "Bachelor's degree required. Master's degree or equivalent professional experience.",
        ] {
            assert!(!assess_degree(text).excludes(), "{text}");
        }
    }

    #[test]
    fn evidence_is_verbatim_and_uses_all_degree_clauses() {
        let text = "Basic qualifications\nBachelor's degree in engineering\nOther qualification: a master's degree or relevant experience";
        let evidence = assess_degree(text);
        assert_eq!(evidence.status, Review);
        assert!(evidence.evidence.iter().all(|x| text.contains(x)));
        assert_eq!(evidence.evidence.len(), 2);
    }
}

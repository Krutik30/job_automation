//! Intelligence execution policy (docs/ai/INTELLIGENCE_EXECUTION.md).
//!
//! Three modes, server-side only (`INTELLIGENCE_MODE`, administrators):
//! - `rules_only`: Rust only. `jobs::ollama::config()` returns `None`, so no
//!   feature builds a model request, probes Ollama or queues worker tasks.
//! - `hybrid` (default): Rust first; a model is asked only about dimensions
//!   the rules could not resolve (`Dimension`), or when the user explicitly
//!   asked for AI on one item. A low relevance score is never a reason.
//! - `ai_enhanced`: Rust baseline plus AI interpretation whenever AI is
//!   available and permitted (previous behaviour).
//!
//! Above all of them: `AI_EXECUTION_ENABLED=false` (environment) forces
//! rules-only. Consent, provider routes and budgets are still checked by the
//! gateway for every call that does happen. Embeddings are separate
//! (`crate::vectors`), never governed by this mode.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    RulesOnly,
    Hybrid,
    AiEnhanced,
}

impl Mode {
    pub fn parse(raw: &str) -> Option<Mode> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rules_only" | "rules" => Some(Mode::RulesOnly),
            "hybrid" => Some(Mode::Hybrid),
            "ai_enhanced" | "enhanced" => Some(Mode::AiEnhanced),
            _ => None,
        }
    }
    pub fn id(self) -> &'static str {
        match self {
            Mode::RulesOnly => "rules_only",
            Mode::Hybrid => "hybrid",
            Mode::AiEnhanced => "ai_enhanced",
        }
    }
}

/// Configured mode (ignores the hard switch).
pub fn configured_mode() -> Mode {
    crate::config::settings::get("INTELLIGENCE_MODE").as_deref().and_then(Mode::parse).unwrap_or(Mode::Hybrid)
}

/// Effective mode: the hard switch wins over every configured mode.
pub fn mode() -> Mode {
    effective(crate::config::deployment::ai_execution_enabled(), configured_mode())
}

pub fn effective(ai_execution_enabled: bool, configured: Mode) -> Mode {
    if ai_execution_enabled { configured } else { Mode::RulesOnly }
}

/// One aspect the deterministic result could not settle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Dimension {
    /// requirements | seniority | experience | structure | conflicts
    pub key: &'static str,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// No model call. The reason is shown to the user.
    Skip(&'static str),
    /// Call the model about these dimensions (empty = explicit / enhanced).
    Call(Vec<Dimension>),
}

impl Decision {
    pub fn calls(&self) -> bool {
        matches!(self, Decision::Call(_))
    }
}

/// Decide whether a model call is justified. `explicit` = the user asked
/// for AI on this one item (e.g. "Analyze with AI", "Draft with AI").
pub fn decide(mode: Mode, explicit: bool, unresolved: Vec<Dimension>) -> Decision {
    match mode {
        Mode::RulesOnly => Decision::Skip("Rules-only mode: no AI is used."),
        Mode::AiEnhanced => Decision::Call(unresolved),
        Mode::Hybrid if explicit => Decision::Call(unresolved),
        Mode::Hybrid if unresolved.is_empty() => Decision::Skip("The rules resolved this job description; AI was not needed."),
        Mode::Hybrid => Decision::Call(unresolved),
    }
}

/// Facts a deterministic job-description analysis produced, for
/// uncertainty assessment (shared by Job Inbox analysis and Resume Studio).
#[derive(Debug, Clone, Default)]
pub struct JdFacts<'a> {
    pub description: &'a str,
    pub required: usize,
    pub preferred: usize,
    pub responsibilities: usize,
    pub seniority_known: bool,
    pub min_years: Option<f32>,
    /// Contradictions or ambiguities the rules found.
    pub ambiguities: usize,
}

const LONG_DESCRIPTION: usize = 600;

/// Dimensions the rules could not resolve. Never considers relevance or fit.
pub fn jd_uncertainty(f: &JdFacts<'_>) -> Vec<Dimension> {
    let text = f.description.to_lowercase();
    let long = f.description.trim().chars().count() >= LONG_DESCRIPTION;
    let mut out = Vec::new();
    if long && f.required + f.preferred < 2 {
        out.push(Dimension { key: "requirements", reason: "Few skills were recognised in a long description".into() });
    }
    if long && f.responsibilities == 0 {
        out.push(Dimension { key: "structure", reason: "No responsibilities section could be identified".into() });
    }
    if f.min_years.is_none() && (text.contains("years of experience") || text.contains("yrs") || text.contains("years experience")) {
        out.push(Dimension { key: "experience", reason: "Experience is mentioned but no number of years was recognised".into() });
    }
    if !f.seniority_known && long {
        out.push(Dimension { key: "seniority", reason: "Seniority is unclear from the title and text".into() });
    }
    if f.ambiguities > 0 {
        out.push(Dimension { key: "conflicts", reason: format!("{} unclear or contradictory point(s)", f.ambiguities) });
    }
    out
}

pub fn describe(dims: &[Dimension]) -> String {
    dims.iter().map(|d| d.key).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(desc: &str) -> JdFacts<'_> {
        JdFacts { description: desc, required: 5, preferred: 2, responsibilities: 4, seniority_known: true, min_years: Some(3.0), ambiguities: 0 }
    }

    #[test]
    fn rules_only_never_calls_and_hard_switch_wins() {
        assert_eq!(decide(Mode::RulesOnly, true, vec![Dimension { key: "conflicts", reason: String::new() }]), Decision::Skip("Rules-only mode: no AI is used."));
        assert_eq!(effective(false, Mode::AiEnhanced), Mode::RulesOnly);
        assert_eq!(effective(true, Mode::Hybrid), Mode::Hybrid);
    }

    #[test]
    fn hybrid_calls_only_for_unresolved_dimensions() {
        let clear = "x".repeat(800);
        assert!(!decide(Mode::Hybrid, false, jd_uncertainty(&facts(&clear))).calls());
        let mut f = facts(&clear);
        f.required = 0;
        f.preferred = 0;
        let d = decide(Mode::Hybrid, false, jd_uncertainty(&f));
        assert!(matches!(&d, Decision::Call(dims) if dims[0].key == "requirements"));
        // An explicit request is honoured in hybrid.
        assert!(decide(Mode::Hybrid, true, vec![]).calls());
        assert!(decide(Mode::AiEnhanced, false, vec![]).calls());
    }

    #[test]
    fn low_relevance_is_not_a_dimension() {
        // JdFacts has no score field by design; a clear posting that would
        // score poorly for the user still produces no AI call.
        let clear = "Build iOS apps in Swift. ".repeat(40);
        assert!(jd_uncertainty(&facts(&clear)).is_empty());
    }

    #[test]
    fn experience_and_conflicts_detected() {
        let text = format!("{} Requires several years of experience.", "y".repeat(700));
        let mut f = facts(&text);
        f.min_years = None;
        f.ambiguities = 2;
        let keys: Vec<_> = jd_uncertainty(&f).into_iter().map(|d| d.key).collect();
        assert!(keys.contains(&"experience") && keys.contains(&"conflicts"));
        assert_eq!(Mode::parse("AI_ENHANCED"), Some(Mode::AiEnhanced));
        assert_eq!(Mode::parse("bogus"), None);
    }
}

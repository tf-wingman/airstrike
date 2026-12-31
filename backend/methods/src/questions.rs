use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// Assessment instructions for one subject. Share a product answer across operations.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub id: String,
    pub version: u32,
    pub title: String,
    pub trigger: String,
    pub question: String,
    pub evidence: String,
    pub fields: Vec<String>,
    pub stop: String,
}

/// Apply P1–P5 per product area. Link Q1–Q12 to the evidence for their triggers.
pub static QUESTIONS: LazyLock<Vec<Question>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("questions.json")).expect("invalid question catalog")
});

/// Resolve an assessment reference without substituting a different question.
pub fn question(id: &str) -> Option<&'static Question> {
    QUESTIONS.iter().find(|entry| entry.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_question_identifies_evidence_and_a_stopping_point() {
        let ids = (1..=5)
            .map(|n| format!("P{n}"))
            .chain((1..=12).map(|n| format!("Q{n}")));
        assert_eq!(QUESTIONS.len(), 17);
        for id in ids {
            let q = question(&id).unwrap();
            assert_eq!(q.version, crate::VERSION);
            assert!(!q.fields.is_empty());
            for text in [&q.title, &q.trigger, &q.question, &q.evidence, &q.stop] {
                assert!(!text.trim().is_empty());
            }
        }
        assert!(question("Q13").is_none());
    }
}

//! The planner and evaluator include their reasons in the run digests.
//! Translate only known messages for readers. Leave stored text and identifiers intact.

use super::{Assignment, Cell, CheckResult, Disposition, Obligation, Verdict};
use std::borrow::Cow;

impl Obligation {
    pub fn display_reason(&self) -> &str {
        match (self.disposition, self.reason.as_str()) {
            (Disposition::Unspecified, "No behavior declared for this action") => {
                "No expected behavior declared for this operation"
            }
            (Disposition::NotApplicable, "Behavior does not apply to this configuration") => {
                "Expected behavior does not apply to this configuration"
            }
            (Disposition::Missing, "No enabled case implements this behavior") => {
                "No enabled case implements this expected behavior"
            }
            _ => &self.reason,
        }
    }
}

impl Assignment {
    pub fn display_reasons(&self) -> impl Iterator<Item = Cow<'_, str>> {
        self.reasons.iter().map(|reason| {
            if let Some(count) = reason
                .strip_prefix("Additional checks for step dependencies (")
                .and_then(|suffix| suffix.strip_suffix(')'))
                .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            {
                return Cow::Owned(format!(
                    "Additional assertions for step dependencies ({count})"
                ));
            }
            if let Some(steps) = reason.strip_prefix("No selected check needs these steps — ") {
                return Cow::Owned(format!("No selected assertion needs these steps — {steps}"));
            }
            Cow::Borrowed(reason.as_str())
        })
    }
}

impl Cell {
    pub fn display_reason(&self) -> &str {
        match self.reason.as_str() {
            "Missing or conflicting planned checks" => "Missing or conflicting planned assertions",
            "Some required checks remain undecided" => "Some required assertions remain undecided",
            "Missing behavior in the plan" if self.verdict == Verdict::Error => {
                "Missing expected behavior in the plan"
            }
            _ => &self.reason,
        }
    }
}

impl CheckResult {
    pub fn display_reason(&self) -> &str {
        if self.verdict == Verdict::Error
            && self.reason == "Missing behavior in the plan"
            && self.expected.is_empty()
        {
            "Missing expected behavior in the plan"
        } else {
            &self.reason
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_translates_system_labels_and_preserves_raw_data() {
        let mut obligation = Obligation {
            disposition: Disposition::Missing,
            reason: "No enabled case implements this behavior".into(),
            ..Default::default()
        };
        let raw = serde_json::to_value(&obligation).unwrap();
        assert_eq!(
            obligation.display_reason(),
            "No enabled case implements this expected behavior"
        );
        assert_eq!(raw["reason"], "No enabled case implements this behavior");
        assert_eq!(serde_json::to_value(&obligation).unwrap(), raw);
        obligation.disposition = Disposition::Excluded;
        assert_eq!(obligation.display_reason(), obligation.reason);

        let assignment = Assignment {
            reasons: vec![
                "Additional checks for step dependencies (2)".into(),
                "Additional checks for step dependencies (custom note)".into(),
                "No selected check needs these steps — action, check".into(),
                "Required by another case".into(),
            ],
            ..Default::default()
        };
        assert_eq!(
            assignment.display_reasons().collect::<Vec<_>>(),
            [
                "Additional assertions for step dependencies (2)",
                "Additional checks for step dependencies (custom note)",
                "No selected assertion needs these steps — action, check",
                "Required by another case",
            ]
        );
        let mut result = CheckResult {
            verdict: Verdict::Error,
            reason: "Missing behavior in the plan".into(),
            ..Default::default()
        };
        assert_eq!(
            result.display_reason(),
            "Missing expected behavior in the plan"
        );
        result.expected = "check behavior".into();
        assert_eq!(result.display_reason(), result.reason);
        let cell = Cell {
            reason: "Some required checks remain undecided".into(),
            ..Default::default()
        };
        assert_eq!(
            cell.display_reason(),
            "Some required assertions remain undecided"
        );
    }
}

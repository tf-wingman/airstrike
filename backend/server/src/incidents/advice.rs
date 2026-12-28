//! Only the Solver can request a manual intervention. Neither recovery role
//! has a path from free-form model output to an executable action.

use super::diagnostics::excerpt;
use crate::agents::sanitize;
use airstrike_model::{Agent, AgentRole, Definition, strict_json};
use serde::Deserialize;
use uuid::Uuid;

pub(super) fn select(def: &Definition, role: AgentRole) -> Result<&Agent, String> {
    let canonical = role.to_string();
    let mut matches = def.agents.iter().filter(|a| a.role == role);
    let selected = if let Some(agent) = matches.clone().find(|a| a.key == canonical) {
        agent
    } else {
        let only = matches
            .next()
            .ok_or_else(|| format!("Configure a {role} Agent to continue."))?;
        if matches.next().is_some() {
            return Err(format!(
                "Choose the recovery Agent by assigning the key {canonical}."
            ));
        }
        only
    };
    if selected.disabled || selected.model.trim().is_empty() {
        return Err(format!(
            "Enable {} and select its model to continue.",
            selected.key
        ));
    }
    // Even a rejected provider call leaves an actor label on the timeline.
    if sanitize(&selected.model) != selected.model || sanitize(&selected.effort) != selected.effort
    {
        return Err("Remove sensitive values from recovery model settings.".into());
    }
    Ok(selected)
}

pub(super) fn instructions(role: AgentRole) -> &'static str {
    if role == AgentRole::Solver {
        r#"Diagnose the recorded execution blocker. Cite supplied attempt IDs and step keys or executor event sequences. Say when evidence is missing.
Return only one JSON object with a short "findings" string. Distinguish symptoms, hypotheses, remaining uncertainty and independent checks.
When more_executor_events is true and missing evidence could change the diagnosis, you may add "inspect_attempt" with one attempt UUID from latest_attempts. Explain the question in findings. The controller reads additional recorded executor events only. Once an inspection is attached, give a final answer.
Alternatively, if a new manual action is essential, add a "proposal" object with five nonempty string fields "action", "effect", "risk", "rollback" and "verification". You cannot authorize or perform it. Never include shell code."#
    } else {
        "Review recurring symptoms for this Target. Count distinct runs and give the frequency among comparable frozen plans when available. Describe severity, duration and confidence in the cause. Similar symptoms alone cannot establish a shared cause.
Assess any controller-tested draft and say whether the expected impact justifies maintaining it. If a case change would help instead, name the case, step and observable assertion. Include prerequisites, false positives, rollback and tests against the incident, near misses and healthy controls. Leave uncertain effects for independent verification. Return concise advisory prose only. You cannot activate or edit a Program."
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Diagnosis {
    findings: String,
    inspect_attempt: Option<Uuid>,
    proposal: Option<Intervention>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Intervention {
    action: String,
    effect: String,
    risk: String,
    rollback: String,
    verification: String,
}

impl Intervention {
    fn describe(self) -> Option<String> {
        let mut lines = vec![];
        for (heading, text) in [
            ("Requested action", self.action),
            ("Expected effect", self.effect),
            ("Risks", self.risk),
            ("Rollback", self.rollback),
            ("Verification", self.verification),
        ] {
            let text = sanitize(text.trim());
            if text.is_empty() || text.len() > 1536 || text.contains("[redacted]") {
                return None;
            }
            lines.push(format!("{heading}\n{text}"));
        }
        Some(lines.join("\n\n"))
    }
}

pub(super) struct Advice {
    pub note: String,
    pub proposal: Option<String>,
    pub inspect_attempt: Option<Uuid>,
}

impl Advice {
    pub fn note(text: &str) -> Self {
        Self {
            note: excerpt(text, 8192),
            proposal: None,
            inspect_attempt: None,
        }
    }

    pub fn from_reply(role: AgentRole, reply: &str) -> Self {
        let reply = reply.trim();
        if reply.is_empty() {
            return Self::note("The Agent returned no findings.");
        }
        if role != AgentRole::Solver {
            return Self::note(reply);
        }
        // Serde also accepts positional arrays for structs. Require distinct
        // named fields before presenting risks and rollback to an owner.
        if let Ok(value) = strict_json(reply)
            && value.is_object()
            && (value["proposal"].is_null() || value["proposal"].is_object())
            && let Ok(answer) = serde_json::from_value::<Diagnosis>(value)
            && !answer.findings.trim().is_empty()
            && (answer.inspect_attempt.is_none() || answer.proposal.is_none())
        {
            let mut advice = Self::note(&answer.findings);
            advice.inspect_attempt = answer.inspect_attempt;
            if let Some(proposal) = answer.proposal {
                advice.proposal = proposal.describe();
                if advice.proposal.is_none() {
                    advice.note.push_str("\nThe proposal was incomplete, oversized or contained sensitive data. No approval requested.");
                }
            }
            return advice;
        }
        Self::note(&format!(
            "Unstructured findings. No approval requested.\n{reply}"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTION: &str = r#"{"findings":"Lost worker receipt","proposal":{"action":"Verify the session","effect":"Determine activity","risk":"Read only","rollback":"Stop inspection","verification":"Match process identity"}}"#;

    #[test]
    fn only_a_solver_can_request_one_read_without_a_concurrent_proposal() {
        let id = Uuid::now_v7();
        let mut request = serde_json::json!({"findings":"Check the receipt", "inspect_attempt":id});
        let parse = |role, v: &serde_json::Value| Advice::from_reply(role, &v.to_string());
        assert_eq!(parse(AgentRole::Solver, &request).inspect_attempt, Some(id));
        assert!(
            parse(AgentRole::IncidentReviewer, &request)
                .inspect_attempt
                .is_none()
        );
        request["proposal"] = strict_json(ACTION).unwrap()["proposal"].clone();
        let ambiguous = parse(AgentRole::Solver, &request);
        assert!(ambiguous.inspect_attempt.is_none() && ambiguous.proposal.is_none());
        request["inspect_attempt"] = "/tmp/unsolicited".into();
        assert!(parse(AgentRole::Solver, &request).inspect_attempt.is_none());
    }

    #[test]
    fn reviewers_and_free_text_cannot_open_approval_requests() {
        let advice = Advice::from_reply(AgentRole::Solver, ACTION);
        assert_eq!(advice.note, "Lost worker receipt");
        assert!(advice.proposal.unwrap().contains("Match process identity"));
        assert!(
            Advice::from_reply(AgentRole::IncidentReviewer, ACTION)
                .proposal
                .is_none()
        );
        for text in [
            r#"{"command":"resolve","findings":"verified"}"#.into(),
            r#"{"findings":"ok","proposal":["action","effect","risk","rollback","verify"]}"#.into(),
            ACTION.replace(r#""risk":"#, r#""risk":"omitted","risk":"#),
            ACTION.replace(r#""risk":"#, r#""ri\u0073k":"omitted","risk":"#),
            ACTION.replace("Read only", " "),
            ACTION.replace("Read only", "password=credential"),
            ACTION.replace("Read only", &"x".repeat(1537)),
        ] {
            let result = Advice::from_reply(AgentRole::Solver, &text);
            assert!(result.proposal.is_none());
            assert!(!result.note.contains("credential"));
        }
    }

    #[test]
    fn a_disabled_solver_never_falls_back_to_another_instance() {
        let mut def = Definition::default();
        let solver = Agent {
            role: AgentRole::Solver,
            key: "solver".into(),
            model: "chosen-model".into(),
            ..Default::default()
        };
        def.agents.push(solver.clone());
        def.agents.push(Agent {
            key: "another".into(),
            ..solver
        });
        assert_eq!(select(&def, AgentRole::Solver).unwrap().key, "solver");
        def.agents[0].disabled = true;
        assert!(select(&def, AgentRole::Solver).is_err());
        assert!(select(&def, AgentRole::IncidentReviewer).is_err());
        def.agents[0].disabled = false;
        def.agents[0].effort = "Bearer sensitive-value".into();
        let warning = select(&def, AgentRole::Solver).unwrap_err();
        assert!(!warning.contains("sensitive-value"));
    }
}

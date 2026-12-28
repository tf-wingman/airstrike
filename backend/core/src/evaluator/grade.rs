//! A replay reads the accepted judge response. It cannot ask for another.
use airstrike_model::{AgentRole, Behavior, Definition, Grade, Observation, Verdict};

pub(super) fn recorded<'a>(
    definition: &Definition,
    behavior: &Behavior,
    obs: &'a Observation,
) -> Result<&'a Grade, &'static str> {
    let judge = definition
        .agents
        .iter()
        .find(|a| a.key == behavior.check.judge && a.role == AgentRole::Judge)
        .ok_or("No matching judge in the accepted plan")?;
    let mut matches = obs.grades.iter().filter(|g| g.behavior == behavior.key);
    let grade = matches.next().ok_or("Missing judge response")?;
    if matches.any(|duplicate| duplicate != grade) {
        return Err("Conflicting grades for one observation");
    }
    if grade.agent != judge.key
        || grade.model != judge.model
        || (!judge.effort.is_empty() && grade.effort != judge.effort)
    {
        return Err("Grade does not match the accepted judge settings");
    }
    if judge.disabled && grade.verdict != Verdict::Blocked {
        return Err("A disabled judge cannot supply a decision");
    }
    if grade.reason.trim().is_empty() {
        return Err("Missing grade rationale");
    }
    match grade.verdict {
        Verdict::Pass | Verdict::Fail if !grade.citations.iter().any(|s| !s.trim().is_empty()) => {
            Err("Graded decision lacks evidence references")
        }
        Verdict::NotRun | Verdict::Running => Err("Invalid judge disposition"),
        _ => Ok(grade),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Agent, Matcher};

    #[test]
    fn require_a_unique_grade_from_the_declared_judge() {
        let judge = Agent {
            key: "critic".into(),
            model: "review".into(),
            role: AgentRole::Judge,
            effort: "high".into(),
            ..Default::default()
        };
        let behavior = Behavior {
            key: "tone".into(),
            check: Matcher {
                judge: judge.key.clone(),
                ..Default::default()
            },
            ..Default::default()
        };
        let grade = Grade {
            agent: judge.key.clone(),
            model: judge.model.clone(),
            effort: judge.effort.clone(),
            behavior: behavior.key.clone(),
            reason: "Insufficient context".into(),
            verdict: Verdict::Inconclusive,
            ..Default::default()
        };
        let mut def = Definition {
            agents: vec![judge],
            ..Default::default()
        };
        let mut obs = Observation::default();
        assert!(recorded(&def, &behavior, &obs).is_err());
        obs.grades.push(grade);
        assert_eq!(
            recorded(&def, &behavior, &obs).unwrap().verdict,
            Verdict::Inconclusive
        );
        obs.grades[0].verdict = Verdict::Fail;
        assert!(recorded(&def, &behavior, &obs).is_err());
        obs.grades[0].citations.push("reply:1".into());
        assert!(recorded(&def, &behavior, &obs).is_ok());
        obs.grades.push(obs.grades[0].clone());
        assert!(recorded(&def, &behavior, &obs).is_ok());
        obs.grades[1].verdict = Verdict::Pass;
        assert!(recorded(&def, &behavior, &obs).is_err());
        obs.grades.pop();
        obs.grades[0].effort = "low".into();
        assert!(recorded(&def, &behavior, &obs).is_err());
        obs.grades[0].effort = "high".into();
        def.agents[0].disabled = true;
        assert!(recorded(&def, &behavior, &obs).is_err());
        obs.grades[0].verdict = Verdict::Blocked;
        assert_eq!(
            recorded(&def, &behavior, &obs).unwrap().verdict,
            Verdict::Blocked
        );
    }
}

use super::{CoverageSelection, Inventory, MAX_TRIAL_CHECKS, Matrix, limits::Budget};
use airstrike_model::{Assignment, Coverage, Definition, Disposition, PlannedCheck, digest};

impl Matrix {
    /// Bind all matching step occurrences before any observations exist.
    /// Keep every selected comparison in both directions of the manifest.
    pub fn bind(
        &mut self,
        def: &Definition,
        requested: &CoverageSelection,
        inventory: &Inventory<'_>,
        policy: Coverage,
    ) -> Result<Vec<Assignment>, String> {
        let revisions: Vec<_> = def.cases.iter().map(digest).collect();
        let mut budget = Budget::new();
        let mut checks = 0usize;
        let mut jobs = Vec::new();

        for (&(row, case), selected) in &requested.cases {
            let test = &def.cases[case];
            let config = self.obligations[row].config.clone();
            let context = digest(&config);
            let key = |name: &str| digest(&("assignment", name, &context));
            let prerequisite = requested.prerequisites.contains(&(row, case));
            let trials = test.trials.max(1);
            let mut job = Assignment {
                key: key(&test.key),
                case: test.key.clone(),
                requires: test.requires.iter().map(|name| key(name)).collect(),
                config,
                trials,
                min_pass: if test.min_pass == 0 {
                    trials
                } else {
                    test.min_pass
                },
                ..Assignment::default()
            };
            if !selected.is_empty() {
                job.reasons.push(format!("Selected by {policy} coverage"));
            }
            if prerequisite {
                job.reasons.push("Required by another case".into());
            }
            let position = |name: &str| requested.positions.get(name)?.get(&row);
            let (_, required_steps) = super::steps::closure(test, |step| {
                step.behaviors
                    .iter()
                    .any(|key| position(key).is_some_and(|index| selected.contains(index)))
            });
            let mut inherited = 0;
            for step in &test.steps {
                for name in &step.behaviors {
                    let Some(&index) = position(name) else {
                        continue;
                    };
                    let cell = &mut self.obligations[index];
                    let direct = selected.contains(&index) || prerequisite;
                    if !(direct || required_steps.contains(step.key.as_str()))
                        || !matches!(
                            cell.disposition,
                            Disposition::Missing | Disposition::Unselected | Disposition::Selected
                        )
                    {
                        continue;
                    }
                    if !direct {
                        inherited += 1;
                    }
                    checks = checks.saturating_add(trials as usize);
                    if checks > MAX_TRIAL_CHECKS {
                        self.truncated = true;
                        return Ok(Vec::new());
                    }
                    let key = digest(&("check", &job.key, &step.key, name));
                    job.checks.push(PlannedCheck {
                        digest: digest(&(&key, &cell.digest, &revisions[case])),
                        step: step.key.clone(),
                        behavior: name.clone(),
                        obligation: cell.key.clone(),
                        key: key.clone(),
                    });
                    cell.disposition = Disposition::Selected;
                    cell.reason.clear();
                    cell.checks.push(key);
                }
            }
            if inherited > 0 {
                job.reasons.push(format!(
                    "Additional checks for step dependencies ({inherited})"
                ));
            }
            if job.checks.is_empty()
                && (!def.matrices.is_empty()
                    || test.steps.iter().any(|step| !step.behaviors.is_empty()))
            {
                return Err(format!(
                    "No applicable prerequisite assertion for case '{}'",
                    test.key
                ));
            }
            if !def.matrices.is_empty() {
                // Step closure can add an operation that the case author
                // marked as a prerequisite. It still needs a required cell.
                for index in super::active_steps(&job, test) {
                    let step = &test.steps[index];
                    if !step.behaviors.is_empty()
                        && !job.checks.iter().any(|check| check.step == step.key)
                    {
                        return Err(format!(
                            "Prerequisite step '{}' in case '{}' needs a ticked, applicable expected behavior for this configuration",
                            step.key, test.key
                        ));
                    }
                }
            }
            super::steps::note_omissions(&mut job, test);
            // Placement must see the actual runnable steps, including required
            // setup, without demanding capabilities of skipped steps.
            inventory.place(test, &mut job)?;
            if budget.account(&job).is_err() {
                self.truncated = true;
                return Ok(Vec::new());
            }
            jobs.push(job);
        }
        Ok(jobs)
    }
}

#[cfg(test)]
mod tests {
    use super::super::resolve_scope;
    use super::*;
    use airstrike_model::{Action, Behavior, Step, TestCase};

    #[test]
    fn sparse_rows_only_bind_their_own_obligations() {
        let def: Definition = serde_json::from_value(serde_json::json!({
            "dimensions":[{"key":"mode","values":["read","edit","write"]}],
            "actions":[{"key":"document"}],
            "behaviors":[
                {"key":"saved","action":"document","when":{"mode":["edit","write"]}},
                {"key":"visible","action":"document","when":{"mode":["read","edit"]}}
            ],
            "cases":[{"key":"verify","steps":[{
                "key":"run","action":"document","behaviors":["saved","visible"],
                "task":{"kind":"echo","text":"output"}
            }]}]
        }))
        .unwrap();
        let scope = Default::default();
        let selection = resolve_scope(&def, &scope).unwrap();
        let mut matrix = Matrix::declarations(&def, &selection).unwrap();
        matrix
            .obligations
            .retain(|o| o.disposition == Disposition::Missing);
        let work = matrix.select(&def, &scope, &selection);
        let jobs = matrix
            .bind(
                &def,
                &work,
                &Inventory::new(&def, "", Default::default()),
                selection.policy,
            )
            .unwrap();
        let actual: Vec<_> = jobs
            .iter()
            .map(|job| {
                (
                    job.config["mode"].as_str(),
                    job.checks
                        .iter()
                        .map(|check| check.behavior.as_str())
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            actual,
            [
                ("read", vec!["visible"]),
                ("edit", vec!["saved", "visible"]),
                ("write", vec!["saved"])
            ]
        );
    }

    #[test]
    fn repeated_observations_have_distinct_keys_on_one_obligation() {
        let def = Definition {
            actions: vec![Action {
                key: "read".into(),
                ..Default::default()
            }],
            behaviors: vec![Behavior {
                key: "bytes".into(),
                action: "read".into(),
                ..Default::default()
            }],
            cases: vec![TestCase {
                key: "persistence".into(),
                trials: 3,
                steps: ["before", "after"]
                    .map(|key| Step {
                        key: key.into(),
                        behaviors: vec!["bytes".into()],
                        ..Default::default()
                    })
                    .into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let scope = Default::default();
        let selection = resolve_scope(&def, &scope).unwrap();
        let mut matrix = Matrix::declarations(&def, &selection).unwrap();
        let work = matrix.select(&def, &scope, &selection);
        let jobs = matrix
            .bind(
                &def,
                &work,
                &Inventory::new(&def, "", Default::default()),
                selection.policy,
            )
            .unwrap();
        assert_eq!(jobs.len(), 1);
        let job = &jobs[0];
        assert_eq!(job.min_pass, 3);
        assert!(!job.blocked.is_empty());
        assert_ne!(job.checks[0].key, job.checks[1].key);
        let cell = &matrix.obligations[0];
        assert_eq!(cell.disposition, Disposition::Selected);
        assert_eq!(cell.checks.len(), 2);
        for check in &job.checks {
            assert!(cell.checks.contains(&check.key));
            assert_eq!(check.obligation, cell.key);
        }
    }
}

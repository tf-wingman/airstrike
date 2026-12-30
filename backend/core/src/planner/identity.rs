use airstrike_model::{Definition, Filters, LaunchScope, Plan, digest};

/// Identify a plan independently of the display order of named records.
/// A digest covers the accepted definition and the compiled outputs, excluding
/// only the digest slot itself. Keep the original definition for revision checks.
pub fn plan_digest(plan: &Plan) -> String {
    let mut canonical = plan.clone();
    canonical.digest.clear();
    normalize(&mut canonical.definition);
    normalize_scope(&mut canonical.scope);
    digest(&canonical)
}

fn normalize_filters(filters: &mut Filters) {
    for values in filters.values_mut() {
        values.sort_unstable();
    }
}

pub(super) fn normalize_scope(scope: &mut LaunchScope) {
    scope.cases.sort_unstable();
    scope.behaviors.sort_unstable();
    normalize_filters(&mut scope.when);
}

pub(super) fn normalize(def: &mut Definition) {
    macro_rules! sort_by_key {
        ($($group:ident),+) => {
            $(def.$group.sort_unstable_by(|a, b| a.key.cmp(&b.key));)+
        };
    }
    sort_by_key!(
        actions, behaviors, cases, dimensions, exclusions, campaigns, agents, programs, hosts,
        resources, matrices
    );

    // Dimension values have an authored boundary order. Step occurrence order
    // is executable. Only unordered memberships within these records are sorted.
    for matrix in &mut def.matrices {
        if let Some(product) = &mut matrix.product {
            for cell in product.columns.values_mut().chain(
                product
                    .overrides
                    .values_mut()
                    .flat_map(|row| row.values_mut()),
            ) {
                if let Some(expected) = &mut cell.expected {
                    expected.behaviors.sort_unstable();
                }
            }
        }
        matrix.dimensions.sort_unstable();
        matrix.columns.sort_unstable();
        normalize_filters(&mut matrix.values);
        for profile in &mut matrix.profiles {
            normalize_filters(&mut profile.when);
        }
        matrix
            .profiles
            .sort_unstable_by(|a, b| a.when.cmp(&b.when).then_with(|| a.name.cmp(&b.name)));
        matrix
            .variants
            .sort_unstable_by(|a, b| a.config.cmp(&b.config));
    }
    for exclusion in &mut def.exclusions {
        normalize_filters(&mut exclusion.when);
    }
    for behavior in &mut def.behaviors {
        normalize_filters(&mut behavior.when);
    }
    for campaign in &mut def.campaigns {
        normalize_filters(&mut campaign.when);
        campaign.cases.sort_unstable();
        campaign.behaviors.sort_unstable();
    }
    for resource in &mut def.resources {
        resource.hosts.sort_unstable();
    }
    for case in &mut def.cases {
        normalize_filters(&mut case.when);
        case.tags.sort_unstable();
        case.hosts.sort_unstable();
        case.requires.sort_unstable();
        for step in &mut case.steps {
            step.behaviors.sort_unstable();
            step.requires.sort_unstable();
            if let airstrike_model::Task::CommandMap { routes } = &mut step.task {
                for route in routes.iter_mut() {
                    normalize_filters(&mut route.when);
                }
                routes.sort_unstable_by(|a, b| {
                    a.when.cmp(&b.when).then_with(|| a.command.cmp(&b.command))
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Host, Step, TestCase};

    #[test]
    fn profile_union_and_value_order_are_independent_of_plan_identity() {
        let mut plan = Plan::default();
        plan.definition.matrices = serde_json::from_value(serde_json::json!([{
            "key":"editing", "dimensions":["role","platform"], "profiles":[
                {"when":{"platform":["linux"],"role":["editor","viewer"]}},
                {"when":{"platform":["macos"],"role":["viewer"]}}
            ]
        }]))
        .unwrap();
        let digest = plan_digest(&plan);
        let profiles = &mut plan.definition.matrices[0].profiles;
        profiles[0].when.get_mut("role").unwrap().reverse();
        profiles.reverse();
        assert_eq!(plan_digest(&plan), digest);
        plan.definition.matrices[0].profiles.pop();
        assert_ne!(plan_digest(&plan), digest);
    }

    #[test]
    fn distinguish_set_order_from_executable_order() {
        let mut plan = Plan::default();
        plan.definition.hosts = ["a", "b"]
            .map(|key| Host {
                key: key.into(),
                ..Host::default()
            })
            .into();
        plan.definition.cases.push(TestCase {
            tags: vec!["one".into(), "two".into()],
            steps: ["open", "close"]
                .map(|key| Step {
                    key: key.into(),
                    ..Step::default()
                })
                .into(),
            ..TestCase::default()
        });
        plan.scope
            .when
            .insert("role".into(), vec!["viewer".into(), "editor".into()]);
        plan.digest = plan_digest(&plan);
        plan.definition.hosts.reverse();
        plan.definition.cases[0].tags.reverse();
        plan.scope.when.get_mut("role").unwrap().reverse();
        assert_eq!(plan_digest(&plan), plan.digest);
        plan.definition.cases[0].steps.reverse();
        assert_ne!(plan_digest(&plan), plan.digest);
    }
}

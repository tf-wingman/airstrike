use airstrike_model::{Assignment, Definition, Job, Plan, Run, TestCase};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    Ready { host: String, build_host: String },
    Wait,
    Blocked(String),
}

// Prefer any viable candidate, then temporary congestion, then a hard blocker.
// For a single candidate the most restrictive requirement decides.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Availability {
    Ready,
    Busy,
    Quarantined,
    Missing,
}

#[derive(Default)]
struct Pool {
    used: u64,
    exclusive: usize,
    quarantined: bool,
}

impl Pool {
    fn add(&mut self, amount: u32, exclusive: bool, quarantined: bool) {
        self.used += u64::from(amount);
        self.exclusive += usize::from(exclusive);
        self.quarantined |= quarantined;
    }

    fn remove(&mut self, amount: u32, exclusive: bool) {
        self.used -= u64::from(amount);
        self.exclusive -= usize::from(exclusive);
    }

    fn check(&self, amount: u32, capacity: u32, exclusive: bool) -> Availability {
        if amount == 0 || amount > capacity {
            Availability::Missing
        } else if self.quarantined {
            Availability::Quarantined
        } else if self.exclusive != 0
            || (exclusive && self.used > 0)
            || self.used + u64::from(amount) > u64::from(capacity)
        {
            Availability::Busy
        } else {
            Availability::Ready
        }
    }
}

fn pool(def: &Definition, host: &str, key: &str) -> (String, String) {
    // Inventory resources are Target-wide, including those visible on several hosts.
    if def.resources.iter().any(|r| r.key == key) {
        (String::new(), key.to_owned())
    } else {
        (host.to_owned(), key.to_owned())
    }
}

fn case_for<'a>(plan: &'a Plan, job: &Job) -> Result<(&'a Assignment, &'a TestCase), String> {
    let assignment = plan
        .assignments
        .iter()
        .find(|a| a.key == job.assignment_key)
        .ok_or("Missing assignment for reservation")?;
    plan.definition
        .cases
        .iter()
        .find(|c| c.key == assignment.case)
        .map(|case| (assignment, case))
        .ok_or_else(|| "Missing case for reservation".into())
}

#[derive(Default)]
pub(super) struct Reservations {
    // An effect on a service may outlive the machine that invoked it.
    unresolved: HashSet<String>,
    slots: HashMap<String, Pool>,
    claims: HashMap<(String, String), Pool>,
}

fn reserved(job: &Job) -> bool {
    job.quarantined
        || super::work::active(job.status)
        || job.trials.iter().any(|trial| {
            trial
                .attempts
                .last()
                .is_some_and(|attempt| !attempt.status.terminal())
        })
}

impl Reservations {
    pub(super) fn snapshot(run: &Run, skip: Option<Uuid>, others: &[Run]) -> Result<Self, String> {
        if others.iter().any(|other| other.target_id != run.target_id) {
            return Err("Expected reservations from one Target".into());
        }
        let mut result = Self::default();
        for other in std::iter::once(run).chain(others.iter().filter(|other| other.id != run.id)) {
            for occupied in &other.jobs {
                if !reserved(occupied) || (other.id == run.id && Some(occupied.id) == skip) {
                    continue;
                }
                result.reserve(&other.plan, occupied)?;
            }
        }

        Ok(result)
    }

    pub(super) fn reserve(&mut self, plan: &Plan, job: &Job) -> Result<(), String> {
        if job.quarantined {
            self.unresolved.insert(job.assignment_key.clone());
        }
        self.pools(plan, job, |pool, count, exclusive| {
            pool.add(count, exclusive, job.quarantined);
        })
    }

    /// Exclude a continuation's own claims while choosing a placement.
    /// Restore them on Wait or Ready. A quarantine can never be discounted.
    pub(super) fn take_held(&mut self, plan: &Plan, job: &Job) -> Result<bool, String> {
        if job.quarantined || !reserved(job) {
            return Ok(false);
        }
        self.pools(plan, job, Pool::remove)?;
        Ok(true)
    }

    fn pools(
        &mut self,
        plan: &Plan,
        job: &Job,
        mut update: impl FnMut(&mut Pool, u32, bool),
    ) -> Result<(), String> {
        let (_, owner) = case_for(plan, job)?;
        let mut host_slot = |host: &str| {
            update(
                self.slots.entry(host.to_owned()).or_default(),
                1,
                owner.exclusive,
            )
        };
        host_slot(&job.host);
        if !job.build_host.is_empty() && job.build_host != job.host {
            host_slot(&job.build_host);
        }
        for (key, count) in &owner.claims {
            let id = pool(&plan.definition, &job.host, key);
            update(self.claims.entry(id).or_default(), *count, owner.exclusive);
        }
        Ok(())
    }

    fn choose(
        &self,
        def: &Definition,
        case: &TestCase,
        keys: &[String],
        pinned: &str,
        build: bool,
    ) -> (Availability, String) {
        let mut best = (Availability::Missing, String::new());
        for key in keys {
            if !pinned.is_empty() && key != pinned {
                continue;
            }
            let Some(host) = def.hosts.iter().find(|h| &h.key == key) else {
                continue;
            };
            if host.disabled
                || host.binding.is_empty()
                || !(if build { host.build } else { host.test })
            {
                continue;
            }
            let mut state = self
                .slots
                .get(key.as_str())
                .unwrap_or(&Pool::default())
                .check(1, host.parallelism.max(1), case.exclusive);
            if !build {
                for (claim, count) in &case.claims {
                    let capacity = match def.resources.iter().find(|r| &r.key == claim) {
                        Some(r)
                            if r.disabled || (!r.hosts.is_empty() && !r.hosts.contains(key)) =>
                        {
                            0
                        }
                        Some(r) => r.capacity,
                        None => host.capacity.get(claim).copied().unwrap_or_default(),
                    };
                    let id = pool(def, key, claim);
                    state = state.max(self.claims.get(&id).unwrap_or(&Pool::default()).check(
                        *count,
                        capacity,
                        case.exclusive,
                    ));
                }
            }
            if state < best.0 {
                best = (state, key.clone());
                if state == Availability::Ready {
                    break;
                }
            }
        }
        best
    }
}

/// Calculate one complete placement from a single Target snapshot. The caller
/// serializes admission under its scheduler lease and reserves both roles at once.
pub fn placement(run: &Run, job: &Job, others: &[Run]) -> Result<Placement, String> {
    let usage = Reservations::snapshot(run, Some(job.id), others)?;
    let (assignment, case) = case_for(&run.plan, job)?;
    Ok(select(&run.plan.definition, job, &usage, assignment, case))
}

pub(super) fn select(
    def: &Definition,
    job: &Job,
    usage: &Reservations,
    assignment: &Assignment,
    case: &TestCase,
) -> Placement {
    if !assignment.blocked.is_empty() {
        return Placement::Blocked(assignment.blocked.clone());
    }
    if job.cutoff {
        return Placement::Blocked("Dispatch closed for this job".into());
    }
    if job.quarantined || usage.unresolved.contains(&job.assignment_key) {
        return Placement::Blocked("The assignment is quarantined pending verification".into());
    }
    let (test, host) = usage.choose(def, case, &assignment.hosts, &job.host, false);
    let (build, build_host) = if case.build.is_empty() {
        (Availability::Ready, String::new())
    } else {
        usage.choose(def, case, &assignment.build_hosts, &job.build_host, true)
    };
    match test.max(build) {
        Availability::Ready => Placement::Ready { host, build_host },
        Availability::Busy => Placement::Wait,
        Availability::Missing => {
            Placement::Blocked("No eligible placement for the required resources".into())
        }
        Availability::Quarantined => {
            Placement::Blocked("Required resources are quarantined pending verification".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use airstrike_model::{Host, Resource, State};
    use uuid::Uuid;

    fn sample() -> Run {
        let mut run = Run {
            id: Uuid::now_v7(),
            ..Default::default()
        };
        run.plan.definition.hosts = ["left", "right"]
            .into_iter()
            .map(|name| Host {
                key: name.into(),
                binding: name.into(),
                test: true,
                parallelism: 2,
                capacity: [("ram".into(), 6)].into(),
                ..Default::default()
            })
            .collect();
        run.plan.definition.cases.push(TestCase {
            claims: [("ram".into(), 4)].into(),
            ..Default::default()
        });
        run.plan.assignments.push(Assignment {
            hosts: vec!["left".into(), "right".into()],
            ..Default::default()
        });
        run.jobs.push(Job {
            id: Uuid::now_v7(),
            ..Default::default()
        });
        run
    }

    #[test]
    fn count_host_capacity_separately_and_shared_volumes_once() {
        let mut run = sample();
        let mut other = sample();
        other.jobs[0].status = State::Running;
        other.jobs[0].host = "left".into();
        let probe = |run: &Run, other: &Run| {
            placement(run, &run.jobs[0], std::slice::from_ref(other)).unwrap()
        };
        assert_eq!(
            probe(&run, &other),
            Placement::Ready {
                host: "right".into(),
                build_host: String::new()
            }
        );
        for r in [&mut run, &mut other] {
            r.plan.definition.resources.push(Resource {
                key: "volume".into(),
                capacity: 1,
                ..Default::default()
            });
            r.plan.definition.cases[0].claims.insert("volume".into(), 1);
        }
        assert_eq!(probe(&run, &other), Placement::Wait);
        other.jobs[0].status = State::Error;
        other.jobs[0].quarantined = true;
        assert!(matches!(probe(&run, &other), Placement::Blocked(_)));
        other.jobs[0].quarantined = false;
        assert!(matches!(probe(&run, &other), Placement::Ready { .. }));
    }

    #[test]
    fn another_host_cannot_repeat_an_unreconciled_operation() {
        let mut pending = sample();
        pending.jobs[0].host = "left".into();
        pending.jobs[0].quarantined = true;
        pending.jobs[0].status = State::Error;
        let mut rerun = sample();
        let probe =
            |run: &Run| placement(run, &run.jobs[0], std::slice::from_ref(&pending)).unwrap();
        assert!(matches!(probe(&rerun), Placement::Blocked(_)));
        rerun.jobs[0].assignment_key = "independent".into();
        rerun.plan.assignments[0].key = "independent".into();
        assert!(matches!(probe(&rerun), Placement::Ready{host,..} if host=="right"));
    }

    #[test]
    fn pinned_builder_and_primary_reservations_cannot_bypass_exclusivity() {
        let mut run = sample();
        run.plan.definition.cases[0].build = "compile".into();
        run.plan.definition.hosts[0].build = true;
        run.plan.assignments[0].build_hosts = vec!["left".into()];
        let mut other = sample();
        other.jobs[0].status = State::Running;
        other.jobs[0].host = "left".into();
        other.plan.definition.cases[0].exclusive = true;
        assert_eq!(
            placement(&run, &run.jobs[0], &[other.clone()]).unwrap(),
            Placement::Wait
        );
        other.plan.definition.cases[0].exclusive = false;
        assert_eq!(
            placement(&run, &run.jobs[0], &[other.clone()]).unwrap(),
            Placement::Ready {
                host: "right".into(),
                build_host: "left".into()
            }
        );
        run.jobs[0].host = "left".into();
        assert_eq!(
            placement(&run, &run.jobs[0], &[other.clone()]).unwrap(),
            Placement::Wait
        );
        other.id = run.id; // A duplicate run ID must not mask a foreign snapshot.
        other.target_id = Uuid::now_v7();
        assert!(placement(&run, &run.jobs[0], &[other]).is_err());
    }
}

//! All selected grades share the time remaining after the step's interaction.

use std::time::Duration;

use airstrike_model::ObservationState;
use airstrike_providers::Error;
use tokio::time::{Instant, timeout_at};
use tokio_util::sync::CancellationToken;

pub(super) fn remaining(timeout_ms: u32, used_ms: u64) -> Instant {
    let budget = if timeout_ms == 0 {
        30_000
    } else {
        u64::from(timeout_ms)
    };
    Instant::now() + Duration::from_millis(budget.saturating_sub(used_ms))
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(super) enum Failure {
    #[error(transparent)]
    Provider(#[from] Error),
    #[error("Agent step timed out")]
    Deadline,
}

impl Failure {
    pub(super) fn state(&self) -> ObservationState {
        match self {
            Self::Provider(Error::Interrupted) => ObservationState::Aborted,
            Self::Provider(Error::Uncertain) => ObservationState::Uncertain,
            Self::Provider(
                Error::Configuration
                | Error::Unavailable
                | Error::Authentication
                | Error::ModelUnavailable
                | Error::EffortUnavailable
                | Error::Binding
                | Error::LostThread
                | Error::Busy,
            ) => ObservationState::Blocked,
            _ => ObservationState::Error,
        }
    }
}

/// A timeout revokes the provider call. Dropping a running turn without an
/// interruption receipt could hide an uncertain effect from the executor.
pub(super) async fn invoke<T, F: Future<Output = Result<T, Error>>>(
    deadline: Instant,
    cancel: &CancellationToken,
    turn: impl FnOnce(CancellationToken) -> F,
) -> Result<T, Failure> {
    if cancel.is_cancelled() {
        return Err(Error::Interrupted.into());
    }
    if Instant::now() >= deadline {
        return Err(Failure::Deadline);
    }
    let child = cancel.child_token();
    let pending = turn(child.clone());
    tokio::pin!(pending);
    let late = match timeout_at(deadline, &mut pending).await {
        Ok(result) if Instant::now() < deadline => return result.map_err(Into::into),
        Ok(result) => result,
        Err(_) => {
            child.cancel();
            pending.await
        }
    };
    match late {
        Err(Error::Uncertain) => Err(Error::Uncertain.into()),
        Err(Error::Interrupted) if cancel.is_cancelled() => Err(Error::Interrupted.into()),
        _ => Err(Failure::Deadline),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn refuse_a_new_turn_after_the_deadline_or_cancellation() {
        let token = CancellationToken::new();
        let unexpected = |_| async { panic!("provider should not be called") };
        let expired = remaining(0, 30_000);
        assert_eq!(
            invoke::<(), _>(expired, &token, unexpected).await,
            Err(Failure::Deadline)
        );
        token.cancel();
        let failure = invoke::<(), _>(remaining(0, 0), &token, unexpected)
            .await
            .unwrap_err();
        assert_eq!(failure.state(), ObservationState::Aborted);
    }

    #[tokio::test]
    async fn await_uncertain_interruption_without_cancelling_the_parent() {
        let token = CancellationToken::new();
        let failure = invoke::<(), _>(remaining(50, 0), &token, |child| async move {
            child.cancelled().await;
            tokio::task::yield_now().await;
            Err(Error::Uncertain)
        })
        .await
        .unwrap_err();
        assert_eq!(failure.state(), ObservationState::Uncertain);
        assert!(!token.is_cancelled());
    }
}

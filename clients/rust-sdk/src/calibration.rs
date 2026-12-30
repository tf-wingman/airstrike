use crate::{Client, Error, model::*};
use reqwest::Method;
use serde::Serialize;
use uuid::Uuid;

impl Client {
    /// Read Judge agreement counts and current human references for a frozen run.
    pub async fn calibration(&self, target: Uuid, run: Uuid) -> Result<Calibration, Error> {
        let path = format!("targets/{target}/runs/{run}/calibration");
        self.json(self.request(Method::GET, &path)).await
    }

    /// Append a human decision about a provisionally graded Assertion. The server
    /// validates eligibility against the frozen assessment. A correction must
    /// pin the current reference in `previous_id`. Reload on conflict.
    ///
    /// This neither changes the verdict nor runs a model. To reconcile an
    /// uncertain write, replay the exact input with [Self::with_key].
    pub async fn record_reference(
        &self,
        target: Uuid,
        run: Uuid,
        input: &ReferenceInput,
    ) -> Result<JudgeReference, Error> {
        if input.assessment_digest.trim().is_empty()
            || input.key.trim().is_empty()
            || input.trial_id.is_nil()
            || input.attempt_id.is_nil()
            || input.previous_id.is_some_and(|id| id.is_nil())
        {
            return Err(Error::local(
                "reference",
                "use the assessment digest, assertion key, trial and attempt IDs from the frozen run and the current reference ID for a correction",
            ));
        }
        if !matches!(
            input.verdict,
            Verdict::Pass | Verdict::Fail | Verdict::Inconclusive
        ) {
            return Err(Error::local(
                "reference",
                "choose pass, fail or inconclusive for the human verdict",
            ));
        }
        if input.reason.trim().is_empty()
            || input.reason.len() > 1024
            || input.reason.contains('\0')
        {
            return Err(Error::local(
                "reference",
                "provide a nonempty reason of at most 1024 UTF-8 bytes without NUL characters",
            ));
        }
        let path = format!("targets/{target}/runs/{run}/calibration");
        self.json(self.request(Method::POST, &path).json(input))
            .await
    }

    /// Read up to 100 references for an Assertion and trial, newest first.
    pub async fn calibration_history(
        &self,
        target: Uuid,
        run: Uuid,
        key: &str,
        trial_id: Uuid,
    ) -> Result<Vec<JudgeReference>, Error> {
        #[derive(Serialize)]
        struct History<'a> {
            key: &'a str,
            trial_id: Uuid,
        }
        let path = format!("targets/{target}/runs/{run}/calibration/history");
        self.json(
            self.request(Method::GET, &path)
                .query(&History { key, trial_id }),
        )
        .await
    }
}

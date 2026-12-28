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

    /// Read up to 100 references for a check and trial, newest first.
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

use crate::{Client, Error, model::*};
use reqwest::Method;
use uuid::Uuid;

impl Client {
    /// Compile a scope without dispatching work. Show the selection, omissions
    /// and warnings before sending the reviewed digest to [Self::start_run].
    pub async fn preview(&self, target: Uuid, scope: &LaunchScope) -> Result<Plan, Error> {
        let path = format!("targets/{target}/preview");
        self.json(self.request(Method::POST, &path).json(scope))
            .await
    }

    pub async fn start_run(&self, target: Uuid, body: &StartRun) -> Result<Run, Error> {
        let path = format!("targets/{target}/runs");
        self.json(self.request(Method::POST, &path).json(body))
            .await
    }

    pub async fn runs(&self, target: Uuid) -> Result<Vec<RunSummary>, Error> {
        let path = format!("targets/{target}/runs");
        self.json(self.request(Method::GET, &path)).await
    }

    pub async fn run(&self, target: Uuid, run: Uuid) -> Result<Run, Error> {
        let path = format!("targets/{target}/runs/{run}");
        self.json(self.request(Method::GET, &path)).await
    }

    /// Use the returned run ID. A retry or rerun can create a linked run.
    pub async fn control(&self, target: Uuid, run: Uuid, body: &Control) -> Result<Run, Error> {
        let path = format!("targets/{target}/runs/{run}/control");
        self.json(self.request(Method::POST, &path).json(body))
            .await
    }

    /// Reassess the recorded evidence without running new tests.
    pub async fn replay(&self, target: Uuid, run: Uuid) -> Result<Assessment, Error> {
        let path = format!("targets/{target}/runs/{run}/replay");
        self.json(self.request(Method::POST, &path)).await
    }
}

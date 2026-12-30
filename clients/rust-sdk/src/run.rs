use crate::{Client, Error, model::*};
use reqwest::Method;
use serde::Serialize;
use uuid::Uuid;

impl Client {
    /// Compile a scope without dispatching work. Show the selection, omissions
    /// and warnings before sending the reviewed digest to [Self::start_run].
    pub async fn preview(&self, target: Uuid, scope: &LaunchScope) -> Result<Plan, Error> {
        let path = format!("targets/{target}/preview");
        let plan: Plan = self
            .json(self.request(Method::POST, &path).json(scope))
            .await?;
        if plan.scope.matrix != scope.matrix {
            return Err(Error::local(
                "protocol",
                "preview returned a different Spec Matrix selection",
            ));
        }
        Ok(plan)
    }

    pub async fn start_run(&self, target: Uuid, body: &StartRun) -> Result<Run, Error> {
        let path = format!("targets/{target}/runs");
        self.json(self.request(Method::POST, &path).json(body))
            .await
    }

    /// Read the entire history. Prefer [Self::runs_page] for large Targets.
    pub async fn runs(&self, target: Uuid) -> Result<Vec<RunSummary>, Error> {
        let path = format!("targets/{target}/runs");
        self.json(self.request(Method::GET, &path)).await
    }

    /// Read open runs across the Target, including runs older than the
    /// current history page.
    pub async fn open_runs(&self, target: Uuid) -> Result<Vec<RunSummary>, Error> {
        let path = format!("targets/{target}/runs");
        self.json(self.request(Method::GET, &path).query(&[("open", true)]))
            .await
    }

    /// Read 1 to 200 summaries, newest first. Pass the last run ID of the
    /// preceding page to continue strictly before that run in this Target.
    pub async fn runs_page(
        &self,
        target: Uuid,
        limit: u16,
        before: Option<Uuid>,
    ) -> Result<Vec<RunSummary>, Error> {
        #[derive(Serialize)]
        struct Page {
            limit: u16,
            before: Option<Uuid>,
        }
        if !(1..=200).contains(&limit) {
            return Err(Error::local(
                "invalid_limit",
                "use a run page size from 1 to 200",
            ));
        }
        let path = format!("targets/{target}/runs");
        self.json(
            self.request(Method::GET, &path)
                .query(&Page { limit, before }),
        )
        .await
    }

    /// Read a single run's progress without transferring its plan or evidence.
    pub async fn run_summary(&self, target: Uuid, run: Uuid) -> Result<RunSummary, Error> {
        let path = format!("targets/{target}/runs/{run}/summary");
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

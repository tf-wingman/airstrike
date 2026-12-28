use crate::{Client, Error, model::*};
use reqwest::Method;
use uuid::Uuid;

impl Client {
    /// Read a Target and its current editable definition together.
    pub async fn target(&self, target: Uuid) -> Result<TargetDetail, Error> {
        self.json(self.request(Method::GET, &format!("targets/{target}")))
            .await
    }

    pub async fn update_target(&self, target: Uuid, body: &UpdateTarget) -> Result<Target, Error> {
        let path = format!("targets/{target}");
        self.json(self.request(Method::PATCH, &path).json(body))
            .await
    }

    /// Save the whole definition against the revision seen when editing began.
    pub async fn save_definition(
        &self,
        target: Uuid,
        body: &SaveDefinition,
    ) -> Result<TargetDetail, Error> {
        let path = format!("targets/{target}/definition");
        self.json(self.request(Method::PUT, &path).json(body)).await
    }

    pub async fn revisions(&self, target: Uuid) -> Result<Vec<Revision>, Error> {
        let path = format!("targets/{target}/revisions");
        self.json(self.request(Method::GET, &path)).await
    }

    pub async fn revision(&self, target: Uuid, revision: i32) -> Result<Definition, Error> {
        let path = format!("targets/{target}/revisions/{revision}");
        self.json(self.request(Method::GET, &path)).await
    }

    /// Operator-trusted Host profiles visible within this Target.
    pub async fn bindings(&self, target: Uuid) -> Result<Vec<Binding>, Error> {
        let path = format!("targets/{target}/bindings");
        self.json(self.request(Method::GET, &path)).await
    }

    pub async fn probe(&self, target: Uuid, body: &ProbeRequest) -> Result<ProbeResult, Error> {
        let path = format!("targets/{target}/probe");
        self.json(self.request(Method::POST, &path).json(body))
            .await
    }
}

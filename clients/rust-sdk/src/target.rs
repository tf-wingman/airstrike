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

    /// Atomically change the named coordinates without submitting a whole definition.
    pub async fn save_matrix_cells(
        &self,
        target: Uuid,
        body: &SaveMatrixCells,
    ) -> Result<TargetDetail, Error> {
        let path = format!("targets/{target}/matrix/cells");
        self.json(self.request(Method::POST, &path).json(body))
            .await
    }

    pub async fn revisions(&self, target: Uuid) -> Result<Vec<Revision>, Error> {
        let path = format!("targets/{target}/revisions");
        self.json(self.request(Method::GET, &path)).await
    }

    pub async fn revision(&self, target: Uuid, revision: i32) -> Result<Definition, Error> {
        let path = format!("targets/{target}/revisions/{revision}");
        self.json(self.request(Method::GET, &path)).await
    }

    /// Read a bounded, revision-pinned matrix view, including inherited decisions.
    pub async fn matrix_page(
        &self,
        target: Uuid,
        query: &MatrixPageRequest,
    ) -> Result<MatrixPage, Error> {
        let path = format!("targets/{target}/matrix/page");
        self.json(self.request(Method::POST, &path).json(query))
            .await
    }

    /// Preview a handpicked table as a product without saving it.
    pub async fn preview_product(
        &self,
        target: Uuid,
        query: &MatrixProductRequest,
    ) -> Result<MatrixProductPreview, Error> {
        let path = format!("targets/{target}/matrix/generate");
        self.json(self.request(Method::POST, &path).json(query))
            .await
    }

    /// Read implementation links for Cartesian matrices at one revision.
    pub async fn product_cases(
        &self,
        target: Uuid,
        query: &ProductCaseQuery,
    ) -> Result<ProductCasePage, Error> {
        let path = format!("targets/{target}/matrix/cases");
        self.json(self.request(Method::POST, &path).json(query))
            .await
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

    pub async fn members(&self, target: Uuid) -> Result<Vec<Member>, Error> {
        let path = format!("targets/{target}/members");
        self.json(self.request(Method::GET, &path)).await
    }

    /// Assign an access level or explicitly remove access with None.
    pub async fn change_membership(
        &self,
        target: Uuid,
        principal: Uuid,
        body: &ChangeMembership,
    ) -> Result<Vec<Member>, Error> {
        let path = format!("targets/{target}/members/{principal}");
        self.json(self.request(Method::PUT, &path).json(body)).await
    }

    pub async fn incidents(&self, target: Uuid) -> Result<Vec<Incident>, Error> {
        let path = format!("targets/{target}/incidents");
        self.json(self.request(Method::GET, &path)).await
    }

    pub async fn incident_action(
        &self,
        target: Uuid,
        incident: Uuid,
        body: &IncidentAction,
    ) -> Result<Incident, Error> {
        let path = format!("targets/{target}/incidents/{incident}");
        self.json(self.request(Method::POST, &path).json(body))
            .await
    }
}

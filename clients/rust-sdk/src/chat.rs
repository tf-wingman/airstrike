use crate::{Client, Error, model::*};
use reqwest::Method;
use uuid::Uuid;

impl Client {
    pub async fn models(&self, target: Uuid) -> Result<Vec<ProviderCatalog>, Error> {
        let path = format!("targets/{target}/models");
        self.json(self.request(Method::GET, &path)).await
    }

    pub async fn messages(&self, target: Uuid, agent: Option<&str>) -> Result<Vec<Message>, Error> {
        let path = format!("targets/{target}/messages");
        let mut request = self.request(Method::GET, &path);
        if let Some(agent) = agent {
            request = request.query(&[("agent", agent)]);
        }
        self.json(request).await
    }

    /// Acknowledges submission. Check [Self::messages] for the Agent's reply.
    pub async fn send_message(&self, target: Uuid, body: &SendMessage) -> Result<Message, Error> {
        let path = format!("targets/{target}/messages");
        self.json(self.request(Method::POST, &path).json(body))
            .await
    }

    pub async fn interrupt(&self, target: Uuid, agent: &str) -> Result<(), Error> {
        // Validate the path segment before URL normalization can change scope.
        if agent.len() > 64
            || !agent
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            || !agent
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return Err(Error::local("agent", "invalid Agent key"));
        }
        let path = format!("targets/{target}/agents/{agent}/interrupt");
        self.bytes(self.request(Method::POST, &path)).await?;
        Ok(())
    }
}

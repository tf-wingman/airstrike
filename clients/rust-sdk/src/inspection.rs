use crate::{
    Client, Error,
    model::{EventPage, LogPage},
};
use reqwest::Method;
use serde::Serialize;
use uuid::Uuid;

/// Keep a separate cursor for each Target, run and filter. Advance to the
/// page's next cursor only after consuming the returned entries.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct LogQuery {
    pub job_id: Option<Uuid>,
    pub attempt_id: Option<Uuid>,
    pub after: i64,
    pub limit: u32,
}

impl Default for LogQuery {
    fn default() -> Self {
        Self {
            job_id: None,
            attempt_id: None,
            after: 0,
            limit: 100,
        }
    }
}

/// Set wait_ms for a long poll. Reset after when switching Targets.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct EventQuery {
    pub after: i64,
    pub limit: u32,
    pub wait_ms: u32,
}

impl Default for EventQuery {
    fn default() -> Self {
        Self {
            after: 0,
            limit: 100,
            wait_ms: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum ReportFormat {
    #[default]
    Text,
    Html,
    Json,
}

impl Client {
    pub async fn logs(&self, target: Uuid, run: Uuid, query: &LogQuery) -> Result<LogPage, Error> {
        let path = format!("targets/{target}/runs/{run}/logs");
        self.json(self.request(Method::GET, &path).query(query))
            .await
    }

    pub async fn events(&self, target: Uuid, query: &EventQuery) -> Result<EventPage, Error> {
        let path = format!("targets/{target}/events");
        self.json(self.request(Method::GET, &path).query(query))
            .await
    }

    /// Read the latest event sequence, or zero for an empty Target. Call
    /// before fetching initial state, then start [Self::events] at this
    /// cursor to include changes made while the initial requests ran.
    pub async fn event_cursor(&self, target: Uuid) -> Result<i64, Error> {
        let path = format!("targets/{target}/events");
        let request = self.request(Method::GET, &path).query(&[("tail", true)]);
        let page: EventPage = self.json(request).await?;
        if page.more || !page.entries.is_empty() || page.next < 0 {
            return Err(Error::local("protocol", "invalid event cursor response"));
        }
        Ok(page.next)
    }

    /// Fetch a report verbatim for export. Render as inert text in clients.
    pub async fn report(
        &self,
        target: Uuid,
        run: Uuid,
        format: ReportFormat,
    ) -> Result<String, Error> {
        let path = format!("targets/{target}/runs/{run}/report");
        let request = self
            .request(Method::GET, &path)
            .query(&[("format", format)]);
        let (data, _) = self.bytes(request).await?;
        String::from_utf8(data)
            .map_err(|_| Error::local("protocol", "AirStrike returned a non-UTF-8 report"))
    }

    /// Download evidence by server-issued ID. Treat the contents and the
    /// recorded artifact name as untrusted data when saving a local copy.
    pub async fn artifact(
        &self,
        target: Uuid,
        run: Uuid,
        artifact: Uuid,
    ) -> Result<Vec<u8>, Error> {
        let path = format!("targets/{target}/runs/{run}/artifacts/{artifact}");
        let (data, _) = self.bytes(self.request(Method::GET, &path)).await?;
        Ok(data)
    }
}

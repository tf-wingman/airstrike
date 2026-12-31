//! Project registration binds one account to a source snapshot and an independent test checkout.
use crate::{App, Error, Result, app::overlap};
use airstrike_discovery::{ExecutionScope, Options, redact};
use airstrike_executor::Target;
use airstrike_repo::Repo;
use axum::{
    Json, Router,
    extract::{Path as Param, State},
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{Row, postgres::PgRow};
use std::{collections::BTreeSet, path::Path};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    pub max_cases: usize,
    pub max_agent_turns: usize,
    pub parallel: usize,
    pub timeout_secs: u64,
    pub runner_secs: u64,
    pub max_bytes: usize,
}

impl Budget {
    fn validate(&self) -> Result<()> {
        if !(1..=100000).contains(&self.max_cases)
            || !(1..=100000).contains(&self.max_agent_turns)
            || !(1..=32).contains(&self.parallel)
            || !(1..=31536000).contains(&self.timeout_secs)
            || !(1..=31536000).contains(&self.runner_secs)
            || !(1024..=67108864).contains(&self.max_bytes)
        {
            return Err(Error::bad(
                "Set positive limits within the project budget ranges.",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub kind: String,
    pub location: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub name: String,
    pub source: String,
    pub tests: String,
    pub inputs: Vec<Input>,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub inspect_tests: bool,
    pub targets: Vec<String>,
    pub budget: Budget,
    pub notes: String,
}

impl Settings {
    fn validate(&self, pool: &[Target]) -> Result<()> {
        if self.name.trim().is_empty()
            || self.name.chars().count() > 128
            || self.name.chars().any(char::is_control)
        {
            return Err(Error::bad("Enter a product name of 1 to 128 characters."));
        }
        self.budget.validate()?;
        if !Path::new(&self.tests).is_absolute()
            || (!self.source.is_empty() && !Path::new(&self.source).is_absolute())
        {
            return Err(Error::bad("Use absolute repository paths."));
        }
        if self.source.is_empty()
            && (self.inputs.is_empty()
                || self.inspect_tests
                || !self.include.is_empty()
                || !self.exclude.is_empty())
        {
            return Err(Error::bad(
                "Supply a product input. Only a source checkout supports path filters and test inspection.",
            ));
        }
        let mut selected = BTreeSet::new();
        if self
            .targets
            .iter()
            .any(|id| !selected.insert(id) || !pool.iter().any(|target| target.id == *id))
        {
            return Err(Error::bad("Select each authorized target at most once."));
        }
        for input in &self.inputs {
            if !matches!(
                input.kind.as_str(),
                "service" | "application" | "package" | "documentation"
            ) || input.location.trim().is_empty()
            {
                return Err(Error::bad(
                    "Each input needs a supported kind and location.",
                ));
            }
            if redact(&input.location) != input.location
                || redact(&input.description) != input.description
            {
                return Err(Error::bad("Remove credentials from product inputs."));
            }
        }
        if redact(&self.notes) != self.notes || redact(&self.name) != self.name {
            return Err(Error::bad(
                "Remove credentials from the product name and notes.",
            ));
        }
        ExecutionScope::new(&Options {
            include: self.include.clone(),
            exclude: self.exclude.clone(),
            blind: !self.inspect_tests,
            ..Default::default()
        })?;
        Ok(())
    }

    pub(crate) fn from_row(row: &PgRow) -> Result<Self> {
        let number = |name: &str| row.try_get::<i32, _>(name);
        Ok(Self {
            name: row.try_get("name")?,
            source: row.try_get("source_path")?,
            tests: row.try_get("test_path")?,
            inputs: row.try_get::<sqlx::types::Json<Vec<Input>>, _>("inputs")?.0,
            include: row.try_get("included_paths")?,
            exclude: row.try_get("excluded_paths")?,
            inspect_tests: row.try_get("inspect_tests")?,
            targets: row.try_get("targets")?,
            notes: row.try_get("notes")?,
            budget: Budget {
                max_cases: number("max_cases")? as usize,
                max_agent_turns: number("max_agent_turns")? as usize,
                parallel: number("parallel")? as usize,
                timeout_secs: number("timeout_secs")? as u64,
                runner_secs: number("runner_secs")? as u64,
                max_bytes: number("max_bytes")? as usize,
            },
        })
    }
}

#[derive(Clone, Debug)]
pub struct Project {
    pub id: Uuid,
    pub settings: Settings,
    pub repo: Repo,
}

#[derive(Serialize)]
struct Product {
    id: Uuid,
    #[serde(flatten)]
    settings: Settings,
    head: String,
    source_revision: String,
    updated_at: DateTime<Utc>,
}

impl App {
    fn resolve(&self, settings: &Settings) -> Result<Repo> {
        let source = (!settings.source.is_empty()).then(|| Path::new(&settings.source));
        let repo = Repo::open(&self.root, source, Path::new(&settings.tests))?;
        if self.reserved(repo.tests()) || repo.source().is_some_and(|p| self.reserved(p)) {
            return Err(Error::forbidden(
                "Use separate directories for AirStrike, scratch, packages, source and tests.",
            ));
        }
        Ok(repo)
    }

    pub async fn project(&self, id: Uuid) -> Result<Project> {
        let row = sqlx::query("SELECT * FROM workspace.project WHERE account_id=$1 AND id=$2")
            .bind(self.account_id)
            .bind(id)
            .fetch_one(&self.db)
            .await?;
        let settings = Settings::from_row(&row)?;
        let repo = self.resolve(&settings)?;
        if repo.tests() != Path::new(&settings.tests)
            || repo
                .source()
                .is_some_and(|p| p != Path::new(&settings.source))
        {
            return Err(Error::conflict(
                "The registered directory changed. Restore the original checkout.",
            ));
        }
        Ok(Project { id, settings, repo })
    }

    fn product(&self, row: PgRow) -> Result<Product> {
        let settings = Settings::from_row(&row)?;
        // A missing checkout must not hide the other registered projects.
        let repo = self.resolve(&settings).ok();
        let head = repo
            .as_ref()
            .and_then(|r| r.head().ok())
            .unwrap_or_default();
        let source_revision = repo
            .and_then(|r| r.source_head().ok().flatten())
            .unwrap_or_default();
        Ok(Product {
            id: row.try_get("id")?,
            settings,
            head,
            source_revision,
            updated_at: row.try_get("updated_at")?,
        })
    }

    async fn save(&self, existing: Option<Uuid>, mut settings: Settings) -> Result<Json<Product>> {
        settings.validate(&self.targets)?;
        let repo = self.resolve(&settings)?;
        settings.tests = repo.tests().to_string_lossy().into_owned();
        if let Some(source) = repo.source() {
            settings.source = source.to_string_lossy().into_owned();
            if repo.source_head()?.is_none() {
                return Err(Error::bad("Use a source checkout with a Git commit."));
            }
        }
        let mut tx = self.db.begin().await?;
        let id = existing.unwrap_or_else(Uuid::now_v7);
        if existing.is_some() {
            let row = sqlx::query(
                "SELECT * FROM workspace.project WHERE id=$1 AND account_id=$2 FOR UPDATE",
            )
            .bind(id)
            .bind(self.account_id)
            .fetch_one(&mut *tx)
            .await?;
            let previous = Settings::from_row(&row)?;
            if settings.source != previous.source || settings.tests != previous.tests {
                return Err(Error::conflict(
                    "Create a separate project to use different repository paths.",
                ));
            }
        } else {
            // Serialize only registrations. No account can turn a different project's source into a test workspace.
            sqlx::query("LOCK TABLE workspace.project IN SHARE ROW EXCLUSIVE MODE")
                .execute(&mut *tx)
                .await?;
            let rows: Vec<(String, String)> =
                sqlx::query_as("SELECT source_path,test_path FROM workspace.project")
                    .fetch_all(&mut *tx)
                    .await?;
            for (source, tests) in rows {
                if overlap(repo.tests(), Path::new(&tests))
                    || (!source.is_empty() && overlap(repo.tests(), Path::new(&source)))
                    || repo.source().is_some_and(|s| overlap(s, Path::new(&tests)))
                {
                    return Err(Error::conflict(
                        "A test workspace overlaps a registered project.",
                    ));
                }
            }
        }
        let sql = if existing.is_some() {
            "UPDATE workspace.project SET name=$3,source_path=$4,test_path=$5,inputs=$6,included_paths=$7,excluded_paths=$8,
                inspect_tests=$9,targets=$10,max_cases=$11,max_agent_turns=$12,parallel=$13,timeout_secs=$14,runner_secs=$15,
                max_bytes=$16,notes=$17,updated_at=now() WHERE id=$1 AND account_id=$2 RETURNING *"
        } else {
            "INSERT INTO workspace.project (id,account_id,name,source_path,test_path,inputs,included_paths,excluded_paths,
                inspect_tests,targets,max_cases,max_agent_turns,parallel,timeout_secs,runner_secs,max_bytes,notes)
                VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17) RETURNING *"
        };
        let b = &settings.budget;
        let row = sqlx::query(sql)
            .bind(id)
            .bind(self.account_id)
            .bind(settings.name.trim())
            .bind(&settings.source)
            .bind(&settings.tests)
            .bind(sqlx::types::Json(&settings.inputs))
            .bind(&settings.include)
            .bind(&settings.exclude)
            .bind(settings.inspect_tests)
            .bind(&settings.targets)
            .bind(b.max_cases as i32)
            .bind(b.max_agent_turns as i32)
            .bind(b.parallel as i32)
            .bind(b.timeout_secs as i32)
            .bind(b.runner_secs as i32)
            .bind(b.max_bytes as i32)
            .bind(&settings.notes)
            .fetch_one(&mut *tx)
            .await?;
        if existing.is_none() {
            tokio::task::spawn_blocking(move || repo.init()).await??;
        }
        tx.commit().await?;
        Ok(Json(self.product(row)?))
    }
}

async fn list(State(app): State<App>) -> Result<Json<Vec<Product>>> {
    let rows = sqlx::query("SELECT * FROM workspace.project WHERE account_id=$1 ORDER BY name,id")
        .bind(app.account_id)
        .fetch_all(&app.db)
        .await?;
    tokio::task::spawn_blocking(move || {
        rows.into_iter()
            .map(|row| app.product(row))
            .collect::<Result<Vec<_>>>()
            .map(Json)
    })
    .await?
}

async fn get_project(State(app): State<App>, Param(id): Param<Uuid>) -> Result<Json<Product>> {
    let row = sqlx::query("SELECT * FROM workspace.project WHERE account_id=$1 AND id=$2")
        .bind(app.account_id)
        .bind(id)
        .fetch_one(&app.db)
        .await?;
    Ok(Json(app.product(row)?))
}

async fn create(State(app): State<App>, Json(settings): Json<Settings>) -> Result<Json<Product>> {
    app.save(None, settings).await
}

async fn update(
    State(app): State<App>,
    Param(id): Param<Uuid>,
    Json(settings): Json<Settings>,
) -> Result<Json<Product>> {
    app.save(Some(id), settings).await
}

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/projects", get(list).post(create))
        .route("/api/projects/{id}", get(get_project).put(update))
        .route(
            "/api/targets",
            get(|State(app): State<App>| async move { Json(app.targets) }),
        )
        .route(
            "/api/catalog",
            get(|| async { Json(airstrike_methods::catalog()) }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn deployment() -> Settings {
        serde_json::from_value(json!({"name":"Sample","source":"","tests":"/tmp/own-repository",
            "inputs":[{"kind":"service","location":"https://demo.invalid/v1","description":"Queries"}],
            "targets":[],"include":[],"exclude":[],"inspect_tests":false,"notes":"",
            "budget":{"max_cases":4,"max_agent_turns":8,"parallel":2,"timeout_secs":10,"runner_secs":60,"max_bytes":4096}})).unwrap()
    }

    #[test]
    fn black_box_input_cannot_grant_access_to_source_or_other_targets() {
        let mut project = deployment();
        assert!(project.validate(&[]).is_ok());
        project.inspect_tests = true;
        assert!(project.validate(&[]).is_err());
        project.inspect_tests = false;
        project.targets.push("unavailable".into());
        assert!(project.validate(&[Target::local("installed")]).is_err());
        project.targets.clear();
        project.inputs[0].location = "https://user:key@demo.invalid/v1".into();
        assert!(project.validate(&[]).is_err());
    }

    #[test]
    fn unsafe_paths_and_limits_fail_before_registration() {
        let mut project = deployment();
        project.tests = "../relative".into();
        assert!(project.validate(&[]).is_err());
        project = deployment();
        project.budget.max_agent_turns = 0;
        assert!(project.validate(&[]).is_err());
        project = deployment();
        project.source = "/tmp/source".into();
        project.include.push("../outside".into());
        assert!(project.validate(&[]).is_err());
    }
}

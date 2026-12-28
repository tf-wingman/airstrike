//! Target-scoped PostgreSQL persistence. The server authenticates the actor,
//! and each transaction checks current membership under PostgreSQL row security.
//! Keep provider, worker and object-store operations outside these transactions.

use airstrike_model::{Access, Target};
use sqlx::{Connection, PgConnection, PgPool, Postgres, postgres::PgPoolOptions, types::Json};
use std::{collections::BTreeMap, sync::Arc};
use uuid::Uuid;

mod chat;
mod command;
mod discovery;
mod enrollment;
mod evidence;
mod history;
mod iteration;
mod judge;
mod lease;
mod membership;
mod run;
mod streams;
mod target;
pub use chat::ChatHistory;
pub use command::Command;
pub use iteration::Iteration;
pub use lease::Lease;

type Tx = sqlx::Transaction<'static, Postgres>;
pub type Result<T> = std::result::Result<T, Error>;

/// Only the non-internal variants contain messages suitable for a client.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Record not found")]
    NotFound,
    #[error("Insufficient Target access")]
    Forbidden,
    #[error("{0}")]
    Conflict(String),
    #[error("{0}")]
    Invalid(String),
    #[error("Storage failure")]
    Internal(#[from] anyhow::Error),
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Internal(error.into())
    }
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        match &error {
            sqlx::Error::RowNotFound => return Self::NotFound,
            sqlx::Error::Database(db) => match db.code().as_deref() {
                Some("42501") => return Self::Forbidden,
                Some("23505" | "23P01") => {
                    return Self::Conflict("A record or resource is already in use".into());
                }
                Some("23503") => {
                    return Self::Invalid("Invalid or missing related record".into());
                }
                Some("22021" | "22P05") => {
                    return Self::Invalid("Unsupported text or embedded null character".into());
                }
                Some("23502" | "23514" | "22001" | "22003" | "22P02") => {
                    return Self::Invalid("The record violates a storage constraint".into());
                }
                Some("40001" | "40P01") => {
                    return Self::Conflict("Concurrent update, retry this request".into());
                }
                _ => {}
            },
            _ => {}
        }
        Self::Internal(error.into())
    }
}

#[derive(Clone, Debug)]
pub struct Actor {
    pub id: Uuid,
    pub name: String,
}

#[derive(Clone)]
pub struct Store {
    pool: PgPool,
    bindings: Arc<BTreeMap<String, String>>,
}

/// Cheap handle. Holding a Scope confers no rights past a change in membership.
#[derive(Clone)]
pub struct Scope {
    store: Store,
    actor: Uuid,
    target: Uuid,
    lease: Option<Lease>,
}

impl Store {
    /// Apply the embedded, checksummed SQL migrations with a separate login.
    /// The migration connection is never put in the service pool.
    pub async fn migrate(url: &str) -> Result<()> {
        Self::migrate_session(PgConnection::connect(url).await?).await
    }

    /// Use the same PostgreSQL session that holds the installation lock.
    /// Closing it releases the lock after every migration has completed.
    pub async fn migrate_session(mut connection: PgConnection) -> Result<()> {
        sqlx::migrate!("../db/migrations")
            .run(&mut connection)
            .await
            .map_err(anyhow::Error::from)?;
        connection.close().await?;
        Ok(())
    }

    /// Use a restricted runtime login. Reject privileged connections even when a
    /// connection string for a schema installation was accidentally supplied.
    pub async fn connect(url: &str) -> Result<Self> {
        let pool = PgPoolOptions::new().connect(url).await?;
        let privileged: bool = sqlx::query_scalar(
            "SELECT rolsuper OR rolbypassrls
                 OR pg_has_role(current_user, c.relowner, 'MEMBER')
             FROM pg_roles CROSS JOIN pg_class c
             WHERE rolname = current_user AND c.oid = 'access.target'::regclass",
        )
        .fetch_one(&pool)
        .await?;
        if privileged {
            return Err(Error::Invalid("Use a restricted database login".into()));
        }
        Ok(Self {
            pool,
            bindings: Arc::default(),
        })
    }

    pub async fn ping(&self) -> Result<()> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }

    pub fn scope(&self, actor: Uuid, target: Uuid) -> Scope {
        Scope {
            store: self.clone(),
            actor,
            target,
            lease: None,
        }
    }

    async fn begin(&self, actor: Uuid, target: Option<Uuid>, read_only: bool) -> Result<Tx> {
        // Pin both isolation levels regardless of per-role defaults. Writers
        // must see membership and idempotency records committed while waiting.
        let begin = if read_only {
            "BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY"
        } else {
            "BEGIN ISOLATION LEVEL READ COMMITTED"
        };
        let mut tx = self.pool.begin_with(begin).await?;
        // Always set both variables, including the empty Target on list and
        // bootstrap. LOCAL settings disappear on commit or rollback.
        sqlx::query(
            "SELECT set_config('airstrike.actor_id', $1, true),
                    set_config('airstrike.target_id', $2, true)",
        )
        .bind(actor.to_string())
        .bind(target.map(|id| id.to_string()).unwrap_or_default())
        .execute(&mut *tx)
        .await?;
        Ok(tx)
    }

    /// Called only with principals from the server's trusted configuration.
    pub async fn ensure_actor(&self, actor: &Actor) -> Result<()> {
        if actor.id.is_nil() || actor.name.trim().is_empty() {
            return Err(Error::Invalid("Actor ID and name are required".into()));
        }
        let mut tx = self.begin(actor.id, None, false).await?;
        sqlx::query("SELECT access.bootstrap_principal($1, $2)")
            .bind(actor.id)
            .bind(&actor.name)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn targets(&self, actor: Uuid) -> Result<Vec<Target>> {
        let mut tx = self.begin(actor, None, true).await?;
        let targets = sqlx::query_scalar::<_, Json<Target>>(TARGETS)
            .bind(actor)
            .bind(None::<Uuid>)
            .fetch_all(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(targets.into_iter().map(|Json(t)| t).collect())
    }
}

const TARGETS: &str = "
    SELECT jsonb_build_object(
        'id', t.id, 'name', t.name,
        'description', coalesce(t.details->>'description', ''),
        'source', t.source, 'source_revision', coalesce(t.details->>'source_revision', ''),
        'revision', t.revision, 'access', m.role, 'archived', t.deleted_at IS NOT NULL,
        'created_at', t.created_at, 'updated_at', t.updated_at
    )
    FROM access.target t JOIN access.principal_in_target m ON t.id = m.target_id
    WHERE m.principal_id = $1 AND m.deleted_at IS NULL AND ($2::uuid IS NULL OR t.id = $2)
    ORDER BY t.name, t.id";

impl Scope {
    pub fn actor_id(&self) -> Uuid {
        self.actor
    }

    pub fn target_id(&self) -> Uuid {
        self.target
    }

    async fn target_in(&self, tx: &mut Tx, minimum: Access) -> Result<Target> {
        let Json(target) = sqlx::query_scalar::<_, Json<Target>>(TARGETS)
            .bind(self.actor)
            .bind(self.target)
            .fetch_one(&mut **tx)
            .await?;
        if target.access < minimum {
            return Err(Error::Forbidden);
        }
        Ok(target)
    }

    async fn read_as(&self, minimum: Access) -> Result<(Tx, Target)> {
        let mut tx = self
            .store
            .begin(self.actor, Some(self.target), true)
            .await?;
        let target = self.target_in(&mut tx, minimum).await?;
        Ok((tx, target))
    }

    async fn read(&self) -> Result<Tx> {
        Ok(self.read_as(Access::Viewer).await?.0)
    }

    pub async fn authorize(&self, minimum: Access) -> Result<Target> {
        let (tx, target) = self.read_as(minimum).await?;
        tx.commit().await?;
        Ok(target)
    }

    async fn write_as(&self, minimum: Access, allow_archived: bool) -> Result<(Tx, Target)> {
        let mut tx = self
            .store
            .begin(self.actor, Some(self.target), false)
            .await?;
        // Acquire the lock before reading membership and mutable state. Under
        // READ COMMITTED, queued writers see the previous writer's commit.
        // This also keeps event and log cursors in commit order per Target.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::text, 0))")
            .bind(self.target.to_string())
            .execute(&mut *tx)
            .await?;
        let target = self.target_in(&mut tx, minimum).await?;
        if target.archived && !allow_archived {
            return Err(Error::Conflict("Target is archived".into()));
        }
        if let Some(lease) = self.lease {
            self.check_lease(&mut tx, lease).await?;
        }
        Ok((tx, target))
    }

    async fn write(&self) -> Result<Tx> {
        Ok(self.write_as(Access::Operator, false).await?.0)
    }
}

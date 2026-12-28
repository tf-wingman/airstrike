use crate::{Error, Result, Scope, Tx};
use chrono::{DateTime, Utc};
use uuid::Uuid;

/// The generation fences a process that resumes after a pause, including
/// one using the same holder ID as a later scheduler process.
#[derive(Debug, Clone, Copy, sqlx::FromRow)]
pub struct Lease {
    pub target: Uuid,
    pub holder: Uuid,
    pub generation: i64,
    pub expires_at: DateTime<Utc>,
}

fn validate_ttl(seconds: i32) -> Result<()> {
    if seconds < 1 {
        return Err(Error::Invalid("Lease lifetime must be positive".into()));
    }
    Ok(())
}

impl Scope {
    /// Claims a single scheduler for this Target. PostgreSQL is the clock for
    /// claiming, renewing and checking ownership. A live claim returns None.
    pub async fn acquire_lease(&self, holder: Uuid, ttl_seconds: i32) -> Result<Option<Lease>> {
        validate_ttl(ttl_seconds)?;
        if holder.is_nil() {
            return Err(Error::Invalid("A lease holder is required".into()));
        }
        let mut tx = self.write().await?;
        let lease = sqlx::query_as::<_, Lease>(
            "INSERT INTO execution.lease AS current_lease
                 (target_id, holder, generation, expires_at)
             VALUES ($1, $2, 1, clock_timestamp() + $3::int * interval '1 second')
             ON CONFLICT (target_id) DO UPDATE
                 SET holder = excluded.holder,
                     generation = current_lease.generation + 1,
                     expires_at = excluded.expires_at
                 WHERE current_lease.expires_at <= clock_timestamp()
             RETURNING target_id AS target, holder, generation, expires_at",
        )
        .bind(self.target)
        .bind(holder)
        .bind(ttl_seconds)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(lease)
    }

    /// Use the returned handle for every write by the scheduler, including
    /// observation ingestion, recovery and release.
    pub fn with_lease(&self, lease: Lease) -> Self {
        Self {
            lease: Some(lease),
            ..self.clone()
        }
    }

    pub(super) async fn check_lease(&self, tx: &mut Tx, lease: Lease) -> Result<()> {
        if self.target != lease.target {
            return Err(Error::Forbidden);
        }
        let current: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM execution.lease
              WHERE target_id = $1 AND holder = $2 AND generation = $3
                AND expires_at > clock_timestamp())",
        )
        .bind(self.target)
        .bind(lease.holder)
        .bind(lease.generation)
        .fetch_one(&mut **tx)
        .await?;
        if !current {
            return Err(Error::Conflict("Scheduler lease lost".into()));
        }
        Ok(())
    }

    pub async fn renew_lease(&self, ttl_seconds: i32) -> Result<()> {
        validate_ttl(ttl_seconds)?;
        self.set_expiry(ttl_seconds).await
    }

    /// Expire in place so the next scheduler receives a strictly larger generation.
    pub async fn release_lease(&self) -> Result<()> {
        self.set_expiry(0).await
    }

    async fn set_expiry(&self, ttl_seconds: i32) -> Result<()> {
        let lease = self.lease.ok_or(Error::Forbidden)?;
        let mut tx = self.write().await?;
        let result = sqlx::query(
            "UPDATE execution.lease
                SET expires_at = clock_timestamp() + $4::int * interval '1 second'
              WHERE target_id = $1 AND holder = $2 AND generation = $3
                AND expires_at > clock_timestamp()",
        )
        .bind(self.target)
        .bind(lease.holder)
        .bind(lease.generation)
        .bind(ttl_seconds)
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() != 1 {
            return Err(Error::Conflict("Scheduler lease lost".into()));
        }
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_ttl_reserved_for_release() {
        assert!(validate_ttl(0).is_err());
        assert!(validate_ttl(-1).is_err());
        assert!(validate_ttl(1).is_ok());
    }
}

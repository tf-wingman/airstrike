-- Idempotent worker submissions are scoped to an individual execution attempt.
ALTER TABLE evidence.object_version ADD COLUMN producer_key text CHECK (
    producer_key IS NULL OR (btrim(producer_key) <> '' AND job_id IS NOT NULL AND attempt_id IS NOT NULL)
);


CREATE UNIQUE INDEX evidence_receipt ON evidence.object_version (target_id, run_id, job_id, attempt_id, producer_key)
    WHERE producer_key IS NOT NULL;

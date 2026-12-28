-- Validate placement once per launch, after the service has inserted the job batch.
-- Unique assignment keys and the plan FK prevent a job from occupying two slots.
CREATE FUNCTION execution.require_jobs() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    expected integer := jsonb_array_length(NEW.data #> '{plan,assignments}');
BEGIN
    IF jsonb_array_length(NEW.data -> 'jobs') <> expected
        OR (SELECT count(*) FROM execution.job j
            WHERE j.target_id = NEW.target_id AND j.run_id = NEW.id) <> expected
        OR EXISTS (
            SELECT j.id, j.assignment_key FROM execution.job j
            WHERE j.target_id = NEW.target_id AND j.run_id = NEW.id
            EXCEPT
            SELECT (job ->> 'id')::uuid, job ->> 'assignment_key'
            FROM jsonb_array_elements(NEW.data -> 'jobs') job
        )
    THEN
        RAISE check_violation USING MESSAGE = 'Each accepted assignment requires its own matching job';
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER require_jobs AFTER INSERT ON execution.run
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION execution.require_jobs();

-- A verification changes pending_quarantine through the incident record.
-- The original job continues to show that the work was quarantined.
CREATE FUNCTION execution.reject_job_rewrite() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    RAISE check_violation USING MESSAGE = 'Cannot clear a quarantine or reopen a terminal job';
END
$$;

CREATE TRIGGER preserve_job_history AFTER UPDATE ON execution.job
    FOR EACH ROW WHEN (
        (OLD.quarantined AND NOT NEW.quarantined)
        OR (OLD.status IN ('aborted', 'finished', 'blocked', 'error') AND NEW.status <> OLD.status)
    )
    EXECUTE FUNCTION execution.reject_job_rewrite();

REVOKE ALL ON FUNCTION execution.require_jobs(), execution.reject_job_rewrite() FROM PUBLIC;

BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
INSERT INTO audit.command (actor_id, target_id, operation, request_key, request_digest)
VALUES (access.actor_id(), NULL, 'create', 'same', 'body');


UPDATE audit.command SET response = '{"id":"00000000-0000-0000-0000-000000000011"}';
DO $$
BEGIN
    ASSERT (SELECT count(*) FROM audit.command) = 1;
    INSERT INTO audit.command (actor_id, target_id, operation, request_key, request_digest)
    VALUES (access.actor_id(), NULL, 'create', 'same', 'different')
    ON CONFLICT (actor_id, target_id, operation, request_key) DO NOTHING;
    ASSERT NOT FOUND;
    UPDATE audit.command SET response = '{}';
    ASSERT NOT FOUND;
END
$$;

SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
INSERT INTO audit.command (actor_id, target_id, operation, request_key, request_digest)
VALUES (access.actor_id(), access.target_id(), 'probe', 'same', 'body');


INSERT INTO audit.event (target_id, actor_id, kind, data)
VALUES (access.target_id(), access.actor_id(), 'probe.requested', '{}');


INSERT INTO execution.log_entry (target_id, run_id, job_id, attempt_id, source, level, message)
SELECT target_id, run_id, job_id, id, 'executor', 'info', 'finished' FROM execution.attempt;
INSERT INTO evidence.object_version (target_id, run_id, job_id, attempt_id, storage_key, digest, size_bytes, content_type)
SELECT target_id, run_id, job_id, id, 'log.1', 'digest', 7, 'text/plain' FROM execution.attempt;
COMMIT;

BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
DO $$
BEGIN
    ASSERT (SELECT count(*) FROM audit.command WHERE response IS NULL) = 1;
    ASSERT (SELECT count(*) FROM audit.event) = 1;
    ASSERT (SELECT count(*) FROM evidence.object_version) = 1;
    ASSERT (SELECT count(*) FROM execution.log_entry) = 1;
    UPDATE audit.command SET response = '{"available":true}';
    ASSERT FOUND;
    BEGIN
        UPDATE execution.log_entry SET message = 'changed';
        RAISE EXCEPTION 'Overwrote a log';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;
    BEGIN
        INSERT INTO execution.log_entry (target_id, run_id, job_id, attempt_id, source, level, message)
        SELECT target_id, run_id, null, attempt_id, source, level, message FROM execution.log_entry;
        RAISE EXCEPTION 'Accepted an attempt without the associated job';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
END
$$;
COMMIT;

BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000002';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
DO $$
BEGIN
    ASSERT NOT EXISTS (SELECT FROM audit.command);
    ASSERT (SELECT count(*) FROM execution.log_entry) = 1;
END
$$;
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000012';
DO $$
BEGIN
    ASSERT NOT EXISTS (SELECT FROM execution.log_entry);
    ASSERT NOT EXISTS (SELECT FROM audit.event);
    ASSERT NOT EXISTS (SELECT FROM evidence.object_version);
END
$$;
ROLLBACK;

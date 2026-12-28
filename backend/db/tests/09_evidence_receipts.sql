BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';

DO $$
BEGIN
    INSERT INTO evidence.object_version
        (target_id, run_id, job_id, attempt_id, producer_key, storage_key, digest, size_bytes, content_type)
    SELECT target_id, run_id, job_id, id, 'first', 'screenshot.1', 'digest', 7, 'image/png'
    FROM execution.attempt;
    ASSERT FOUND;
    INSERT INTO evidence.object_version
        (target_id, run_id, job_id, attempt_id, producer_key, storage_key, digest, size_bytes, content_type)
    SELECT target_id, run_id, job_id, id, 'first', 'screenshot.2', 'digest', 7, 'image/png'
    FROM execution.attempt ON CONFLICT DO NOTHING;
    ASSERT NOT FOUND;
    BEGIN
        INSERT INTO evidence.object_version
            (target_id, run_id, producer_key, storage_key, digest, size_bytes, content_type)
        SELECT target_id, run_id, 'second', 'screenshot.3', 'digest', 7, 'image/png' FROM execution.attempt;
        RAISE EXCEPTION 'Stored a producer key without the originating attempt';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
END
$$;
ROLLBACK;

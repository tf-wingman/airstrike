BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
SELECT access.change_membership('00000000-0000-0000-0000-000000000002', 'operator');
UPDATE execution.job SET data = data || '{"quarantined":true}'::jsonb;

SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000002';
DO $$
DECLARE
    incident uuid := uuidv7();
    body jsonb;
BEGIN
    ASSERT (SELECT count(*) FROM execution.pending_quarantine) = 1;
    SELECT jsonb_build_object(
        'id', incident, 'target_id', target_id, 'run_id', run_id, 'job_id', job_id,
        'revision', 1, 'status', 'open', 'actions', '[{"command":"note"}]'::jsonb
    ) INTO body FROM execution.pending_quarantine;
    INSERT INTO recovery.incident (id, target_id, run_id, job_id, revision, status, data)
    SELECT incident, target_id, run_id, job_id, 1, 'open', body FROM execution.pending_quarantine;
    BEGIN
        UPDATE recovery.incident SET revision = 2, status = 'resolved',
            data = data || '{"revision":2,"status":"resolved","resolution":"unchecked"}'::jsonb;
        RAISE EXCEPTION 'Operator released a quarantine';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;
    BEGIN
        UPDATE recovery.incident SET revision = 2, data = data || '{"revision":2,"actions":[]}'::jsonb;
        RAISE EXCEPTION 'Operator erased a prior action';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    UPDATE enrollment.dedication SET released_at = clock_timestamp();
    ASSERT NOT FOUND;
    BEGIN
        INSERT INTO enrollment.dedication (target_id, host_key, identity) VALUES (access.target_id(), 'new', 'new');
        RAISE EXCEPTION 'Operator changed the inventory';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;
END
$$;

SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
UPDATE recovery.incident SET revision = 2, status = 'resolved',
    data = data || '{"revision":2,"status":"resolved","resolution":"verified"}'::jsonb;
DO $$
BEGIN
    ASSERT NOT EXISTS (SELECT FROM execution.pending_quarantine);
    ASSERT (SELECT count(*) FROM execution.job WHERE quarantined) = 1;
    ASSERT (SELECT count(*) FROM recovery.incident_revision) = 2;
END
$$;
ROLLBACK;

BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
DO $$
DECLARE
    next_id uuid := uuidv7();
    changes jsonb := jsonb_build_object('id', next_id, 'revision', 1, 'status', 'running');
BEGIN
    BEGIN
        INSERT INTO execution.run (id, target_id, plan_id, actor_id, revision, status, data, summary)
        SELECT next_id, target_id, plan_id, actor_id, 1, 'running', data || changes, summary || changes
        FROM execution.run;
        SET CONSTRAINTS ALL IMMEDIATE;
        RAISE EXCEPTION 'Committed a run without all of its jobs';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        UPDATE execution.job SET data = data || '{"quarantined":false}'::jsonb;
        RAISE EXCEPTION 'Cleared historical quarantine';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        UPDATE execution.job SET status = 'running', data = data || '{"status":"running"}'::jsonb;
        RAISE EXCEPTION 'Reopened a terminal job';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
END
$$;
ROLLBACK;

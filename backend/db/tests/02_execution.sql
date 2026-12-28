BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';

DO $$
DECLARE
    target uuid := access.target_id();
    plan uuid := uuidv7();
    run uuid := '00000000-0000-0000-0000-000000000021';
    job uuid := '00000000-0000-0000-0000-000000000031';
    trial uuid := uuidv7();
    attempt uuid := '00000000-0000-0000-0000-000000000041';
    holder_id uuid := uuidv7();
    frozen jsonb;
    body jsonb;
    job_data jsonb;
BEGIN
    SELECT jsonb_build_object(
        'target_id', target, 'revision', 1, 'digest', 'plan', 'definition', definition,
        'assignments', '[{"key":"one","case":"example","trials":1,"min_pass":1}]'::jsonb,
        'obligations', '[]'::jsonb
    ) INTO frozen FROM specification.revision;
    INSERT INTO planning.plan (id, target_id, revision, digest, data)
    VALUES (plan, target, 1, 'plan', frozen);
    ASSERT (SELECT count(*) FROM planning.assignment) = 1;
    BEGIN
        UPDATE planning.plan SET digest = 'rewritten';
        RAISE EXCEPTION 'Rewrote frozen plan';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;

    job_data := jsonb_build_object('id', job, 'assignment_key', 'one', 'status', 'running');
    body := jsonb_build_object('id', run, 'target_id', target, 'status', 'running', 'revision', 1,
                               'parent_run_id', NULL, 'jobs', jsonb_build_array(job_data), 'plan', frozen);
    INSERT INTO execution.run (id, target_id, plan_id, actor_id, revision, status, data, summary)
    VALUES (run, target, plan, access.actor_id(), 1, 'running', body, body - 'plan');

    INSERT INTO execution.job (id, target_id, run_id, plan_id, assignment_key, status, data)
    VALUES (job, target, run, plan, 'one', 'running', job_data);

    INSERT INTO execution.trial (id, target_id, run_id, job_id, ordinal, data)
    VALUES (trial, target, run, job, 1, jsonb_build_object('id', trial, 'ordinal', 1));

    INSERT INTO execution.attempt (id, target_id, run_id, job_id, trial_id, ordinal, status, data)
    VALUES (attempt, target, run, job, trial, 1, 'finished',
        jsonb_build_object('id', attempt, 'ordinal', 1, 'status', 'finished'));
    BEGIN
        UPDATE execution.attempt SET data = data || '{"observations":[]}'::jsonb;
        RAISE EXCEPTION 'Rewrote finished attempt';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        UPDATE execution.run SET data = data || '{"revision":3}'::jsonb, revision = 3,
                                 summary = summary || '{"revision":3}'::jsonb;
        RAISE EXCEPTION 'Skipped a revision';
    EXCEPTION WHEN check_violation THEN NULL;
    END;

    job_data := job_data || '{"status":"error","quarantined":true}'::jsonb;
    UPDATE execution.job SET status = 'error', data = job_data;
    body := body || jsonb_build_object('status', 'error', 'revision', 2, 'jobs', jsonb_build_array(job_data));
    UPDATE execution.run SET data = body, summary = body - 'plan', revision = 2, status = 'error';
    ASSERT (SELECT count(*) FROM execution.run_revision) = 2;
    BEGIN
        body := body || '{"status":"running","revision":3}'::jsonb;
        UPDATE execution.run SET data = body, summary = body - 'plan', revision = 3, status = 'running';
        RAISE EXCEPTION 'Reopened a terminal run';
    EXCEPTION WHEN check_violation THEN NULL;
    END;

    INSERT INTO execution.lease (target_id, holder, generation, expires_at)
        VALUES (target, holder_id, 1, clock_timestamp() + interval '1 minute');
    BEGIN
        UPDATE execution.lease SET holder = uuidv7(), generation = 2;
        RAISE EXCEPTION 'Stole a live lease';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    UPDATE execution.lease SET expires_at = clock_timestamp();
    BEGIN
        UPDATE execution.lease SET expires_at = clock_timestamp() + interval '1 minute';
        RAISE EXCEPTION 'Revived a stale lease';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    UPDATE execution.lease SET holder = uuidv7(), generation = 2, expires_at = clock_timestamp() + interval '1 minute';
    ASSERT (SELECT generation FROM execution.lease) = 2;
END
$$;
COMMIT;

BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000002';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000012';
DO $$
BEGIN
    ASSERT NOT EXISTS (SELECT FROM planning.plan);
    ASSERT NOT EXISTS (SELECT FROM execution.attempt);
    ASSERT NOT EXISTS (SELECT FROM execution.lease);
    BEGIN
        INSERT INTO execution.trial (target_id, run_id, job_id, ordinal, id, data)
        SELECT access.target_id(), '00000000-0000-0000-0000-000000000021',
            '00000000-0000-0000-0000-000000000031', 2, id, jsonb_build_object('id', id, 'ordinal', 2)
        FROM (SELECT uuidv7() AS id) candidate;
        RAISE EXCEPTION 'Linked a trial to another Target';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
END
$$;
ROLLBACK;

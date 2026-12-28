-- Preserve a running job across the switch from full history to checkpoints.
BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000004';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000014';

DO $$
DECLARE
    target uuid := access.target_id();
    plan uuid := uuidv7();
    run uuid := '00000000-0000-0000-0000-000000000024';
    job uuid := uuidv7();
    frozen jsonb;
    body jsonb;
    job_data jsonb := jsonb_build_object('id', job, 'assignment_key', 'one', 'status', 'running');
BEGIN
    SELECT jsonb_build_object(
        'target_id', target, 'revision', 1, 'digest', 'legacy', 'definition', definition,
        'assignments', '[{"key":"one","case":"example","trials":1,"min_pass":1}]'::jsonb,
        'obligations', '[]'::jsonb
    ) INTO frozen FROM specification.revision;
    INSERT INTO planning.plan (id, target_id, revision, digest, data)
    VALUES (plan, target, 1, 'legacy', frozen);

    body := jsonb_build_object(
        'id', run, 'target_id', target, 'status', 'running', 'revision', 1, 'parent_run_id', NULL,
        'jobs', jsonb_build_array(job_data), 'plan', frozen,
        'assessment', '{"cells":[{"score":1},{"k":"second"}],"checks":[true,false]}'::jsonb
    );
    INSERT INTO execution.run (id, target_id, plan_id, actor_id, revision, status, data, summary)
    VALUES (run, target, plan, access.actor_id(), 1, 'running', body, body - 'plan');
    INSERT INTO execution.job (id, target_id, run_id, plan_id, assignment_key, status, data)
    VALUES (job, target, run, plan, 'one', 'running', job_data);
    UPDATE execution.run SET revision = 2, data = data || '{"revision":2}', summary = summary || '{"revision":2}';
END
$$;
COMMIT;

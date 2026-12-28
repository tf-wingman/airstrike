-- A service connection may inspect history only through its current membership.
BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000004';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000014';

DO $$
DECLARE
    sample_run uuid := '00000000-0000-0000-0000-000000000024';
    body jsonb;
    expected jsonb[];
    entry record;
BEGIN
    ASSERT NOT has_table_privilege('execution.run_revision', 'INSERT, UPDATE, DELETE');
    ASSERT NOT has_table_privilege('execution.run_revision_record', 'INSERT, UPDATE, DELETE, TRUNCATE');
    ASSERT NOT has_function_privilege('execution.array_delta(jsonb,jsonb)', 'EXECUTE');
    ASSERT NOT has_function_privilege('execution.record_revision()', 'EXECUTE');

    -- The upgrade leaves both old rows intact and accepts the next revision.
    SELECT data INTO STRICT body FROM execution.run WHERE id = sample_run;
    ASSERT (SELECT count(*) = 2 AND bool_and(NOT is_delta) FROM execution.run_revision_record);
    expected := ARRAY[(body - 'plan') || '{"revision":1}', body - 'plan'];
    FOR step IN 3..39 LOOP
        body := body || jsonb_build_object('revision', step);
        CASE step
            WHEN 3 THEN body := jsonb_set(body, '{assessment,cells,0,score}', '1.00');
            WHEN 4 THEN body := jsonb_set(body, '{assessment,checks}', '[false,true]');
            WHEN 5 THEN body := jsonb_set(body, '{assessment,checks,0}', 'null') || '{"extra":"keep"}';
            WHEN 6 THEN body := jsonb_set(body - 'extra', '{assessment,extra}', '{"key":null}');
            WHEN 7 THEN body := body #- '{assessment,extra}';
            -- A change to every array element is smaller as a full snapshot.
            WHEN 8 THEN
                body := jsonb_set(body, '{jobs,0,observations}', '[8,null]');
                body := jsonb_set(body, '{assessment,cells}', '[{"score":2},{"k":8}]');
                body := jsonb_set(body, '{assessment,checks}', '[true,false]');
            WHEN 34 THEN body := jsonb_set(body, '{assessment,checks}', '[]');
            WHEN 35 THEN body := body - 'assessment';
            WHEN 36 THEN body := body || '{"assessment":{"checks":null,"cells":[]}}';
            WHEN 37 THEN body := body || '{"assessment":{"checks":[],"cells":[]}}';
            WHEN 38 THEN body := body || '{"metadata":{"unknown":true}}';
            WHEN 39 THEN body := body || '{"status":"finished"}';
            ELSE
                body := jsonb_set(body, '{jobs,0,observations}', jsonb_build_array(step, NULL));
                body := jsonb_set(body, '{assessment,cells,1,k}', to_jsonb(step));
        END CASE;
        UPDATE execution.run SET revision = step, data = body, summary = body - 'plan',
            status = body ->> 'status' WHERE id = sample_run;
        expected := array_append(expected, body - 'plan');
    END LOOP;

    ASSERT (SELECT array_agg(revision ORDER BY revision) FROM execution.run_revision_record
        WHERE NOT is_delta) = ARRAY[1, 2, 8, 17, 33, 34, 35, 36, 37, 39];
    ASSERT (SELECT snapshot #> '{assessment,cells,0}' FROM execution.run_revision_record
        WHERE revision = 3) IS NOT NULL;
    ASSERT (SELECT count(*) FROM execution.run_revision) = cardinality(expected);
    FOR entry IN SELECT * FROM execution.run_revision ORDER BY revision LOOP
        ASSERT entry.run_id = sample_run AND entry.actor_id = access.actor_id() AND entry.target_id = access.target_id();
        ASSERT entry.snapshot::text = expected[entry.revision]::text, format('Bad revision %s', entry.revision);
    END LOOP;
    ASSERT execution.revision_snapshot(access.target_id(), sample_run, 40) IS NULL;
END
$$;

-- A viewer can replay. Revoking the role cuts off the view, physical rows and helper.
SELECT access.change_membership('00000000-0000-0000-0000-000000000003', 'viewer');
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000003';
DO $$
BEGIN
    ASSERT (SELECT snapshot #>> '{jobs,0,observations,0}' FROM execution.run_revision WHERE revision = 32) = '32';
END
$$;

SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000004';
SELECT access.change_membership('00000000-0000-0000-0000-000000000003', NULL);
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000003';
DO $$
BEGIN
    ASSERT NOT EXISTS (SELECT FROM execution.run_revision);
    ASSERT NOT EXISTS (SELECT FROM execution.run_revision_record);
    ASSERT execution.revision_snapshot(access.target_id(), '00000000-0000-0000-0000-000000000024', 32) IS NULL;
END
$$;

SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
DO $$
BEGIN
    ASSERT NOT EXISTS (SELECT FROM execution.run_revision WHERE run_id = '00000000-0000-0000-0000-000000000024');
    ASSERT execution.revision_snapshot('00000000-0000-0000-0000-000000000014',
        '00000000-0000-0000-0000-000000000024', 32) IS NULL;
END
$$;
ROLLBACK;

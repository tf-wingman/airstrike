BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';

DO $$
DECLARE
    owner_id uuid := access.actor_id();
    member_id uuid := '00000000-0000-0000-0000-000000000002';
    target uuid := access.target_id();
    sample_run uuid := uuidv7();
    job uuid := uuidv7();
    trial uuid := uuidv7();
    attempt uuid := uuidv7();
    accepted planning.plan%ROWTYPE;
    job_data jsonb := jsonb_build_object('id', job, 'assignment_key', 'one', 'status', 'finished');
    grade jsonb := jsonb_build_object('key', 'tone', 'assignment_key', 'one', 'trial_id', trial,
        'attempt_id', attempt, 'provisional', true, 'verdict', 'pass');
    body jsonb;
    initial uuid;
    correction uuid;
    variant record;
BEGIN
    ASSERT NOT has_table_privilege('evidence.judge_reference', 'UPDATE, DELETE, TRUNCATE');
    ASSERT NOT has_column_privilege('evidence.judge_reference', 'created_at', 'INSERT');
    ASSERT NOT has_column_privilege('evidence.judge_reference', 'id', 'INSERT');

    SELECT * INTO STRICT accepted FROM planning.plan WHERE digest = 'plan';
    body := jsonb_build_object(
        'id', sample_run, 'target_id', target, 'status', 'running', 'revision', 1, 'parent_run_id', NULL,
        'jobs', jsonb_build_array(job_data), 'plan', accepted.data,
        'assessment', jsonb_build_object('digest', 'accepted', 'checks', jsonb_build_array(
            grade,
            grade || '{"key":"language","verdict":"fail"}',
            grade || '{"key":"meaning","verdict":"inconclusive"}',
            grade || '{"key":"deterministic","provisional":false}',
            grade || '{"key":"blocked","verdict":"blocked"}',
            grade || '{"key":"different","assignment_key":"other"}',
            grade || '{"key":"missing","attempt_id":null}'
        ))
    );
    INSERT INTO execution.run (id, target_id, plan_id, actor_id, revision, status, data, summary)
    VALUES (sample_run, target, accepted.id, owner_id, 1, 'running', body, body - 'plan');
    INSERT INTO execution.job (id, target_id, run_id, plan_id, assignment_key, status, data)
    VALUES (job, target, sample_run, accepted.id, 'one', 'finished', job_data);
    INSERT INTO execution.trial (id, target_id, run_id, job_id, ordinal, data)
    VALUES (trial, target, sample_run, job, 1, jsonb_build_object('id', trial, 'ordinal', 1));
    INSERT INTO execution.attempt (id, target_id, run_id, job_id, trial_id, ordinal, status, data)
    VALUES (attempt, target, sample_run, job, trial, 1, 'finished',
        jsonb_build_object('id', attempt, 'ordinal', 1, 'status', 'finished'));

    BEGIN
        INSERT INTO evidence.judge_reference
            (target_id, run_id, assessment_digest, check_key, trial_id, attempt_id, verdict, reason, reviewer_id)
        VALUES (target, sample_run, 'accepted', 'tone', trial, attempt, 'pass', 'Agree', owner_id);
        RAISE EXCEPTION 'Reviewed a live run';
    EXCEPTION WHEN check_violation THEN NULL;
    END;

    body := body || '{"status":"finished","revision":2}';
    UPDATE execution.run SET revision = 2, status = 'finished', data = body, summary = body - 'plan'
        WHERE id = sample_run;
    INSERT INTO evidence.judge_reference
        (target_id, run_id, assessment_digest, check_key, trial_id, attempt_id, verdict, reason, reviewer_id)
    VALUES (target, sample_run, 'accepted', 'tone', trial, attempt, 'fail', 'Overly formal', owner_id)
    RETURNING id INTO initial;

    PERFORM set_config('airstrike.actor_id', member_id::text, true);
    ASSERT (SELECT reason FROM evidence.judge_reference WHERE id = initial) = 'Overly formal';
    BEGIN
        INSERT INTO evidence.judge_reference (target_id, run_id, assessment_digest, check_key,
            trial_id, attempt_id, verdict, reason, reviewer_id, previous_id)
        VALUES (target, sample_run, 'accepted', 'tone', trial, attempt, 'pass', 'Correction', member_id, initial);
        RAISE EXCEPTION 'Viewer supplied a correction';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;
    PERFORM set_config('airstrike.actor_id', owner_id::text, true);
    PERFORM access.change_membership(member_id, 'operator');
    PERFORM set_config('airstrike.actor_id', member_id::text, true);
    INSERT INTO evidence.judge_reference (target_id, run_id, assessment_digest, check_key,
        trial_id, attempt_id, verdict, reason, reviewer_id, previous_id)
    VALUES (target, sample_run, 'accepted', 'tone', trial, attempt, 'inconclusive', 'Missing context',
        member_id, initial)
    RETURNING id INTO correction;
    PERFORM set_config('airstrike.actor_id', owner_id::text, true);

    -- Exercise chain uniqueness, grade binding, reason bounds and caller identity.
    FOR variant IN SELECT * FROM (VALUES
        ('23505', '{"previous_id":null}'::jsonb),
        ('23505', jsonb_build_object('previous_id', initial)),
        ('23514', jsonb_build_object('previous_id', uuidv7())),
        ('23514', '{"check_key":"language"}'),
        ('23514', '{"check_key":"deterministic","previous_id":null}'),
        ('23514', '{"check_key":"blocked","previous_id":null}'),
        ('23514', '{"check_key":"different","previous_id":null}'),
        ('23514', '{"check_key":"missing","previous_id":null}'),
        ('23514', '{"assessment_digest":"stale","previous_id":null}'),
        ('23514', jsonb_build_object('trial_id', uuidv7(), 'previous_id', NULL)),
        ('23514', jsonb_build_object('attempt_id', uuidv7(), 'previous_id', NULL)),
        ('23514', '{"verdict":"error"}'),
        ('23514', '{"reason":""}'),
        ('23514', '{"reason":" leading"}'),
        ('23514', jsonb_build_object('reason', U&'trailing\2003')),
        ('23514', jsonb_build_object('reason', repeat(U&'\00E9', 513))),
        ('42501', jsonb_build_object('reviewer_id', member_id)),
        ('42501', jsonb_build_object('target_id', '00000000-0000-0000-0000-000000000012'))
    ) AS examples(code, change) LOOP
        BEGIN
            INSERT INTO evidence.judge_reference (target_id, run_id, assessment_digest, check_key,
                trial_id, attempt_id, verdict, reason, reviewer_id, previous_id)
            SELECT p.target_id, p.run_id, p.assessment_digest, p.check_key, p.trial_id, p.attempt_id,
                p.verdict, p.reason, p.reviewer_id, p.previous_id
            FROM jsonb_populate_record(NULL::evidence.judge_reference, jsonb_build_object(
                'target_id', target, 'run_id', sample_run, 'assessment_digest', 'accepted', 'check_key', 'tone',
                'trial_id', trial, 'attempt_id', attempt, 'verdict', 'pass', 'reason', 'Agreed',
                'reviewer_id', owner_id, 'previous_id', correction
            ) || variant.change) p;
            RAISE EXCEPTION 'Accepted invalid reference %', variant.change;
        EXCEPTION WHEN check_violation OR unique_violation OR insufficient_privilege THEN
            ASSERT SQLSTATE = variant.code, format('Unexpected error for %s', variant.change);
        END;
    END LOOP;

    INSERT INTO evidence.judge_reference
        (target_id, run_id, assessment_digest, check_key, trial_id, attempt_id, verdict, reason, reviewer_id)
    VALUES (target, sample_run, 'accepted', 'language', trial, attempt, 'pass', repeat(U&'\00E9', 512), owner_id),
        (target, sample_run, 'accepted', 'meaning', trial, attempt, 'fail', 'Translation changed', owner_id);
    ASSERT (SELECT data FROM execution.run WHERE id = sample_run) = body;

    PERFORM access.change_membership(member_id, 'viewer');
    INSERT INTO specification.revision (target_id, actor_id, revision, reason, definition, digest)
    SELECT target_id, actor_id, 2, 'Archive', definition, digest FROM specification.revision WHERE revision = 1;
    UPDATE access.target SET revision = 2, deleted_at = now();
    SET CONSTRAINTS ALL IMMEDIATE;
    BEGIN
        INSERT INTO evidence.judge_reference (target_id, run_id, assessment_digest, check_key,
            trial_id, attempt_id, verdict, reason, reviewer_id, previous_id)
        VALUES (target, sample_run, 'accepted', 'tone', trial, attempt, 'pass', 'Late review', owner_id, correction);
        RAISE EXCEPTION 'Reviewed an archived Target';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;
    PERFORM set_config('airstrike.actor_id', member_id::text, true);
    ASSERT (SELECT count(*) FROM evidence.judge_reference) = 4;
    PERFORM set_config('airstrike.target_id', '00000000-0000-0000-0000-000000000012', true);
    ASSERT NOT EXISTS (SELECT FROM evidence.judge_reference);
END
$$;
ROLLBACK;

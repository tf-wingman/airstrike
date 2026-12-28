BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
SELECT access.change_membership('00000000-0000-0000-0000-000000000002', 'owner');
SELECT access.change_membership('00000000-0000-0000-0000-000000000003', 'operator');

DO $$
DECLARE
    target uuid := access.target_id();
    actor uuid := access.actor_id();
    prompt uuid := uuidv7();
    first_run uuid := uuidv7();
    plan uuid;
    body jsonb;
    frozen jsonb;
BEGIN
    INSERT INTO agent.message (id, target_id, actor_id, agent_key, role, content, status, data)
    VALUES (prompt, target, actor, 'coordinator', 'user', '/iterate', 'running',
        jsonb_build_object('id', prompt, 'target_id', target, 'actor', actor, 'agent', 'coordinator',
            'role', 'user', 'content', '/iterate', 'status', 'running', 'reply_to', NULL));

    SELECT jsonb_build_object(
        'target_id', target, 'revision', revision, 'digest', 'before', 'definition', definition,
        'assignments', '[]'::jsonb, 'obligations', '[]'::jsonb, 'scope', '{"campaign":"smoke"}'::jsonb
    ) INTO frozen FROM specification.revision WHERE revision = 1;
    INSERT INTO planning.plan (target_id, revision, digest, data)
    VALUES (target, 1, 'before', frozen) RETURNING id INTO plan;
    body := jsonb_build_object('id', first_run, 'target_id', target, 'status', 'running', 'revision', 1,
                               'parent_run_id', NULL, 'jobs', '[]'::jsonb, 'plan', frozen);
    INSERT INTO execution.run (id, target_id, plan_id, actor_id, revision, status, data, summary)
    VALUES (first_run, target, plan, actor, 1, 'running', body, body - 'plan');

    INSERT INTO agent.iteration (target_id, message_id, run_id, target_revision, grant_digest)
    VALUES (target, prompt, first_run, 1, 'grants');
    ASSERT (SELECT phase = 'waiting' AND actor_id = actor AND actor_role = 'owner' FROM agent.iteration);
    ASSERT NOT has_column_privilege('agent.iteration', 'actor_role', 'UPDATE');
    ASSERT NOT has_column_privilege('agent.iteration', 'grant_digest', 'UPDATE');
    BEGIN
        UPDATE agent.iteration SET phase = 'reviewing';
        RAISE EXCEPTION 'Reviewed an unfinished run';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    body := body || '{"revision":2,"status":"finished"}'::jsonb;
    UPDATE execution.run SET revision = 2, status = 'finished', data = body, summary = body - 'plan'
    WHERE id = first_run;
END
$$;

SAVEPOINT role_changed;
SELECT access.change_membership(access.actor_id(), 'operator');
DO $$
BEGIN
    BEGIN
        UPDATE agent.iteration SET phase = 'reviewing';
        RAISE EXCEPTION 'Reviewed with a changed role';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;
END
$$;
ROLLBACK TO role_changed;

SAVEPOINT interrupted;
UPDATE agent.message SET status = 'interrupted', data = data || '{"status":"interrupted"}'::jsonb;
DO $$
BEGIN
    BEGIN
        UPDATE agent.iteration SET phase = 'reviewing';
        RAISE EXCEPTION 'Reviewed after interruption';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
END
$$;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000002';
UPDATE agent.iteration SET phase = 'canceled';
DO $$ BEGIN ASSERT (SELECT phase = 'canceled' FROM agent.iteration); END $$;
ROLLBACK TO interrupted;

SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000003';
DO $$ BEGIN ASSERT NOT EXISTS (SELECT FROM agent.iteration); END $$;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000002';
DO $$
BEGIN
    BEGIN
        UPDATE agent.iteration SET phase = 'reviewing';
        RAISE EXCEPTION 'A different owner claimed the review';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;
END
$$;

SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
UPDATE agent.iteration SET phase = 'reviewing' WHERE phase = 'waiting' AND grant_digest = 'grants';
INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
SELECT target_id, 2, actor_id, 'Review', 'after', definition FROM specification.revision WHERE revision = 1;
UPDATE access.target SET revision = 2;

DO $$
DECLARE
    parent uuid;
    child uuid;
    plan uuid;
    frozen jsonb;
    body jsonb;
    campaign text;
BEGIN
    SELECT run_id INTO parent FROM agent.iteration;
    FOREACH campaign IN ARRAY ARRAY['wider', 'smoke'] LOOP
        child := uuidv7();
        SELECT jsonb_build_object(
            'target_id', target_id, 'revision', 2, 'digest', campaign, 'definition', definition,
            'assignments', '[]'::jsonb, 'obligations', '[]'::jsonb, 'scope', jsonb_build_object('campaign', campaign)
        ) INTO frozen FROM specification.revision WHERE revision = 2;
        INSERT INTO planning.plan (target_id, revision, digest, data)
        VALUES (access.target_id(), 2, campaign, frozen) RETURNING id INTO plan;
        body := jsonb_build_object('id', child, 'target_id', access.target_id(), 'status', 'queued',
                                   'revision', 1, 'parent_run_id', parent, 'jobs', '[]'::jsonb, 'plan', frozen);
        INSERT INTO execution.run (id, target_id, plan_id, parent_run_id, actor_id, revision, status, data, summary)
        VALUES (child, access.target_id(), plan, parent, access.actor_id(), 1, 'queued', body, body - 'plan');
        BEGIN
            UPDATE agent.iteration SET phase = 'consumed', child_run_id = child;
            ASSERT campaign = 'smoke';
        EXCEPTION WHEN check_violation THEN
            ASSERT campaign = 'wider';
        END;
    END LOOP;
    ASSERT (SELECT phase = 'consumed' AND child_run_id = child FROM agent.iteration);
    BEGIN
        UPDATE agent.iteration SET phase = 'waiting', child_run_id = NULL;
        RAISE EXCEPTION 'Reopened a consumed iteration';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
END
$$;
SET CONSTRAINTS ALL IMMEDIATE;
ROLLBACK;

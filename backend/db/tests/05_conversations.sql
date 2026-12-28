BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
DO $$
DECLARE
    target uuid := access.target_id();
    actor uuid := access.actor_id();
    prompt uuid := uuidv7();
    answer uuid := uuidv7();
    body jsonb;
    receipt jsonb;
BEGIN
    receipt := jsonb_build_object('target_id', target, 'provider', 'codex', 'connection', 'one', 'id', 'two');
    INSERT INTO agent.thread (target_id, agent_key, binding_key, binding) VALUES (target, 'coordinator', 'one', receipt);
    BEGIN
        INSERT INTO agent.thread (target_id, agent_key, binding_key, binding)
        VALUES (target, 'judge', 'two', receipt);
        RAISE EXCEPTION 'Reused a native thread for another Agent';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
    BEGIN
        INSERT INTO agent.thread (target_id, agent_key, binding_key, binding)
        VALUES (target, 'judge', 'two', receipt || '{"secret":"unwanted"}'::jsonb);
        RAISE EXCEPTION 'Stored arbitrary provider data';
    EXCEPTION WHEN check_violation THEN NULL;
    END;

    body := jsonb_build_object(
        'id', prompt, 'target_id', target, 'actor', actor, 'agent', 'coordinator',
        'role', 'user', 'content', 'Ask', 'status', 'running', 'reply_to', NULL
    );
    INSERT INTO agent.message (id, target_id, actor_id, agent_key, role, content, status, data)
    VALUES (prompt, target, actor, 'coordinator', 'user', 'Ask', 'running', body);
    BEGIN
        INSERT INTO agent.message (id, target_id, actor_id, agent_key, role, content, status, data)
        VALUES (answer, target, actor, 'coordinator', 'user', 'Ask', 'running', body || jsonb_build_object('id', answer));
        RAISE EXCEPTION 'Accepted a parallel turn on the same Agent';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
    UPDATE agent.message SET status = 'completed', data = data || '{"status":"completed"}'::jsonb;
    BEGIN
        UPDATE agent.message SET status = 'running', data = body;
        RAISE EXCEPTION 'Restarted a completed turn';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    body := body || jsonb_build_object(
        'id', answer, 'role', 'assistant', 'status', 'completed', 'content', 'Answer', 'reply_to', prompt
    );
    INSERT INTO agent.message (id, target_id, actor_id, agent_key, role, content, status, reply_to, data)
    VALUES (answer, target, actor, 'coordinator', 'assistant', 'Answer', 'completed', prompt, body);
END
$$;

SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000002';
DO $$
BEGIN
    ASSERT NOT EXISTS (SELECT FROM agent.thread);
    ASSERT (SELECT array_agg(content ORDER BY sequence) FROM agent.message) = ARRAY['Ask', 'Answer'];
END
$$;
ROLLBACK;

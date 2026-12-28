BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';

DO $$
DECLARE
    base jsonb;
    edited jsonb;
    bad jsonb;
BEGIN
    SELECT definition || '{
        "programs":[
            {"key":"derived","kind":"parser","parent":"custom","content":"{}","active":true},
            {"key":"custom","kind":"parser","parent":"result_parser","content":"{}","active":true},
            {"key":"short","kind":"renderer","parent":"report_renderer","content":"{}","active":true}
        ]
    }'::jsonb INTO base FROM specification.revision;
    INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
    VALUES (access.target_id(), 2, access.actor_id(), 'Clone', 'base', base);
    UPDATE access.target SET revision = 2;
    ASSERT (SELECT count(*) FROM program.definition WHERE active AND extension_role_id = 2) = 2;
    ASSERT (SELECT origin_template ->> 'format' = 'preserve' FROM program.definition WHERE key = 'custom');

    edited := jsonb_set(base, '{programs,1,content}', to_jsonb('{"format":"json"}'::text));
    INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
    VALUES (access.target_id(), 3, access.actor_id(), 'Edit', 'edit', edited);
    UPDATE access.target SET revision = 3;
    ASSERT (SELECT origin_template = '{}'::jsonb AND origin_revision = 2
        FROM program.definition WHERE revision = 3 AND key = 'derived');

    BEGIN
        bad := jsonb_set(edited, '{programs,1,key}', '"test_executor"');
        INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
        VALUES (access.target_id(), 4, access.actor_id(), 'Core', 'bad', bad);
        RAISE EXCEPTION 'Replaced a core role';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        bad := jsonb_set(edited, '{programs,0,parent}', '"result_parser"');
        INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
        VALUES (access.target_id(), 4, access.actor_id(), 'Rewrite', 'bad', bad);
        RAISE EXCEPTION 'Rewrote clone ancestry';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        bad := jsonb_set(edited, '{programs,3}', (edited #> '{programs,2}') || '{"key":"parallel"}'::jsonb);
        INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
        VALUES (access.target_id(), 4, access.actor_id(), 'Activate', 'bad', bad);
        RAISE EXCEPTION 'Bound two active renderers';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
    BEGIN
        bad := jsonb_set(edited, '{programs}', '[
            {"key":"one","kind":"parser","parent":"two","content":"{}","active":false},
            {"key":"two","kind":"parser","parent":"one","content":"{}","active":false}
        ]'::jsonb);
        INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
        VALUES (access.target_id(), 4, access.actor_id(), 'Cycle', 'bad', bad);
        RAISE EXCEPTION 'Bound cyclic clones';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
END
$$;
SET CONSTRAINTS ALL IMMEDIATE;
ROLLBACK;

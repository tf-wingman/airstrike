BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';

INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
SELECT target_id, 2, actor_id, 'Agent', 'new', definition || '{
    "agents":[{"key":"lead","role":"coordinator","provider":"codex","model":"local","effort":"high","disabled":false}]
}'::jsonb FROM specification.revision WHERE revision = 1;
UPDATE access.target SET revision = 2;

DO $$
BEGIN
    ASSERT NOT EXISTS (SELECT FROM catalog.program_role WHERE ownership = 'core' AND template IS NOT NULL);
    ASSERT (SELECT count(*) FROM catalog.program_role WHERE extension_role_id IS NOT NULL) = 4;
    ASSERT (SELECT d.key = 'lead' AND r.code = 'coordinator' AND d.effort = 'high'
        FROM agent.definition d JOIN catalog.program_role r ON r.id = d.role_id);
    BEGIN
        UPDATE catalog.program_role SET template = '{}'::jsonb WHERE code = 'result_parser';
        RAISE EXCEPTION 'Edited a shipped Program';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;
    BEGIN
        INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
        SELECT target_id, 3, actor_id, 'Invalid role', 'bad', jsonb_set(definition, '{agents,0,role}', '"test_executor"')
        FROM specification.revision WHERE revision = 2;
        RAISE EXCEPTION 'Used a core Program as an Agent';
    EXCEPTION WHEN not_null_violation THEN NULL;
    END;
END
$$;
ROLLBACK;

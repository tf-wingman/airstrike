BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000004';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000014';
DO $$
BEGIN
    ASSERT (SELECT name = 'Legacy' FROM access.target_revision);
    ASSERT (SELECT binding = 'main' AND parallelism = 2 FROM inventory.host);
    ASSERT (SELECT capacity = 4 AND unit = 'cores' FROM inventory.resource);
    ASSERT (SELECT resource_key = 'cpu' AND host_key = 'local' FROM inventory.resource_in_host);
    ASSERT NOT has_table_privilege('inventory.host', 'INSERT');
    ASSERT NOT has_function_privilege('inventory.project(specification.revision)', 'EXECUTE');
    BEGIN
        INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
        SELECT target_id, 2, actor_id, 'Break', digest, definition || '{"hosts":[]}'::jsonb
        FROM specification.revision;
        RAISE EXCEPTION 'Accepted a nonexistent host';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
END
$$;
SELECT access.change_membership('00000000-0000-0000-0000-000000000002', 'operator');
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000002';
DO $$
BEGIN
    BEGIN
        INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
        SELECT target_id, 2, access.actor_id(), 'Remove', 'remove', definition || '{"resources":[]}'::jsonb
        FROM specification.revision;
        RAISE EXCEPTION 'Operator removed a resource';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;
    INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
    SELECT target_id, 2, access.actor_id(), 'Retain', digest, definition FROM specification.revision;
    UPDATE access.target SET revision = 2;
    ASSERT (SELECT count(*) FROM inventory.host) = 2;
END
$$;
SET CONSTRAINTS ALL IMMEDIATE;
ROLLBACK;

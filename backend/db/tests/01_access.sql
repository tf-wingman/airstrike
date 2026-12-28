-- All fixtures live in a disposable private cluster.
DO $$
BEGIN
    ASSERT current_user = 'airstrike_service';
    ASSERT NOT has_table_privilege('access.target', 'INSERT');
    ASSERT NOT has_table_privilege('access.principal_in_target', 'UPDATE');
    ASSERT NOT has_table_privilege('catalog.extension_role', 'INSERT');
    ASSERT NOT has_function_privilege('access.protect(regclass)', 'EXECUTE');
    ASSERT NOT EXISTS (SELECT FROM pg_roles WHERE rolname = current_user AND (rolsuper OR rolbypassrls));
END
$$;

BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SELECT access.bootstrap_principal(access.actor_id(), 'Ada');
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000002';
SELECT access.bootstrap_principal(access.actor_id(), 'Ben');
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000003';
SELECT access.bootstrap_principal(access.actor_id(), 'Cleo');
COMMIT;

BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
SELECT access.create_target(access.target_id(), 'Alpha', '', '{}');
INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
VALUES (access.target_id(), 1, access.actor_id(), 'Create', 'alpha',
    '{"hosts":[],"resources":[],"dimensions":[],"exclusions":[],"actions":[],"behaviors":[],
      "cases":[],"campaigns":[],"agents":[],"programs":[]}');


UPDATE access.target SET revision = 1 WHERE id = access.target_id();
INSERT INTO enrollment.dedication (target_id, host_key, identity) VALUES (access.target_id(), 'host', 'dedicated');


SELECT access.change_membership('00000000-0000-0000-0000-000000000002', 'viewer');
DO $$
BEGIN
    ASSERT (SELECT count(*) FROM access.principal) = 2;
    BEGIN
        PERFORM access.change_membership(access.actor_id(), 'viewer');
        RAISE EXCEPTION 'Removed the last owner';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        UPDATE specification.revision SET digest = 'changed';
        RAISE EXCEPTION 'Modified immutable history';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;
END
$$;
COMMIT;

-- Ben owns a second Target, with the same logical Host name.
BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000002';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000012';
SELECT access.create_target(access.target_id(), 'Beta', '', '{}');
INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
VALUES (access.target_id(), 1, access.actor_id(), 'Create', 'beta',
    '{"hosts":[],"resources":[],"dimensions":[],"exclusions":[],"actions":[],"behaviors":[],
      "cases":[],"campaigns":[],"agents":[],"programs":[]}');


UPDATE access.target SET revision = 1;
DO $$
BEGIN
    ASSERT (SELECT count(*) FROM access.target) = 1;
    ASSERT (SELECT count(*) FROM specification.revision) = 1;
    ASSERT NOT EXISTS (SELECT FROM enrollment.dedication);
    BEGIN
        INSERT INTO enrollment.dedication (target_id, host_key, identity) VALUES (access.target_id(), 'alias', 'dedicated');
        RAISE EXCEPTION 'Duplicated an enrolled host via alias';
    EXCEPTION WHEN unique_violation THEN NULL;
    END;
END
$$;
COMMIT;

-- Transaction-local context vanishes both on commit and on rollback.
DO $$
BEGIN
    ASSERT access.actor_id() IS NULL AND access.target_id() IS NULL;
    ASSERT NOT EXISTS (SELECT FROM access.target);
    ASSERT NOT EXISTS (SELECT FROM specification.revision);
END
$$;

BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000002';
DO $$
BEGIN
    ASSERT (SELECT count(*) FROM access.target) = 2;
    ASSERT NOT EXISTS (SELECT FROM specification.revision);
END
$$;
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
DO $$
BEGIN
    ASSERT (SELECT count(*) FROM specification.revision) = 1;
    BEGIN
        PERFORM access.change_membership(access.actor_id(), 'owner');
        RAISE EXCEPTION 'Viewer escalated privileges';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;
    BEGIN
        INSERT INTO enrollment.dedication (target_id, host_key, identity) VALUES (access.target_id(), 'host', 'other');
        RAISE EXCEPTION 'Viewer created an enrollment';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;
END
$$;
ROLLBACK;

BEGIN;
DO $$ BEGIN ASSERT access.actor_id() IS NULL AND access.target_id() IS NULL; END $$;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000003';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
DO $$
BEGIN
    ASSERT NOT EXISTS (SELECT FROM access.target);
    ASSERT NOT EXISTS (SELECT FROM access.principal_in_target);
    ASSERT NOT EXISTS (SELECT FROM specification.revision);
    ASSERT NOT EXISTS (SELECT FROM enrollment.dedication);
END
$$;
ROLLBACK;

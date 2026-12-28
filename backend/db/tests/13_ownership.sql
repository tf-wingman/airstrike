BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
SELECT access.change_membership('00000000-0000-0000-0000-000000000002', 'owner');
COMMIT;

BEGIN ISOLATION LEVEL REPEATABLE READ;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000002';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
DO $$ BEGIN ASSERT (SELECT count(*) FROM access.principal_in_target WHERE role = 'owner') = 2; END $$;

-- A second connection inherits the disposable database and role from check.sh.
\! psql -Xqw -v ON_ERROR_STOP=1 -f tests/concurrent/demote.sql

DO $$
BEGIN
    BEGIN
        PERFORM access.change_membership(access.actor_id(), 'operator');
        RAISE EXCEPTION 'A stale snapshot let both owners step down';
    EXCEPTION WHEN serialization_failure OR check_violation THEN NULL;
    END;
END
$$;
ROLLBACK;

BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000002';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
DO $$
BEGIN
    ASSERT (SELECT count(*) FROM access.principal_in_target WHERE role = 'owner') = 1;
    ASSERT access.membership(access.target_id()) = 'owner';
END
$$;
SELECT access.change_membership('00000000-0000-0000-0000-000000000001', 'owner');
SELECT access.change_membership(access.actor_id(), 'viewer');
COMMIT;

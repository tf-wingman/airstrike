BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';

INSERT INTO specification.revision (target_id, actor_id, revision, reason, definition, digest)
SELECT target_id, actor_id, 2, 'Archive', definition, digest FROM specification.revision WHERE revision = 1;
UPDATE access.target SET name = 'Archived', revision = 2, source = 'new', deleted_at = now();
INSERT INTO audit.event (target_id, actor_id, kind, data)
VALUES (access.target_id(), access.actor_id(), 'target.archived', '{}');


DO $$
BEGIN
    ASSERT (SELECT count(*) FROM specification.revision) = 2;
    ASSERT (SELECT name = 'Alpha' AND archived_at IS NULL FROM access.target_revision WHERE revision = 1);
    ASSERT (SELECT name = 'Archived' AND archived_at IS NOT NULL FROM access.target_revision WHERE revision = 2);
    BEGIN
        INSERT INTO execution.lease (target_id, holder, generation, expires_at)
        VALUES (access.target_id(), uuidv7(), 1, now() + interval '1 minute');
        RAISE EXCEPTION 'Resumed dispatch on archived Target';
    EXCEPTION WHEN insufficient_privilege THEN NULL;
    END;
END
$$;

UPDATE access.target SET revision = 3, deleted_at = NULL;
INSERT INTO specification.revision (target_id, actor_id, revision, reason, definition, digest)
SELECT target_id, actor_id, 3, 'Restore', definition, digest FROM specification.revision WHERE revision = 2;
SET CONSTRAINTS ALL IMMEDIATE;
DO $$
BEGIN
    ASSERT (SELECT count(*) FROM access.target_revision) = 3;
    ASSERT (SELECT source = 'new' AND archived_at IS NULL FROM access.target_revision WHERE revision = 3);
END
$$;
ROLLBACK;

BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000004';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000014';
DO $$
BEGIN
    ASSERT (SELECT name = 'Legacy' AND source = 'source' FROM access.target_revision WHERE revision = 1);
END
$$;
ROLLBACK;

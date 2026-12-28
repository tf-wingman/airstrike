-- Metadata for each immutable definition, including source and archive changes

CREATE TABLE access.target_revision (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    name text NOT NULL,
    source text NOT NULL,
    details jsonb NOT NULL CHECK (jsonb_typeof(details) = 'object'),
    archived_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision)
        DEFERRABLE INITIALLY DEFERRED
);


-- Earlier schemas only retained the current metadata. Never infer previous names or sources.
INSERT INTO access.target_revision (target_id, revision, name, source, details, archived_at)
SELECT id, revision, name, source, details, deleted_at FROM access.target;
-- Drain the deferred revision FK before enabling policies on the populated table.
SET CONSTRAINTS ALL IMMEDIATE;

CREATE FUNCTION access.record_target() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    INSERT INTO access.target_revision (target_id, revision, name, source, details, archived_at)
    VALUES (NEW.id, NEW.revision, NEW.name, NEW.source, NEW.details, NEW.deleted_at);
    RETURN NULL;
END
$$;

CREATE TRIGGER record_target AFTER UPDATE ON access.target
    FOR EACH ROW EXECUTE FUNCTION access.record_target();

SELECT access.protect('access.target_revision');
CREATE POLICY archive_metadata ON access.target_revision FOR INSERT
    WITH CHECK (target_id = access.target_id() AND access.can_write(true));
REVOKE ALL ON FUNCTION access.record_target() FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT ON access.target_revision TO airstrike_service;
    END IF;
END
$$;

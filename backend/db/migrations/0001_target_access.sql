-- AirStrike requires PostgreSQL 18 for native UUIDv7. Install as the migration role.
-- Use one database per installation and create airstrike_service before installing.
REVOKE CREATE ON SCHEMA public FROM PUBLIC;

CREATE SCHEMA catalog;
CREATE SCHEMA access;
CREATE SCHEMA enrollment;
CREATE SCHEMA inventory;
CREATE SCHEMA specification;
CREATE SCHEMA program;
CREATE SCHEMA agent;
CREATE SCHEMA planning;
CREATE SCHEMA execution;
CREATE SCHEMA evidence;
CREATE SCHEMA recovery;
CREATE SCHEMA audit;



-- Release-owned vocabulary

-- Core Programs deliberately have no extension role.
CREATE TABLE catalog.extension_role (
    id smallint PRIMARY KEY,
    code text NOT NULL UNIQUE
);


INSERT INTO catalog.extension_role (id, code) VALUES
    (1, 'collector'),
    (2, 'parser'),
    (3, 'renderer'),
    (4, 'recovery');



-- Access and Target ownership

CREATE TABLE access.principal (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    display_name text NOT NULL CHECK (btrim(display_name) <> ''),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);


CREATE TABLE access.target (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    name text NOT NULL CHECK (btrim(name) <> ''),
    source text NOT NULL,
    details jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(details) = 'object'),
    revision integer NOT NULL DEFAULT 0 CHECK (revision >= 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz
);


CREATE TABLE access.principal_in_target (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    principal_id uuid NOT NULL REFERENCES access.principal ON DELETE RESTRICT,
    role text NOT NULL CHECK (role IN ('owner', 'operator', 'viewer')),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz,
    UNIQUE (target_id, principal_id)
);


CREATE INDEX principal_active_targets ON access.principal_in_target (principal_id, target_id)
    WHERE deleted_at IS NULL;

-- The service sets both values with transaction-local set_config after authentication.
-- PostgreSQL leaves empty strings behind after the first SET LOCAL on a pooled connection.
CREATE FUNCTION access.actor_id() RETURNS uuid
    LANGUAGE sql STABLE PARALLEL SAFE
    RETURN nullif(current_setting('airstrike.actor_id', true), '')::uuid;

CREATE FUNCTION access.target_id() RETURNS uuid
    LANGUAGE sql STABLE PARALLEL SAFE
    RETURN nullif(current_setting('airstrike.target_id', true), '')::uuid;

-- Only this membership lookup and the narrowly scoped enrollment functions below
-- run as the owner of the access tables. Do not force recursive policies on them.
CREATE FUNCTION access.membership(requested uuid) RETURNS text
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
    SELECT role FROM access.principal_in_target
    WHERE target_id = requested AND principal_id = access.actor_id() AND deleted_at IS NULL
      AND (access.target_id() IS NULL OR access.target_id() = requested)
$$;

CREATE FUNCTION access.can_write(allow_archived boolean DEFAULT false) RETURNS boolean
    LANGUAGE sql STABLE SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
    SELECT EXISTS (
        SELECT FROM access.target t
        WHERE t.id = access.target_id()
          AND access.membership(t.id) IN ('operator', 'owner')
          AND (t.deleted_at IS NULL OR (allow_archived AND access.membership(t.id) = 'owner'))
    )
$$;

CREATE FUNCTION access.bootstrap_principal(actor uuid, display_name text) RETURNS void
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF actor IS NULL OR actor IS DISTINCT FROM access.actor_id() OR access.target_id() IS NOT NULL THEN
        RAISE insufficient_privilege;
    END IF;
    INSERT INTO access.principal (id, display_name) VALUES (actor, $2)
    ON CONFLICT (id) DO UPDATE SET display_name = excluded.display_name
        WHERE access.principal.display_name IS DISTINCT FROM excluded.display_name;
END
$$;

CREATE FUNCTION access.create_target(requested uuid, name text, source text, details jsonb) RETURNS void
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF access.actor_id() IS NULL OR requested IS NULL OR requested IS DISTINCT FROM access.target_id() THEN
        RAISE insufficient_privilege;
    END IF;
    INSERT INTO access.target (id, name, source, details) VALUES (requested, $2, $3, $4);
    INSERT INTO access.principal_in_target (target_id, principal_id, role)
        VALUES (requested, access.actor_id(), 'owner');
END
$$;

CREATE FUNCTION access.change_membership(member uuid, new_role text) RETURNS void
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    requested uuid := access.target_id();
BEGIN
    -- The row lock also protects the last owner check when two owners revoke each other.
    PERFORM FROM access.target WHERE id = requested AND deleted_at IS NULL FOR UPDATE;
    IF NOT FOUND OR access.membership(requested) IS DISTINCT FROM 'owner' THEN
        RAISE insufficient_privilege;
    END IF;
    IF new_role IS NULL THEN
        UPDATE access.principal_in_target SET deleted_at = clock_timestamp()
        WHERE target_id = requested AND principal_id = member AND deleted_at IS NULL;
    ELSE
        INSERT INTO access.principal_in_target (target_id, principal_id, role)
            VALUES (requested, member, new_role)
        ON CONFLICT (target_id, principal_id) DO UPDATE SET role = excluded.role, deleted_at = NULL;
    END IF;
    IF NOT EXISTS (
        SELECT FROM access.principal_in_target
        WHERE target_id = requested AND role = 'owner' AND deleted_at IS NULL
    ) THEN
        RAISE check_violation USING MESSAGE = 'A Target requires an active owner';
    END IF;
END
$$;

CREATE FUNCTION access.touch() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    NEW.updated_at := clock_timestamp();
    RETURN NEW;
END
$$;

CREATE FUNCTION access.guard_target() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF NEW.revision <> OLD.revision + 1 THEN
        RAISE check_violation USING MESSAGE = 'Expected the next Target revision';
    END IF;
    IF (NEW.name, NEW.source, NEW.details, NEW.deleted_at)
        IS DISTINCT FROM (OLD.name, OLD.source, OLD.details, OLD.deleted_at)
        AND access.membership(NEW.id) IS DISTINCT FROM 'owner' THEN
        RAISE insufficient_privilege;
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER guard_target BEFORE UPDATE ON access.target
    FOR EACH ROW EXECUTE FUNCTION access.guard_target();

ALTER TABLE access.target ENABLE ROW LEVEL SECURITY;
ALTER TABLE access.principal ENABLE ROW LEVEL SECURITY;
ALTER TABLE access.principal_in_target ENABLE ROW LEVEL SECURITY;

CREATE POLICY list_targets ON access.target FOR SELECT
    USING (access.membership(id) IS NOT NULL);

CREATE POLICY advance_target ON access.target FOR UPDATE
    USING (id = access.target_id() AND access.can_write(true))
    WITH CHECK (id = access.target_id() AND access.can_write(true));

CREATE POLICY list_members ON access.principal_in_target FOR SELECT
    USING ((principal_id = access.actor_id() AND access.target_id() IS NULL AND deleted_at IS NULL)
        OR (target_id = access.target_id() AND access.membership(target_id) IS NOT NULL));

-- Include former members to identify the authors of historical revisions.
CREATE POLICY member_names ON access.principal FOR SELECT
    USING (id = access.actor_id() OR EXISTS (
        SELECT FROM access.principal_in_target m
        WHERE m.target_id = access.target_id() AND m.principal_id = access.principal.id
    ));



-- Enrollment

-- The server resolves aliases to a stable identity before enrollment.
-- Releasing a dedication preserves the historical claim and frees its identity.
CREATE TABLE enrollment.dedication (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    host_key text NOT NULL CHECK (btrim(host_key) <> ''),
    identity text NOT NULL CHECK (btrim(identity) <> ''),
    released_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);


CREATE UNIQUE INDEX dedicated_identity ON enrollment.dedication (identity) WHERE released_at IS NULL;
CREATE UNIQUE INDEX dedicated_host ON enrollment.dedication (target_id, host_key) WHERE released_at IS NULL;



-- Immutable definitions and typed inventory

CREATE TABLE specification.revision (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL CHECK (revision > 0),
    actor_id uuid NOT NULL,
    reason text NOT NULL,
    definition jsonb NOT NULL CHECK (
        jsonb_typeof(definition) = 'object' AND
        definition ?& ARRAY['hosts', 'resources', 'dimensions', 'exclusions', 'actions', 'behaviors',
                            'cases', 'campaigns', 'agents', 'programs']
    ),
    digest text NOT NULL CHECK (digest <> ''),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, id),
    UNIQUE (target_id, revision),
    FOREIGN KEY (target_id, actor_id) REFERENCES access.principal_in_target (target_id, principal_id)
        ON DELETE RESTRICT
);


-- The first revision and owner commit atomically with Target creation.
ALTER TABLE access.target ADD CONSTRAINT target_revision
    FOREIGN KEY (id, revision) REFERENCES specification.revision (target_id, revision)
    DEFERRABLE INITIALLY DEFERRED;

CREATE FUNCTION specification.check_head() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF NOT EXISTS (SELECT FROM access.target WHERE id = NEW.target_id AND revision >= NEW.revision) THEN
        RAISE check_violation USING MESSAGE = 'Unpublished definition revision';
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER check_head AFTER INSERT ON specification.revision
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION specification.check_head();

-- Migration-only helper. Every Target table also needs explicit service grants.
CREATE FUNCTION access.protect(relation regclass) RETURNS void
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    EXECUTE format('ALTER TABLE %s ENABLE ROW LEVEL SECURITY', relation);
    EXECUTE format('ALTER TABLE %s FORCE ROW LEVEL SECURITY', relation);
    EXECUTE format('CREATE POLICY member_read ON %s FOR SELECT USING (
        target_id = (SELECT access.target_id()) AND
        (SELECT access.membership(access.target_id())) IS NOT NULL)', relation);
    EXECUTE format('CREATE POLICY operator_insert ON %s FOR INSERT WITH CHECK (
        target_id = (SELECT access.target_id()) AND (SELECT access.can_write()))', relation);
    EXECUTE format('CREATE POLICY operator_update ON %s FOR UPDATE USING (
        target_id = (SELECT access.target_id()) AND (SELECT access.can_write()))
        WITH CHECK (target_id = (SELECT access.target_id()) AND (SELECT access.can_write()))', relation);
    IF EXISTS (SELECT FROM pg_attribute WHERE attrelid = relation AND attname = 'updated_at') THEN
        EXECUTE format('CREATE TRIGGER touch BEFORE UPDATE ON %s
            FOR EACH ROW EXECUTE FUNCTION access.touch()', relation);
    END IF;
END
$$;

CREATE TRIGGER touch BEFORE UPDATE ON access.principal FOR EACH ROW EXECUTE FUNCTION access.touch();
CREATE TRIGGER touch BEFORE UPDATE ON access.target FOR EACH ROW EXECUTE FUNCTION access.touch();
CREATE TRIGGER touch BEFORE UPDATE ON access.principal_in_target FOR EACH ROW EXECUTE FUNCTION access.touch();

SELECT access.protect('specification.revision');
SELECT access.protect('enrollment.dedication');

CREATE POLICY revision_actor ON specification.revision AS RESTRICTIVE FOR INSERT
    WITH CHECK (actor_id = access.actor_id());

CREATE POLICY release_once ON enrollment.dedication AS RESTRICTIVE FOR UPDATE
    USING (released_at IS NULL) WITH CHECK (released_at IS NOT NULL);

REVOKE ALL ON ALL FUNCTIONS IN SCHEMA access, specification FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT USAGE ON SCHEMA catalog, access, enrollment, inventory, specification, program, agent,
            planning, execution, evidence, recovery, audit TO airstrike_service;
        GRANT EXECUTE ON FUNCTION access.actor_id(), access.target_id(), access.membership(uuid),
            access.can_write(boolean), access.bootstrap_principal(uuid, text),
            access.create_target(uuid, text, text, jsonb), access.change_membership(uuid, text)
            TO airstrike_service;
        GRANT SELECT ON catalog.extension_role, access.principal, access.target, access.principal_in_target
            TO airstrike_service;
        GRANT UPDATE (name, source, details, revision, deleted_at) ON access.target TO airstrike_service;
        GRANT SELECT, INSERT ON enrollment.dedication, specification.revision TO airstrike_service;
        GRANT UPDATE (released_at) ON enrollment.dedication TO airstrike_service;
    END IF;
END
$$;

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
    -- Serialize all membership changes, including concurrent admissions.
    PERFORM FROM access.target WHERE id = requested AND deleted_at IS NULL FOR UPDATE;
    IF NOT FOUND OR access.membership(requested) IS DISTINCT FROM 'owner' THEN
        RAISE insufficient_privilege;
    END IF;
    -- A repeatable-read writer can still hold a snapshot from before this
    -- lock. Lock each owner row to force a retry if that snapshot is stale.
    PERFORM FROM access.principal_in_target
    WHERE target_id = requested AND role = 'owner' AND deleted_at IS NULL
    ORDER BY principal_id FOR UPDATE;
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



-- Frozen plans

CREATE TABLE planning.plan (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    digest text NOT NULL CHECK (digest <> ''),
    data jsonb NOT NULL CHECK (
        data @> jsonb_build_object('target_id', target_id, 'revision', revision, 'digest', digest)
        AND jsonb_typeof(data -> 'assignments') IS NOT DISTINCT FROM 'array'
        AND jsonb_typeof(data -> 'obligations') IS NOT DISTINCT FROM 'array'
    ),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, id),
    UNIQUE (target_id, revision, digest),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT
);


CREATE TABLE planning.assignment (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    plan_id uuid NOT NULL,
    key text NOT NULL CHECK (key <> ''),
    case_key text NOT NULL,
    trials integer NOT NULL CHECK (trials > 0),
    min_pass integer NOT NULL CHECK (min_pass BETWEEN 1 AND trials),
    data jsonb NOT NULL CHECK (jsonb_typeof(data) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, plan_id, key),
    FOREIGN KEY (target_id, plan_id) REFERENCES planning.plan (target_id, id) ON DELETE RESTRICT
);


CREATE TABLE planning.obligation (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    plan_id uuid NOT NULL,
    key text NOT NULL CHECK (key <> ''),
    behavior_key text NOT NULL,
    disposition text NOT NULL,
    data jsonb NOT NULL CHECK (jsonb_typeof(data) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, plan_id, key),
    FOREIGN KEY (target_id, plan_id) REFERENCES planning.plan (target_id, id) ON DELETE RESTRICT
);


CREATE FUNCTION planning.accept_plan() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF NOT EXISTS (
        SELECT FROM specification.revision WHERE target_id = NEW.target_id AND revision = NEW.revision
        AND definition = NEW.data -> 'definition'
    ) THEN
        RAISE check_violation USING MESSAGE = 'Plan must freeze its source definition';
    END IF;
    INSERT INTO planning.assignment (target_id, plan_id, key, case_key, trials, min_pass, data)
    SELECT NEW.target_id, NEW.id, value ->> 'key', value ->> 'case',
           (value ->> 'trials')::integer, (value ->> 'min_pass')::integer, value
    FROM jsonb_array_elements(NEW.data -> 'assignments');
    INSERT INTO planning.obligation (target_id, plan_id, key, behavior_key, disposition, data)
    SELECT NEW.target_id, NEW.id, value ->> 'key', value ->> 'behavior', value ->> 'disposition', value
    FROM jsonb_array_elements(NEW.data -> 'obligations');
    RETURN NULL;
END
$$;

CREATE TRIGGER accept_plan AFTER INSERT ON planning.plan
    FOR EACH ROW EXECUTE FUNCTION planning.accept_plan();



-- Execution and scheduler ownership

CREATE TABLE execution.run (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    plan_id uuid NOT NULL,
    parent_run_id uuid CHECK (parent_run_id <> id),
    actor_id uuid NOT NULL,
    revision integer NOT NULL CHECK (revision > 0),
    status text NOT NULL CHECK (status IN (
        'queued', 'running', 'stopping', 'stopped', 'aborting', 'aborted', 'finished', 'blocked', 'error'
    )),
    started_at timestamptz,
    finished_at timestamptz,
    data jsonb NOT NULL CHECK (data @> jsonb_build_object(
        'id', id, 'target_id', target_id, 'revision', revision, 'status', status, 'parent_run_id', parent_run_id
    ) AND jsonb_typeof(data -> 'jobs') IS NOT DISTINCT FROM 'array'),
    summary jsonb NOT NULL CHECK (summary @> jsonb_build_object(
        'id', id, 'target_id', target_id, 'revision', revision, 'status', status, 'parent_run_id', parent_run_id
    )),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, id),
    UNIQUE (target_id, id, plan_id),
    FOREIGN KEY (target_id, actor_id) REFERENCES access.principal_in_target (target_id, principal_id)
        ON DELETE RESTRICT,
    FOREIGN KEY (target_id, plan_id) REFERENCES planning.plan (target_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, parent_run_id) REFERENCES execution.run (target_id, id) ON DELETE RESTRICT
);


CREATE INDEX recent_runs ON execution.run (target_id, created_at DESC, id DESC);
CREATE INDEX open_runs ON execution.run (target_id, status, created_at)
    WHERE status IN ('queued', 'running', 'stopping', 'stopped', 'aborting');

-- The plan stays in planning.plan. Read complete historical snapshots through execution.run_revision.
CREATE TABLE execution.run_revision_record (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    run_id uuid NOT NULL,
    revision integer NOT NULL,
    actor_id uuid NOT NULL,
    status text NOT NULL,
    snapshot jsonb NOT NULL CHECK (jsonb_typeof(snapshot) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    is_delta boolean NOT NULL DEFAULT false,
    CONSTRAINT run_revision_record_delta CHECK (NOT is_delta OR (
        revision > 1 AND revision % 16 <> 1 AND status NOT IN ('aborted', 'finished', 'blocked', 'error')
        AND jsonb_typeof(snapshot -> 'jobs') IS NOT DISTINCT FROM 'object'
        AND jsonb_typeof(snapshot #> '{assessment,cells}') IS NOT DISTINCT FROM 'object'
        AND jsonb_typeof(snapshot #> '{assessment,checks}') IS NOT DISTINCT FROM 'object'
    )),
    UNIQUE (target_id, run_id, revision),
    FOREIGN KEY (target_id, run_id) REFERENCES execution.run (target_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, actor_id) REFERENCES access.principal_in_target (target_id, principal_id)
        ON DELETE RESTRICT
);


-- Sparse objects map zero-based array indexes to complete replacement values.
-- A length or shape change needs a fresh checkpoint.
CREATE FUNCTION execution.array_delta(previous jsonb, current_value jsonb) RETURNS jsonb
    LANGUAGE plpgsql IMMUTABLE STRICT
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF jsonb_typeof(previous) <> 'array' OR jsonb_typeof(current_value) <> 'array' THEN
        RETURN NULL;
    END IF;
    IF jsonb_array_length(previous) <> jsonb_array_length(current_value) THEN
        RETURN NULL;
    END IF;
    RETURN (
        SELECT coalesce(jsonb_object_agg((pos - 1)::text, after_value), '{}'::jsonb)
        FROM ROWS FROM (jsonb_array_elements(previous), jsonb_array_elements(current_value))
            WITH ORDINALITY AS pair(before_value, after_value, pos)
        -- Binary comparison preserves distinctions such as 1 and 1.00 in JSONB text.
        WHERE ROW(before_value)::record *<> ROW(after_value)::record
    );
END
$$;

CREATE FUNCTION execution.restore_array(original jsonb, changes jsonb) RETURNS jsonb
    LANGUAGE sql IMMUTABLE STRICT
    SET search_path = pg_catalog, pg_temp
AS $$
    SELECT coalesce(jsonb_agg(coalesce(changes -> (pos - 1)::text, item) ORDER BY pos), '[]'::jsonb)
    FROM jsonb_array_elements(original) WITH ORDINALITY AS elements(item, pos)
$$;

-- Walk backward to the nearest checkpoint. A newer replacement always wins.
CREATE FUNCTION execution.revision_snapshot(wanted_target uuid, wanted_run uuid, wanted_revision integer)
    RETURNS jsonb
    LANGUAGE plpgsql STABLE STRICT SECURITY INVOKER
    SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    part record;
    head jsonb;
    jobs jsonb := '{}';
    cells jsonb := '{}';
    checks jsonb := '{}';
BEGIN
    FOR part IN
        SELECT revision, is_delta, snapshot FROM execution.run_revision_record
        WHERE target_id = wanted_target AND run_id = wanted_run AND revision <= wanted_revision
        ORDER BY revision DESC LIMIT 16
    LOOP
        EXIT WHEN part.revision <> wanted_revision;
        IF NOT part.is_delta THEN
            IF head IS NULL THEN
                RETURN part.snapshot;
            END IF;
            RETURN (head - ARRAY['jobs', 'assessment']) || jsonb_build_object(
                'jobs', execution.restore_array(part.snapshot -> 'jobs', jobs),
                'assessment', ((head -> 'assessment') - ARRAY['cells', 'checks']) || jsonb_build_object(
                    'cells', execution.restore_array(part.snapshot #> '{assessment,cells}', cells),
                    'checks', execution.restore_array(part.snapshot #> '{assessment,checks}', checks)
                )
            );
        END IF;
        head := coalesce(head, part.snapshot);
        jobs := (part.snapshot -> 'jobs') || jobs;
        cells := (part.snapshot #> '{assessment,cells}') || cells;
        checks := (part.snapshot #> '{assessment,checks}') || checks;
        wanted_revision := wanted_revision - 1;
    END LOOP;
    IF head IS NULL THEN
        RETURN NULL;
    END IF;
    RAISE check_violation USING MESSAGE = 'Run history has no contiguous checkpoint';
END
$$;

CREATE VIEW execution.run_revision WITH (security_invoker = true) AS
    SELECT id, target_id, run_id, revision, actor_id, status,
        CASE WHEN is_delta THEN execution.revision_snapshot(target_id, run_id, revision)
             ELSE snapshot END AS snapshot, created_at
    FROM execution.run_revision_record;

CREATE FUNCTION execution.record_revision() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    full_snapshot jsonb := NEW.data - 'plan';
    previous jsonb;
    jobs jsonb;
    cells jsonb;
    checks jsonb;
    delta jsonb;
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.revision <> 1 OR NEW.actor_id IS DISTINCT FROM access.actor_id() OR NOT EXISTS (
            SELECT FROM planning.plan WHERE target_id = NEW.target_id AND id = NEW.plan_id
                AND data = NEW.data -> 'plan'
        ) THEN
            RAISE check_violation USING MESSAGE = 'Invalid initial run or frozen plan';
        END IF;
    ELSE
        IF NEW.revision <> OLD.revision + 1 OR NEW.data -> 'plan' IS DISTINCT FROM OLD.data -> 'plan' THEN
            RAISE check_violation USING MESSAGE = 'Expected next run revision with original plan';
        END IF;
        IF OLD.status IN ('aborted', 'finished', 'blocked', 'error') THEN
            RAISE check_violation USING MESSAGE = 'A terminal run cannot be restarted';
        END IF;
    END IF;

    -- Keep all other fields verbatim, including nested assessment metadata.
    IF TG_OP = 'UPDATE' AND NEW.revision % 16 <> 1
        AND NEW.status NOT IN ('aborted', 'finished', 'blocked', 'error')
    THEN
        previous := OLD.data - 'plan';
        jobs := execution.array_delta(previous -> 'jobs', full_snapshot -> 'jobs');
        cells := execution.array_delta(previous #> '{assessment,cells}', full_snapshot #> '{assessment,cells}');
        checks := execution.array_delta(previous #> '{assessment,checks}', full_snapshot #> '{assessment,checks}');
        IF jobs IS NOT NULL AND cells IS NOT NULL AND checks IS NOT NULL THEN
            delta := (full_snapshot - ARRAY['jobs', 'assessment']) || jsonb_build_object(
                'jobs', jobs,
                'assessment', ((full_snapshot -> 'assessment') - ARRAY['cells', 'checks'])
                    || jsonb_build_object('cells', cells, 'checks', checks)
            );
            IF pg_column_size(delta) >= pg_column_size(full_snapshot) THEN
                delta := NULL;
            END IF;
        END IF;
    END IF;
    INSERT INTO execution.run_revision_record (target_id, run_id, revision, actor_id, status, snapshot, is_delta)
    VALUES (NEW.target_id, NEW.id, NEW.revision, access.actor_id(), NEW.status,
        coalesce(delta, full_snapshot), delta IS NOT NULL);
    RETURN NULL;
END
$$;

CREATE TRIGGER record_revision AFTER INSERT OR UPDATE ON execution.run
    FOR EACH ROW EXECUTE FUNCTION execution.record_revision();

CREATE TABLE execution.job (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    run_id uuid NOT NULL,
    plan_id uuid NOT NULL,
    assignment_key text NOT NULL,
    host_key text,
    status text NOT NULL CHECK (status IN (
        'queued', 'running', 'stopping', 'stopped', 'aborting', 'aborted', 'finished', 'blocked', 'error'
    )),
    data jsonb NOT NULL CHECK (data @> jsonb_build_object(
        'id', id, 'assignment_key', assignment_key, 'status', status
    ) AND nullif(data ->> 'host', '') IS NOT DISTINCT FROM host_key),
    quarantined boolean GENERATED ALWAYS AS (coalesce((data ->> 'quarantined')::boolean, false)) STORED,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, run_id, id),
    UNIQUE (target_id, run_id, assignment_key),
    FOREIGN KEY (target_id, run_id, plan_id) REFERENCES execution.run (target_id, id, plan_id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, plan_id, assignment_key) REFERENCES planning.assignment (target_id, plan_id, key)
        ON DELETE RESTRICT
);


CREATE INDEX quarantined_jobs ON execution.job (target_id, run_id) WHERE quarantined;

CREATE TABLE execution.trial (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    run_id uuid NOT NULL,
    job_id uuid NOT NULL,
    ordinal integer NOT NULL CHECK (ordinal >= 0),
    data jsonb NOT NULL CHECK (data @> jsonb_build_object('id', id, 'ordinal', ordinal)),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, run_id, id),
    UNIQUE (target_id, run_id, job_id, id),
    UNIQUE (target_id, run_id, job_id, ordinal),
    FOREIGN KEY (target_id, run_id, job_id) REFERENCES execution.job (target_id, run_id, id) ON DELETE RESTRICT
);


CREATE TABLE execution.attempt (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    run_id uuid NOT NULL,
    job_id uuid NOT NULL,
    trial_id uuid NOT NULL,
    ordinal integer NOT NULL CHECK (ordinal >= 0),
    status text NOT NULL CHECK (status IN (
        'queued', 'running', 'stopping', 'stopped', 'aborting', 'aborted', 'finished', 'blocked', 'error'
    )),
    data jsonb NOT NULL CHECK (data @> jsonb_build_object('id', id, 'ordinal', ordinal, 'status', status)),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, run_id, id),
    UNIQUE (target_id, run_id, job_id, id),
    UNIQUE (target_id, run_id, job_id, trial_id, ordinal),
    FOREIGN KEY (target_id, run_id, job_id, trial_id) REFERENCES execution.trial (target_id, run_id, job_id, id)
        ON DELETE RESTRICT
);


CREATE FUNCTION execution.guard_attempt() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF OLD.status IN ('aborted', 'finished', 'blocked', 'error') OR EXISTS (
        SELECT FROM jsonb_array_elements(OLD.data -> 'observations') WITH ORDINALITY AS o(value, pos)
        WHERE o.value IS DISTINCT FROM NEW.data -> 'observations' -> (o.pos::integer - 1)
    ) THEN
        RAISE check_violation USING MESSAGE = 'Existing attempt evidence is immutable';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER guard_attempt BEFORE UPDATE ON execution.attempt
    FOR EACH ROW EXECUTE FUNCTION execution.guard_attempt();

CREATE TABLE execution.lease (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL UNIQUE REFERENCES access.target ON DELETE RESTRICT,
    holder uuid NOT NULL,
    generation bigint NOT NULL CHECK (generation > 0),
    expires_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);


CREATE FUNCTION execution.guard_lease() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.generation <> 1 OR NEW.expires_at <= clock_timestamp() THEN
            RAISE check_violation USING MESSAGE = 'Invalid first lease';
        END IF;
    ELSIF OLD.expires_at > clock_timestamp() THEN
        IF NEW.holder <> OLD.holder OR NEW.generation <> OLD.generation THEN
            RAISE check_violation USING MESSAGE = 'Cannot transfer a live lease';
        END IF;
    ELSIF NEW.generation <> OLD.generation + 1 OR NEW.expires_at <= clock_timestamp() THEN
        RAISE check_violation USING MESSAGE = 'Cannot renew an expired lease';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER guard_lease BEFORE INSERT OR UPDATE ON execution.lease
    FOR EACH ROW EXECUTE FUNCTION execution.guard_lease();

SELECT access.protect('planning.plan');
SELECT access.protect('planning.assignment');
SELECT access.protect('planning.obligation');
SELECT access.protect('execution.run');
SELECT access.protect('execution.run_revision_record');
SELECT access.protect('execution.job');
SELECT access.protect('execution.trial');
SELECT access.protect('execution.attempt');
SELECT access.protect('execution.lease');

REVOKE ALL ON ALL FUNCTIONS IN SCHEMA planning, execution FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT ON planning.assignment, planning.obligation, execution.run_revision_record,
            execution.run_revision TO airstrike_service;
        GRANT EXECUTE ON FUNCTION execution.restore_array(jsonb, jsonb),
            execution.revision_snapshot(uuid, uuid, integer) TO airstrike_service;
        GRANT SELECT, INSERT ON planning.plan, execution.run, execution.job, execution.trial,
            execution.attempt, execution.lease TO airstrike_service;
        GRANT UPDATE (revision, status, started_at, finished_at, data, summary) ON execution.run TO airstrike_service;
        GRANT UPDATE (host_key, status, data) ON execution.job TO airstrike_service;
        GRANT UPDATE (data) ON execution.trial TO airstrike_service;
        GRANT UPDATE (status, data) ON execution.attempt TO airstrike_service;
        GRANT UPDATE (holder, generation, expires_at) ON execution.lease TO airstrike_service;
    END IF;
END
$$;



-- Audit and command replay

-- Creating a Target reserves a command before its ID exists. Every other command
-- carries a Target. An unfinished external operation retains a null response.
CREATE TABLE audit.command (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    actor_id uuid NOT NULL REFERENCES access.principal ON DELETE RESTRICT,
    target_id uuid REFERENCES access.target ON DELETE RESTRICT,
    operation text NOT NULL CHECK (btrim(operation) <> ''),
    request_key text NOT NULL CHECK (btrim(request_key) <> ''),
    request_digest text NOT NULL CHECK (request_digest <> ''),
    response jsonb,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE NULLS NOT DISTINCT (actor_id, target_id, operation, request_key),
    FOREIGN KEY (target_id, actor_id) REFERENCES access.principal_in_target (target_id, principal_id)
        ON DELETE RESTRICT
);


ALTER TABLE audit.command ENABLE ROW LEVEL SECURITY;
ALTER TABLE audit.command FORCE ROW LEVEL SECURITY;

CREATE POLICY replay ON audit.command FOR SELECT
    USING (actor_id = access.actor_id() AND target_id IS NOT DISTINCT FROM access.target_id() AND (
        (target_id IS NOT NULL AND access.membership(target_id) IS NOT NULL)
        OR (target_id IS NULL AND (response IS NULL OR EXISTS (
            SELECT FROM access.target t WHERE t.id = (response ->> 'id')::uuid
        )))
    ));

CREATE POLICY reserve ON audit.command FOR INSERT
    WITH CHECK (actor_id = access.actor_id() AND target_id IS NOT DISTINCT FROM access.target_id()
        AND response IS NULL AND (target_id IS NULL OR access.can_write(true)));

CREATE POLICY complete ON audit.command FOR UPDATE
    USING (actor_id = access.actor_id() AND target_id IS NOT DISTINCT FROM access.target_id()
        AND response IS NULL AND (target_id IS NULL OR access.can_write(true)))
    WITH CHECK (actor_id = access.actor_id() AND target_id IS NOT DISTINCT FROM access.target_id()
        AND response IS NOT NULL AND (target_id IS NULL OR access.can_write(true)));

CREATE TRIGGER touch BEFORE UPDATE ON audit.command FOR EACH ROW EXECUTE FUNCTION access.touch();

CREATE TABLE audit.event (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    sequence bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    actor_id uuid NOT NULL,
    run_id uuid,
    kind text NOT NULL CHECK (btrim(kind) <> ''),
    data jsonb NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (target_id, actor_id) REFERENCES access.principal_in_target (target_id, principal_id)
        ON DELETE RESTRICT,
    FOREIGN KEY (target_id, run_id) REFERENCES execution.run (target_id, id) ON DELETE RESTRICT
);


CREATE INDEX target_events ON audit.event (target_id, sequence);
SELECT access.protect('audit.event');

CREATE POLICY authentic_event ON audit.event AS RESTRICTIVE FOR INSERT
    WITH CHECK (actor_id = access.actor_id());

-- The archive event is inserted after marking the Target as archived.
CREATE POLICY archive_event ON audit.event FOR INSERT
    WITH CHECK (target_id = access.target_id() AND access.can_write(true));



-- Run logs and evidence

CREATE TABLE execution.log_entry (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    sequence bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    run_id uuid NOT NULL,
    job_id uuid,
    attempt_id uuid CHECK (attempt_id IS NULL OR job_id IS NOT NULL),
    source text NOT NULL,
    level text NOT NULL,
    message text NOT NULL,
    step_key text,
    observed_at timestamptz NOT NULL DEFAULT now(),
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (target_id, run_id) REFERENCES execution.run (target_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, run_id, job_id) REFERENCES execution.job (target_id, run_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, run_id, job_id, attempt_id) REFERENCES execution.attempt (target_id, run_id, job_id, id)
        ON DELETE RESTRICT
);


CREATE INDEX run_logs ON execution.log_entry (target_id, run_id, sequence);
CREATE INDEX job_logs ON execution.log_entry (target_id, run_id, job_id, sequence) WHERE job_id IS NOT NULL;
CREATE INDEX attempt_logs ON execution.log_entry (target_id, run_id, attempt_id, sequence) WHERE attempt_id IS NOT NULL;

-- File contents stay in private object storage. Store immutable metadata per object version.
CREATE TABLE evidence.object_version (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    run_id uuid NOT NULL,
    job_id uuid,
    attempt_id uuid CHECK (attempt_id IS NULL OR job_id IS NOT NULL),
    storage_key text NOT NULL CHECK (btrim(storage_key) <> ''),
    digest text NOT NULL CHECK (digest <> ''),
    size_bytes bigint NOT NULL CHECK (size_bytes >= 0),
    content_type text NOT NULL CHECK (content_type <> ''),
    data jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(data) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    producer_key text CHECK (
        producer_key IS NULL OR (btrim(producer_key) <> '' AND job_id IS NOT NULL AND attempt_id IS NOT NULL)
    ),
    UNIQUE (target_id, id),
    UNIQUE (target_id, storage_key),
    FOREIGN KEY (target_id, run_id) REFERENCES execution.run (target_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, run_id, job_id) REFERENCES execution.job (target_id, run_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, run_id, job_id, attempt_id) REFERENCES execution.attempt (target_id, run_id, job_id, id)
        ON DELETE RESTRICT
);


CREATE INDEX run_objects ON evidence.object_version (target_id, run_id, job_id, attempt_id);
CREATE UNIQUE INDEX evidence_receipt ON evidence.object_version (target_id, run_id, job_id, attempt_id, producer_key)
    WHERE producer_key IS NOT NULL;
SELECT access.protect('execution.log_entry');
SELECT access.protect('evidence.object_version');

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT, INSERT ON audit.command, audit.event, execution.log_entry, evidence.object_version
            TO airstrike_service;
        GRANT UPDATE (response) ON audit.command TO airstrike_service;
    END IF;
END
$$;

-- Human reviews annotate a frozen grade. Each correction extends exactly one chain.
CREATE TABLE evidence.judge_reference (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    run_id uuid NOT NULL,
    assessment_digest text NOT NULL CHECK (btrim(assessment_digest) <> ''),
    check_key text NOT NULL CHECK (btrim(check_key) <> ''),
    trial_id uuid NOT NULL,
    attempt_id uuid NOT NULL,
    verdict text NOT NULL CHECK (verdict IN ('pass', 'fail', 'inconclusive')),
    -- Match Unicode White_Space at either end even in a C-locale database.
    reason text NOT NULL CHECK (
        octet_length(reason) BETWEEN 1 AND 1024 AND reason = btrim(reason,
            U&'\0009\000A\000B\000C\000D\0020\0085\00A0\1680\2000\2001\2002\2003\2004' ||
            U&'\2005\2006\2007\2008\2009\200A\2028\2029\202F\205F\3000')
    ),
    reviewer_id uuid NOT NULL,
    previous_id uuid CHECK (previous_id <> id),
    created_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (target_id, run_id, id),
    CONSTRAINT judge_reference_successor UNIQUE NULLS NOT DISTINCT
        (target_id, run_id, previous_id, assessment_digest, check_key, trial_id, attempt_id),
    FOREIGN KEY (target_id, reviewer_id) REFERENCES access.principal_in_target (target_id, principal_id)
        ON DELETE RESTRICT,
    FOREIGN KEY (target_id, run_id) REFERENCES execution.run (target_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, run_id, trial_id) REFERENCES execution.trial (target_id, run_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, run_id, attempt_id) REFERENCES execution.attempt (target_id, run_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, run_id, previous_id) REFERENCES evidence.judge_reference (target_id, run_id, id)
        ON DELETE RESTRICT
);


CREATE INDEX judge_reference_history ON evidence.judge_reference
    (target_id, run_id, check_key, trial_id, created_at DESC, id DESC);


CREATE FUNCTION evidence.validate_judge_reference() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    assessment jsonb;
    assignment text;
BEGIN
    IF NEW.reviewer_id IS DISTINCT FROM access.actor_id()
        OR NEW.target_id IS DISTINCT FROM access.target_id() OR NOT access.can_write()
    THEN
        RAISE insufficient_privilege;
    END IF;

    SELECT r.data -> 'assessment', j.assignment_key INTO assessment, assignment
    FROM execution.run r
    JOIN execution.attempt a ON a.target_id = r.target_id AND a.run_id = r.id
    JOIN execution.job j ON j.target_id = a.target_id AND j.run_id = a.run_id AND j.id = a.job_id
    WHERE r.target_id = NEW.target_id AND r.id = NEW.run_id
        AND r.status IN ('aborted', 'finished', 'blocked', 'error')
        AND a.trial_id = NEW.trial_id AND a.id = NEW.attempt_id;
    IF NOT FOUND OR assessment -> 'digest' IS DISTINCT FROM to_jsonb(NEW.assessment_digest)
        OR jsonb_typeof(assessment -> 'checks') IS DISTINCT FROM 'array'
    THEN
        RAISE check_violation USING MESSAGE = 'Reference requires a matching terminal assessment and attempt';
    END IF;
    IF NOT EXISTS (
        SELECT FROM jsonb_array_elements(assessment -> 'checks') item
        WHERE item @> jsonb_build_object(
            'key', NEW.check_key, 'assignment_key', assignment, 'trial_id', NEW.trial_id,
            'attempt_id', NEW.attempt_id, 'provisional', true
        ) AND item ->> 'verdict' IN ('pass', 'fail', 'inconclusive')
    ) THEN
        RAISE check_violation USING MESSAGE = 'Reference requires a provisional Judge decision';
    END IF;

    -- Require a pre-existing parent to rule out cycles even in a multi-row insert.
    IF NEW.previous_id IS NOT NULL AND NOT EXISTS (
        SELECT FROM evidence.judge_reference p
        WHERE p.target_id = NEW.target_id AND p.run_id = NEW.run_id AND p.id = NEW.previous_id
            AND p.assessment_digest = NEW.assessment_digest AND p.check_key = NEW.check_key
            AND p.trial_id = NEW.trial_id AND p.attempt_id = NEW.attempt_id
    ) THEN
        RAISE check_violation USING MESSAGE = 'Previous reference belongs to a different decision or is missing';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER validate_judge_reference BEFORE INSERT ON evidence.judge_reference
    FOR EACH ROW EXECUTE FUNCTION evidence.validate_judge_reference();

SELECT access.protect('evidence.judge_reference');
DROP POLICY operator_update ON evidence.judge_reference;
REVOKE ALL ON FUNCTION evidence.validate_judge_reference() FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT, INSERT (target_id, run_id, assessment_digest, check_key, trial_id, attempt_id,
            verdict, reason, reviewer_id, previous_id) ON evidence.judge_reference TO airstrike_service;
    END IF;
END
$$;



-- Recovery and owner-verified release

CREATE TABLE recovery.incident (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    run_id uuid NOT NULL,
    job_id uuid,
    revision integer NOT NULL CHECK (revision > 0),
    status text NOT NULL CHECK (status IN (
        'open', 'investigating', 'awaiting_approval', 'approved', 'resolved', 'dismissed'
    )),
    data jsonb NOT NULL CHECK (data @> jsonb_build_object(
        'id', id, 'target_id', target_id, 'run_id', run_id, 'job_id', job_id, 'revision', revision, 'status', status
    ) AND jsonb_typeof(data -> 'actions') IS NOT DISTINCT FROM 'array'),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, id),
    FOREIGN KEY (target_id, run_id) REFERENCES execution.run (target_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, run_id, job_id) REFERENCES execution.job (target_id, run_id, id) ON DELETE RESTRICT
);


CREATE INDEX recent_incidents ON recovery.incident (target_id, created_at DESC, id DESC);
CREATE INDEX resolved_jobs ON recovery.incident (target_id, run_id, job_id) WHERE status = 'resolved';

CREATE TABLE recovery.incident_revision (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    incident_id uuid NOT NULL,
    actor_id uuid NOT NULL,
    revision integer NOT NULL,
    status text NOT NULL,
    data jsonb NOT NULL CHECK (jsonb_typeof(data) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, incident_id, revision),
    FOREIGN KEY (target_id, incident_id) REFERENCES recovery.incident (target_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, actor_id) REFERENCES access.principal_in_target (target_id, principal_id)
        ON DELETE RESTRICT
);


CREATE FUNCTION recovery.record_revision() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    prior_actions integer := 0;
BEGIN
    IF NEW.revision <> coalesce(OLD.revision, 0) + 1 THEN
        RAISE check_violation USING MESSAGE = 'Expected the next incident revision';
    END IF;
    IF TG_OP = 'UPDATE' THEN
        prior_actions := jsonb_array_length(OLD.data -> 'actions');
        IF EXISTS (
            SELECT FROM jsonb_array_elements(OLD.data -> 'actions') WITH ORDINALITY AS a(value, pos)
            WHERE a.value IS DISTINCT FROM NEW.data -> 'actions' -> (a.pos::integer - 1)
        ) THEN
            RAISE check_violation USING MESSAGE = 'Cannot rewrite incident history';
        END IF;
    END IF;
    IF access.membership(NEW.target_id) IS DISTINCT FROM 'owner' AND (
        (NEW.status IN ('approved', 'resolved', 'dismissed') AND (
            OLD.status IS DISTINCT FROM NEW.status
            OR OLD.data -> 'resolution' IS DISTINCT FROM NEW.data -> 'resolution'
        )) OR EXISTS (
            SELECT FROM jsonb_array_elements(NEW.data -> 'actions') WITH ORDINALITY AS a(value, pos)
            WHERE a.pos > prior_actions AND a.value ->> 'command' IN ('approve', 'deny', 'resolve', 'dismiss')
        )
    ) THEN
        RAISE insufficient_privilege;
    END IF;
    INSERT INTO recovery.incident_revision (target_id, incident_id, actor_id, revision, status, data)
    VALUES (NEW.target_id, NEW.id, access.actor_id(), NEW.revision, NEW.status, NEW.data);
    RETURN NULL;
END
$$;

CREATE TRIGGER record_revision AFTER INSERT OR UPDATE ON recovery.incident
    FOR EACH ROW EXECUTE FUNCTION recovery.record_revision();

-- Keep the original quarantine visible in history. Only an explicit, verified
-- resolution releases the reservation used by scheduling and inventory edits.
CREATE VIEW execution.pending_quarantine WITH (security_invoker = true) AS
    SELECT j.target_id, j.run_id, j.id AS job_id
    FROM execution.job j
    WHERE j.quarantined AND NOT EXISTS (
        SELECT FROM recovery.incident i
        WHERE i.target_id = j.target_id AND i.run_id = j.run_id AND i.job_id = j.id
          AND i.status = 'resolved' AND coalesce(btrim(i.data ->> 'resolution'), '') <> ''
    );


CREATE POLICY owner_enrollment ON enrollment.dedication AS RESTRICTIVE FOR INSERT
    WITH CHECK (access.membership(target_id) = 'owner');
CREATE POLICY owner_release ON enrollment.dedication AS RESTRICTIVE FOR UPDATE
    USING (access.membership(target_id) = 'owner') WITH CHECK (access.membership(target_id) = 'owner');

SELECT access.protect('recovery.incident');
SELECT access.protect('recovery.incident_revision');
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA recovery FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT, INSERT ON recovery.incident TO airstrike_service;
        GRANT UPDATE (revision, status, data) ON recovery.incident TO airstrike_service;
        GRANT SELECT ON recovery.incident_revision, execution.pending_quarantine TO airstrike_service;
    END IF;
END
$$;



-- Agent turns and private provider receipts

CREATE TABLE agent.message (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    sequence bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    agent_key text NOT NULL CHECK (btrim(agent_key) <> ''),
    actor_id uuid NOT NULL,
    role text NOT NULL CHECK (role IN ('user', 'assistant', 'system')),
    content text NOT NULL,
    status text NOT NULL CHECK (status IN ('queued', 'running', 'completed', 'interrupted', 'failed', 'uncertain')),
    reply_to uuid CHECK (reply_to <> id),
    data jsonb NOT NULL CHECK (data @> jsonb_build_object(
        'id', id, 'target_id', target_id, 'actor', actor_id, 'agent', agent_key,
        'role', role, 'status', status, 'content', content, 'reply_to', reply_to
    )),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, agent_key, id),
    CONSTRAINT message_target_id UNIQUE (target_id, id),
    FOREIGN KEY (target_id, actor_id) REFERENCES access.principal_in_target (target_id, principal_id)
        ON DELETE RESTRICT,
    FOREIGN KEY (target_id, agent_key, reply_to) REFERENCES agent.message (target_id, agent_key, id)
        ON DELETE RESTRICT
);


CREATE INDEX conversation_order ON agent.message (target_id, sequence);
CREATE UNIQUE INDEX active_turn ON agent.message (target_id, agent_key)
    WHERE status IN ('queued', 'running');
CREATE UNIQUE INDEX assistant_reply ON agent.message (target_id, reply_to)
    WHERE role = 'assistant' AND reply_to IS NOT NULL;

CREATE FUNCTION agent.guard_turn() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF OLD.status IN ('completed', 'interrupted', 'failed')
        OR (OLD.status = 'running' AND NEW.status = 'queued')
        OR (OLD.status = 'uncertain' AND NEW.status IN ('queued', 'running'))
        OR (OLD.role = 'user' AND NEW.content <> OLD.content)
    THEN
        RAISE check_violation USING MESSAGE = 'Turn cannot be restarted or overwritten';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER guard_turn BEFORE UPDATE ON agent.message
    FOR EACH ROW EXECUTE FUNCTION agent.guard_turn();

-- Never store provider credentials or configuration in the receipt.
CREATE TABLE agent.thread (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    agent_key text NOT NULL CHECK (btrim(agent_key) <> ''),
    binding_key text NOT NULL CHECK (btrim(binding_key) <> ''),
    binding jsonb NOT NULL CHECK (
        jsonb_typeof(binding) = 'object'
        AND binding ?& ARRAY['target_id', 'provider', 'connection', 'id']
        AND binding - ARRAY['target_id', 'provider', 'connection', 'id'] = '{}'::jsonb
        AND jsonb_typeof(binding -> 'target_id') = 'string' AND (binding ->> 'target_id')::uuid = target_id
        AND jsonb_typeof(binding -> 'provider') = 'string' AND btrim(binding ->> 'provider') <> ''
        AND jsonb_typeof(binding -> 'connection') = 'string' AND btrim(binding ->> 'connection') <> ''
        AND jsonb_typeof(binding -> 'id') = 'string' AND btrim(binding ->> 'id') <> ''
    ),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, agent_key, binding_key)
);


CREATE UNIQUE INDEX provider_thread ON agent.thread (
    (binding ->> 'provider'), (binding ->> 'connection'), (binding ->> 'id')
);


SELECT access.protect('agent.message');
SELECT access.protect('agent.thread');
CREATE POLICY prompt_author ON agent.message AS RESTRICTIVE FOR INSERT
    WITH CHECK (role <> 'user' OR actor_id = access.actor_id());
CREATE POLICY private_receipt ON agent.thread AS RESTRICTIVE FOR SELECT
    USING (access.membership(target_id) IN ('operator', 'owner'));

REVOKE ALL ON ALL FUNCTIONS IN SCHEMA agent FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT, INSERT ON agent.message, agent.thread TO airstrike_service;
        GRANT UPDATE (status, content, data) ON agent.message TO airstrike_service;
    END IF;
END
$$;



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



-- Inventory projections

CREATE TABLE inventory.host (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    data jsonb NOT NULL CHECK (jsonb_typeof(data) = 'object'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    binding text GENERATED ALWAYS AS (nullif(data ->> 'binding', '')) STORED,
    transport text GENERATED ALWAYS AS (data ->> 'transport') STORED NOT NULL CHECK (transport IN ('local', 'ssh')),
    platform text GENERATED ALWAYS AS (data ->> 'platform') STORED NOT NULL,
    architecture text GENERATED ALWAYS AS (data ->> 'architecture') STORED NOT NULL,
    parallelism bigint GENERATED ALWAYS AS ((data ->> 'parallelism')::bigint) STORED NOT NULL CHECK (parallelism >= 0),
    disabled boolean GENERATED ALWAYS AS ((data ->> 'disabled')::boolean) STORED NOT NULL,
    build boolean GENERATED ALWAYS AS ((data ->> 'build')::boolean) STORED NOT NULL,
    test boolean GENERATED ALWAYS AS ((data ->> 'test')::boolean) STORED NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, key),
    UNIQUE (target_id, revision, binding),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT
);


CREATE TABLE inventory.resource (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    data jsonb NOT NULL CHECK (jsonb_typeof(data) = 'object'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    kind text GENERATED ALWAYS AS (data ->> 'kind') STORED NOT NULL,
    capacity bigint GENERATED ALWAYS AS ((data ->> 'capacity')::bigint) STORED NOT NULL CHECK (capacity >= 0),
    unit text GENERATED ALWAYS AS (data ->> 'unit') STORED NOT NULL,
    disabled boolean GENERATED ALWAYS AS ((data ->> 'disabled')::boolean) STORED NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, key),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT
);


-- No relationship rows means a Target-wide resource.
CREATE TABLE inventory.resource_in_host (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    resource_key text NOT NULL,
    host_key text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, resource_key, host_key),
    FOREIGN KEY (target_id, revision, resource_key) REFERENCES inventory.resource (target_id, revision, key)
        ON DELETE RESTRICT,
    FOREIGN KEY (target_id, revision, host_key) REFERENCES inventory.host (target_id, revision, key)
        ON DELETE RESTRICT
);


CREATE FUNCTION inventory.project(v specification.revision) RETURNS void
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    INSERT INTO inventory.host (target_id, revision, data)
    SELECT v.target_id, v.revision, value FROM jsonb_array_elements(v.definition -> 'hosts');
    INSERT INTO inventory.resource (target_id, revision, data)
    SELECT v.target_id, v.revision, value FROM jsonb_array_elements(v.definition -> 'resources');
    INSERT INTO inventory.resource_in_host (target_id, revision, resource_key, host_key)
    SELECT v.target_id, v.revision, resource ->> 'key', host_key
    FROM jsonb_array_elements(v.definition -> 'resources') AS resource,
        jsonb_array_elements_text(resource -> 'hosts') AS host_key;
END
$$;

CREATE FUNCTION inventory.record_revision() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF access.membership(NEW.target_id) IS DISTINCT FROM 'owner' AND NOT EXISTS (
        SELECT FROM specification.revision prior WHERE prior.target_id = NEW.target_id
        AND prior.revision = NEW.revision - 1 AND prior.definition -> 'hosts' = NEW.definition -> 'hosts'
        AND prior.definition -> 'resources' = NEW.definition -> 'resources'
    ) THEN
        RAISE insufficient_privilege;
    END IF;
    PERFORM inventory.project(NEW);
    RETURN NULL;
END
$$;

CREATE TRIGGER record_inventory AFTER INSERT ON specification.revision
    FOR EACH ROW EXECUTE FUNCTION inventory.record_revision();

SELECT access.protect('inventory.host');
SELECT access.protect('inventory.resource');
SELECT access.protect('inventory.resource_in_host');
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA inventory FROM PUBLIC;
DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT ON inventory.host, inventory.resource, inventory.resource_in_host TO airstrike_service;
    END IF;
END
$$;



-- Specification matrix, tests and campaigns

CREATE TABLE specification.dimension (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    data jsonb NOT NULL CHECK (jsonb_typeof(data -> 'values') IS NOT DISTINCT FROM 'array'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    name text GENERATED ALWAYS AS (data ->> 'name') STORED NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, key),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT
);


CREATE TABLE specification.exclusion (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    data jsonb NOT NULL CHECK (jsonb_typeof(data -> 'when') IS NOT DISTINCT FROM 'object'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    invalid boolean GENERATED ALWAYS AS ((data ->> 'invalid')::boolean) STORED NOT NULL,
    reason text GENERATED ALWAYS AS (data ->> 'reason') STORED NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, key),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT
);


CREATE TABLE specification.action (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    data jsonb NOT NULL CHECK (jsonb_typeof(data) = 'object'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    name text GENERATED ALWAYS AS (data ->> 'name') STORED NOT NULL,
    origin text GENERATED ALWAYS AS (data ->> 'origin') STORED NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, key),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT
);


CREATE TABLE specification.behavior (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    data jsonb NOT NULL CHECK (jsonb_typeof(data) = 'object'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    action_key text GENERATED ALWAYS AS (data ->> 'action') STORED NOT NULL,
    expectation text GENERATED ALWAYS AS (data ->> 'expectation') STORED NOT NULL,
    critical boolean GENERATED ALWAYS AS ((data ->> 'critical')::boolean) STORED NOT NULL,
    origin text GENERATED ALWAYS AS (data ->> 'origin') STORED NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, key),
    UNIQUE (target_id, revision, action_key, key),
    FOREIGN KEY (target_id, revision, action_key) REFERENCES specification.action (target_id, revision, key)
        ON DELETE RESTRICT
);


CREATE TABLE specification.test_case (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    data jsonb NOT NULL CHECK (jsonb_typeof(data -> 'steps') IS NOT DISTINCT FROM 'array'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    trials integer GENERATED ALWAYS AS ((data ->> 'trials')::integer) STORED NOT NULL CHECK (trials >= 0),
    min_pass integer GENERATED ALWAYS AS ((data ->> 'min_pass')::integer) STORED NOT NULL,
    disabled boolean GENERATED ALWAYS AS ((data ->> 'disabled')::boolean) STORED NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK (min_pass BETWEEN 0 AND greatest(1, trials)),
    UNIQUE (target_id, revision, key),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT
);


CREATE TABLE specification.step (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    case_key text NOT NULL,
    ordinal integer NOT NULL CHECK (ordinal > 0),
    data jsonb NOT NULL CHECK (jsonb_typeof(data -> 'task') IS NOT DISTINCT FROM 'object'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    action_key text GENERATED ALWAYS AS (data ->> 'action') STORED NOT NULL,
    task_kind text GENERATED ALWAYS AS (data #>> '{task,kind}') STORED NOT NULL,
    timeout_ms integer GENERATED ALWAYS AS ((data ->> 'timeout_ms')::integer) STORED NOT NULL CHECK (timeout_ms >= 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, case_key, key),
    UNIQUE (target_id, revision, case_key, key, action_key),
    UNIQUE (target_id, revision, case_key, ordinal),
    FOREIGN KEY (target_id, revision, case_key) REFERENCES specification.test_case (target_id, revision, key)
        ON DELETE RESTRICT,
    FOREIGN KEY (target_id, revision, action_key) REFERENCES specification.action (target_id, revision, key)
        ON DELETE RESTRICT
);


-- A step may assert only behaviors of its own action in the same definition.
CREATE TABLE specification.behavior_in_step (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    case_key text NOT NULL,
    step_key text NOT NULL,
    action_key text NOT NULL,
    behavior_key text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, case_key, step_key, behavior_key),
    FOREIGN KEY (target_id, revision, case_key, step_key, action_key)
        REFERENCES specification.step (target_id, revision, case_key, key, action_key) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, revision, action_key, behavior_key)
        REFERENCES specification.behavior (target_id, revision, action_key, key) ON DELETE RESTRICT
);


CREATE TABLE planning.campaign (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    data jsonb NOT NULL CHECK (jsonb_typeof(data) = 'object'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    policy text GENERATED ALWAYS AS (data ->> 'policy') STORED NOT NULL,
    retired boolean GENERATED ALWAYS AS ((data ->> 'retired')::boolean) STORED NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, key),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT
);


CREATE TABLE planning.test_case_in_campaign (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    campaign_key text NOT NULL,
    case_key text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, campaign_key, case_key),
    FOREIGN KEY (target_id, revision, campaign_key) REFERENCES planning.campaign (target_id, revision, key)
        ON DELETE RESTRICT,
    FOREIGN KEY (target_id, revision, case_key) REFERENCES specification.test_case (target_id, revision, key)
        ON DELETE RESTRICT
);


CREATE TABLE planning.behavior_in_campaign (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    campaign_key text NOT NULL,
    behavior_key text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, campaign_key, behavior_key),
    FOREIGN KEY (target_id, revision, campaign_key) REFERENCES planning.campaign (target_id, revision, key)
        ON DELETE RESTRICT,
    FOREIGN KEY (target_id, revision, behavior_key) REFERENCES specification.behavior (target_id, revision, key)
        ON DELETE RESTRICT
);


CREATE FUNCTION specification.project_matrix(v specification.revision) RETURNS void
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    INSERT INTO specification.dimension (target_id, revision, data)
    SELECT v.target_id, v.revision, value FROM jsonb_array_elements(v.definition -> 'dimensions');
    INSERT INTO specification.exclusion (target_id, revision, data)
    SELECT v.target_id, v.revision, value FROM jsonb_array_elements(v.definition -> 'exclusions');
    INSERT INTO specification.action (target_id, revision, data)
    SELECT v.target_id, v.revision, value FROM jsonb_array_elements(v.definition -> 'actions');
    INSERT INTO specification.behavior (target_id, revision, data)
    SELECT v.target_id, v.revision, value FROM jsonb_array_elements(v.definition -> 'behaviors');
    INSERT INTO specification.test_case (target_id, revision, data)
    SELECT v.target_id, v.revision, value FROM jsonb_array_elements(v.definition -> 'cases');
    INSERT INTO specification.step (target_id, revision, case_key, ordinal, data)
    SELECT v.target_id, v.revision, c ->> 'key', s.ordinality, s.value
    FROM jsonb_array_elements(v.definition -> 'cases') c,
        jsonb_array_elements(c -> 'steps') WITH ORDINALITY AS s;
    INSERT INTO specification.behavior_in_step (target_id, revision, case_key, step_key, action_key, behavior_key)
    SELECT v.target_id, v.revision, c ->> 'key', s ->> 'key', s ->> 'action', b
    FROM jsonb_array_elements(v.definition -> 'cases') c,
        jsonb_array_elements(c -> 'steps') s, jsonb_array_elements_text(s -> 'behaviors') b;

    INSERT INTO planning.campaign (target_id, revision, data)
    SELECT v.target_id, v.revision, value FROM jsonb_array_elements(v.definition -> 'campaigns');
    INSERT INTO planning.test_case_in_campaign (target_id, revision, campaign_key, case_key)
    SELECT v.target_id, v.revision, c ->> 'key', k
    FROM jsonb_array_elements(v.definition -> 'campaigns') c, jsonb_array_elements_text(c -> 'cases') k;
    INSERT INTO planning.behavior_in_campaign (target_id, revision, campaign_key, behavior_key)
    SELECT v.target_id, v.revision, c ->> 'key', k
    FROM jsonb_array_elements(v.definition -> 'campaigns') c, jsonb_array_elements_text(c -> 'behaviors') k;
END
$$;

CREATE FUNCTION specification.record_matrix() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    PERFORM specification.project_matrix(NEW);
    RETURN NULL;
END
$$;

CREATE TRIGGER record_matrix AFTER INSERT ON specification.revision
    FOR EACH ROW EXECUTE FUNCTION specification.record_matrix();

SELECT access.protect('specification.dimension');
SELECT access.protect('specification.exclusion');
SELECT access.protect('specification.action');
SELECT access.protect('specification.behavior');
SELECT access.protect('specification.test_case');
SELECT access.protect('specification.step');
SELECT access.protect('specification.behavior_in_step');
SELECT access.protect('planning.campaign');
SELECT access.protect('planning.test_case_in_campaign');
SELECT access.protect('planning.behavior_in_campaign');
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA specification FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT ON specification.dimension, specification.exclusion, specification.action,
            specification.behavior, specification.test_case, specification.step, specification.behavior_in_step,
            planning.campaign, planning.test_case_in_campaign, planning.behavior_in_campaign TO airstrike_service;
    END IF;
END
$$;



-- Published Program roles

-- Stable IDs reserve release-owned keys. Only extension roles expose editable templates.
-- Keep these seeds aligned with defaults/programs.json and the release parity test.
CREATE TABLE catalog.program_role (
    id smallint PRIMARY KEY,
    code text NOT NULL UNIQUE,
    ownership text NOT NULL CHECK (ownership IN ('core', 'default', 'target', 'agent')),
    extension_role_id smallint UNIQUE REFERENCES catalog.extension_role ON DELETE RESTRICT,
    template jsonb,
    CHECK (extension_role_id IS NULL OR ownership IN ('default', 'target')),
    CHECK ((extension_role_id IS NULL AND template IS NULL)
        OR (extension_role_id IS NOT NULL AND jsonb_typeof(template) IS NOT DISTINCT FROM 'object')),
    UNIQUE (id, extension_role_id)
);


INSERT INTO catalog.program_role (id, code, ownership) VALUES
    (1, 'access_controller', 'core'),
    (2, 'resource_registrar', 'core'),
    (3, 'plan_compiler', 'core'),
    (4, 'test_executor', 'core'),
    (5, 'scheduler', 'core'),
    (6, 'resource_allocator', 'core'),
    (7, 'build_worker', 'core'),
    (8, 'environment_manager', 'core'),
    (9, 'case_runner', 'core'),
    (10, 'recovery_controller', 'core'),
    (11, 'evidence_recorder', 'core'),
    (12, 'results_coordinator', 'core'),
    (13, 'evaluator', 'core'),
    (14, 'scripted_test_case', 'target'),
    (15, 'coordinator', 'agent'),
    (16, 'discovery', 'agent'),
    (17, 'specification', 'agent'),
    (18, 'case_author', 'agent'),
    (19, 'program_author', 'agent'),
    (20, 'test_driver', 'agent'),
    (21, 'judge', 'agent'),
    (22, 'analyst', 'agent'),
    (23, 'solver', 'agent'),
    (24, 'incident_reviewer', 'agent');


INSERT INTO catalog.program_role (id, code, ownership, extension_role_id, template) VALUES
    (25, 'result_collector', 'default', 1, '{"require":[],"steps":[]}'),
    (26, 'result_parser', 'default', 2, '{"format":"preserve","source":"stdout"}'),
    (27, 'report_renderer', 'default', 3,
        '{"title":"AirStrike run report","subtitle":"Run {{run_id}}","accent":"indigo"}'),
    (28, 'recovery_procedure', 'target', 4, '{"max_retries":0,"cases":[]}');



-- Agent definitions

CREATE TABLE agent.definition (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    role_id smallint NOT NULL REFERENCES catalog.program_role ON DELETE RESTRICT,
    data jsonb NOT NULL CHECK (jsonb_typeof(data) = 'object'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    provider text GENERATED ALWAYS AS (data ->> 'provider') STORED NOT NULL CHECK (provider IN ('codex', 'opencode')),
    model text GENERATED ALWAYS AS (data ->> 'model') STORED NOT NULL,
    effort text GENERATED ALWAYS AS (data ->> 'effort') STORED NOT NULL,
    disabled boolean GENERATED ALWAYS AS ((data ->> 'disabled')::boolean) STORED NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, key),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT
);


CREATE FUNCTION agent.project(v specification.revision) RETURNS void
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    INSERT INTO agent.definition (target_id, revision, role_id, data)
    SELECT v.target_id, v.revision, role.id, item
    FROM jsonb_array_elements(v.definition -> 'agents') item
    LEFT JOIN catalog.program_role role ON role.code = item ->> 'role' AND role.ownership = 'agent';
END
$$;

CREATE FUNCTION agent.record_definition() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    PERFORM agent.project(NEW);
    RETURN NULL;
END
$$;

CREATE TRIGGER record_agents AFTER INSERT ON specification.revision
    FOR EACH ROW EXECUTE FUNCTION agent.record_definition();

SELECT access.protect('agent.definition');
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA agent FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT ON catalog.program_role, agent.definition TO airstrike_service;
    END IF;
END
$$;



-- Target-owned Program clones

CREATE TABLE program.definition (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    extension_role_id smallint NOT NULL REFERENCES catalog.extension_role ON DELETE RESTRICT,
    data jsonb NOT NULL CHECK (jsonb_typeof((data ->> 'content')::jsonb) IS NOT DISTINCT FROM 'object'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    active boolean GENERATED ALWAYS AS ((data ->> 'active')::boolean) STORED NOT NULL,
    parent_role_id smallint,
    parent_key text,
    origin_revision integer NOT NULL CHECK (origin_revision BETWEEN 1 AND revision),
    origin_template jsonb NOT NULL CHECK (jsonb_typeof(origin_template) = 'object'),
    origin_digest text NOT NULL CHECK (origin_digest = encode(sha256(convert_to(origin_template::text, 'UTF8')), 'hex')),
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK ((parent_role_id IS NULL) <> (parent_key IS NULL)),
    CHECK (parent_key <> key),
    UNIQUE (target_id, revision, key),
    UNIQUE (target_id, revision, extension_role_id, key),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT,
    FOREIGN KEY (parent_role_id, extension_role_id) REFERENCES catalog.program_role (id, extension_role_id)
        ON DELETE RESTRICT,
    FOREIGN KEY (target_id, revision, extension_role_id, parent_key)
        REFERENCES program.definition (target_id, revision, extension_role_id, key) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, origin_revision, extension_role_id, parent_key)
        REFERENCES program.definition (target_id, revision, extension_role_id, key) ON DELETE RESTRICT
);


-- Parsers are chosen by key on individual steps. All other roles have a single slot.
CREATE UNIQUE INDEX active_program ON program.definition (target_id, revision, extension_role_id)
    WHERE active AND extension_role_id <> 2;

CREATE FUNCTION program.project(v specification.revision) RETURNS void
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    inserted integer;
    reachable integer;
BEGIN
    IF EXISTS (
        SELECT FROM jsonb_array_elements(v.definition -> 'programs') item
        JOIN catalog.program_role r ON r.code = item ->> 'key'
    ) THEN
        RAISE check_violation USING MESSAGE = 'Program key is reserved by AirStrike';
    END IF;
    IF EXISTS (
        SELECT FROM jsonb_array_elements(v.definition -> 'programs') item
        JOIN program.definition prior ON prior.target_id = v.target_id
            AND prior.revision = v.revision - 1 AND prior.key = item ->> 'key'
        WHERE prior.data -> 'parent' IS DISTINCT FROM item -> 'parent'
            OR prior.data -> 'kind' IS DISTINCT FROM item -> 'kind'
    ) THEN
        RAISE check_violation USING MESSAGE = 'A new Program origin requires a new key';
    END IF;

    -- Snapshot the original template once, even if its parent is edited later.
    WITH items AS (
        SELECT item, item ->> 'key' AS key, item ->> 'kind' AS kind,
            CASE WHEN item ->> 'kind' = 'recovery' AND item ->> 'parent' = ''
                THEN 'recovery_procedure' ELSE item ->> 'parent' END AS parent
        FROM jsonb_array_elements(v.definition -> 'programs') item
    ), origins AS (
        SELECT c.item, ext.id AS extension_role_id, r.id AS parent_role_id, p.key AS parent_key,
               coalesce(prior.origin_revision, v.revision) AS origin_revision,
               coalesce(prior.origin_template, r.template, (p.item ->> 'content')::jsonb) AS template
        FROM items c
        LEFT JOIN catalog.extension_role ext ON ext.code = c.kind
        LEFT JOIN catalog.program_role r ON r.code = c.parent
        LEFT JOIN items p ON p.key = c.parent
        LEFT JOIN program.definition prior ON prior.target_id = v.target_id
            AND prior.revision = v.revision - 1 AND prior.key = c.key
    )
    INSERT INTO program.definition (target_id, revision, data, extension_role_id, parent_role_id, parent_key,
                                    origin_revision, origin_template, origin_digest)
    SELECT v.target_id, v.revision, item, extension_role_id, parent_role_id, parent_key,
           origin_revision, template, encode(sha256(convert_to(template::text, 'UTF8')), 'hex')
    FROM origins;
    GET DIAGNOSTICS inserted = ROW_COUNT;

    -- Each clone must descend from a released template of the same kind.
    IF inserted > 0 THEN
        WITH RECURSIVE rooted(key) AS (
            SELECT key FROM program.definition
            WHERE target_id = v.target_id AND revision = v.revision AND parent_role_id IS NOT NULL
            UNION ALL
            SELECT child.key FROM program.definition child JOIN rooted ON child.parent_key = rooted.key
            WHERE child.target_id = v.target_id AND child.revision = v.revision
        )
        SELECT count(*) INTO reachable FROM rooted;
        IF inserted <> reachable THEN
            RAISE check_violation USING MESSAGE = 'Program clone cycle';
        END IF;
    END IF;
    IF EXISTS (
        SELECT FROM jsonb_array_elements(v.definition -> 'cases') c, jsonb_array_elements(c -> 'steps') s
        WHERE s ->> 'parser' NOT IN ('', 'result_parser') AND NOT EXISTS (
            SELECT FROM program.definition p WHERE p.target_id = v.target_id AND p.revision = v.revision
            AND p.extension_role_id = 2 AND p.active AND p.key = s ->> 'parser'
        )
    ) THEN
        RAISE check_violation USING MESSAGE = 'Step requires an active parser in the same revision';
    END IF;
END
$$;

CREATE FUNCTION program.record_definition() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    PERFORM program.project(NEW);
    RETURN NULL;
END
$$;

CREATE TRIGGER record_programs AFTER INSERT ON specification.revision
    FOR EACH ROW EXECUTE FUNCTION program.record_definition();

SELECT access.protect('program.definition');
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA program FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT ON program.definition TO airstrike_service;
    END IF;
END
$$;



-- Validate placement once per launch, after the service has inserted the job batch.
-- Unique assignment keys and the plan FK prevent a job from occupying two slots.
CREATE FUNCTION execution.require_jobs() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    expected integer := jsonb_array_length(NEW.data #> '{plan,assignments}');
BEGIN
    IF jsonb_array_length(NEW.data -> 'jobs') <> expected
        OR (SELECT count(*) FROM execution.job j
            WHERE j.target_id = NEW.target_id AND j.run_id = NEW.id) <> expected
        OR EXISTS (
            SELECT j.id, j.assignment_key FROM execution.job j
            WHERE j.target_id = NEW.target_id AND j.run_id = NEW.id
            EXCEPT
            SELECT (job ->> 'id')::uuid, job ->> 'assignment_key'
            FROM jsonb_array_elements(NEW.data -> 'jobs') job
        )
    THEN
        RAISE check_violation USING MESSAGE = 'Each accepted assignment requires its own matching job';
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER require_jobs AFTER INSERT ON execution.run
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION execution.require_jobs();

-- A verification changes pending_quarantine through the incident record.
-- The original job continues to show that the work was quarantined.
CREATE FUNCTION execution.reject_job_rewrite() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    RAISE check_violation USING MESSAGE = 'Cannot clear a quarantine or reopen a terminal job';
END
$$;

CREATE TRIGGER preserve_job_history AFTER UPDATE ON execution.job
    FOR EACH ROW WHEN (
        (OLD.quarantined AND NOT NEW.quarantined)
        OR (OLD.status IN ('aborted', 'finished', 'blocked', 'error') AND NEW.status <> OLD.status)
    )
    EXECUTE FUNCTION execution.reject_job_rewrite();

REVOKE ALL ON FUNCTION execution.require_jobs(), execution.reject_job_rewrite() FROM PUBLIC;



-- Opt-in Coordinator iterations

CREATE TABLE agent.iteration (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    actor_id uuid NOT NULL DEFAULT access.actor_id(),
    actor_role text NOT NULL DEFAULT access.membership(access.target_id()) CHECK (actor_role IN ('owner', 'operator')),
    message_id uuid NOT NULL,
    run_id uuid NOT NULL,
    target_revision integer NOT NULL CHECK (target_revision > 0),
    grant_digest text NOT NULL CHECK (btrim(grant_digest) <> ''),
    phase text NOT NULL DEFAULT 'waiting' CHECK (phase IN ('waiting', 'reviewing', 'consumed', 'canceled')),
    child_run_id uuid CHECK (child_run_id <> run_id),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    CHECK ((phase = 'consumed') = (child_run_id IS NOT NULL)),
    UNIQUE (target_id, message_id),
    UNIQUE (target_id, run_id),
    UNIQUE (target_id, child_run_id),
    FOREIGN KEY (target_id, actor_id) REFERENCES access.principal_in_target (target_id, principal_id)
        ON DELETE RESTRICT,
    FOREIGN KEY (target_id, message_id) REFERENCES agent.message (target_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, run_id) REFERENCES execution.run (target_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, child_run_id) REFERENCES execution.run (target_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, target_revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT
);


CREATE INDEX pending_iterations ON agent.iteration (target_id, phase, created_at, id)
    WHERE phase IN ('waiting', 'reviewing');

-- The service compares the current grant digest to the immutable stored digest
-- before both review and launch. Cancellation remains possible after interruption.
CREATE FUNCTION agent.guard_iteration() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    original_scope jsonb;
    expected_revision integer := NEW.target_revision;
BEGIN
    IF TG_OP = 'INSERT' THEN
        IF NEW.phase <> 'waiting' THEN
            RAISE check_violation USING MESSAGE = 'Iteration must start in waiting';
        END IF;
    ELSIF OLD.phase IN ('waiting', 'reviewing') AND NEW.phase = 'canceled' THEN
        IF OLD.actor_id IS DISTINCT FROM access.actor_id()
           AND access.membership(OLD.target_id) IS DISTINCT FROM 'owner' THEN
            RAISE insufficient_privilege;
        END IF;
        RETURN NEW;
    ELSIF OLD.phase = 'reviewing' AND NEW.phase = 'consumed' THEN
        expected_revision := NEW.target_revision + 1;
    ELSIF NOT (OLD.phase = 'waiting' AND NEW.phase = 'reviewing') THEN
        RAISE check_violation USING MESSAGE = 'Iteration cannot restart or skip a phase';
    END IF;
    IF NEW.actor_id IS DISTINCT FROM access.actor_id()
        OR NEW.actor_role IS DISTINCT FROM access.membership(NEW.target_id)
    THEN
        RAISE insufficient_privilege;
    END IF;

    SELECT p.data -> 'scope' INTO original_scope
    FROM access.target t
    JOIN agent.message m ON m.target_id = t.id AND m.id = NEW.message_id
    JOIN execution.run r ON r.target_id = t.id AND r.id = NEW.run_id
    JOIN planning.plan p ON p.target_id = t.id AND p.id = r.plan_id
    WHERE t.id = NEW.target_id AND t.revision = expected_revision
        AND m.actor_id = NEW.actor_id AND m.role = 'user' AND m.status = 'running'
        AND r.actor_id = NEW.actor_id AND p.revision = NEW.target_revision
        AND (NEW.phase = 'waiting' OR r.status = 'finished')
    FOR SHARE OF t, m;
    IF NOT FOUND OR jsonb_typeof(original_scope) IS DISTINCT FROM 'object' THEN
        RAISE check_violation USING MESSAGE = 'Iteration request, run or Target revision changed';
    END IF;
    IF NEW.phase = 'consumed' AND NOT EXISTS (
        SELECT FROM execution.run r JOIN planning.plan p ON p.target_id = r.target_id AND p.id = r.plan_id
        WHERE r.target_id = NEW.target_id AND r.id = NEW.child_run_id
            AND r.parent_run_id = NEW.run_id AND r.actor_id = NEW.actor_id
            AND p.revision = expected_revision AND p.data -> 'scope' = original_scope
    ) THEN
        RAISE check_violation USING MESSAGE = 'Child run must retain the original actor, parent and scope';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER guard_iteration BEFORE INSERT OR UPDATE ON agent.iteration
    FOR EACH ROW EXECUTE FUNCTION agent.guard_iteration();

SELECT access.protect('agent.iteration');
CREATE POLICY private_iteration ON agent.iteration AS RESTRICTIVE FOR SELECT
    USING (actor_id = access.actor_id() OR access.membership(target_id) = 'owner');
REVOKE ALL ON FUNCTION agent.guard_iteration() FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT, INSERT ON agent.iteration TO airstrike_service;
        GRANT UPDATE (phase, child_run_id) ON agent.iteration TO airstrike_service;
    END IF;
END
$$;

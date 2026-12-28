-- Existing rows keep their UUIDs, timestamps, row policies and full snapshots.
ALTER TABLE execution.run_revision RENAME TO run_revision_record;

-- Match the names of PostgreSQL's generated constraints on a fresh installation.
DO $$
DECLARE
    label text;
BEGIN
    FOR label IN
        SELECT conname FROM pg_constraint
        WHERE conrelid = 'execution.run_revision_record'::regclass AND starts_with(conname, 'run_revision_')
    LOOP
        EXECUTE format('ALTER TABLE execution.run_revision_record RENAME CONSTRAINT %I TO %I',
            label, replace(label, 'run_revision_', 'run_revision_record_'));
    END LOOP;
END
$$;

ALTER TABLE execution.run_revision_record ADD COLUMN is_delta boolean NOT NULL DEFAULT false,
    ADD CONSTRAINT run_revision_record_delta CHECK (NOT is_delta OR (
        revision > 1 AND revision % 16 <> 1 AND status NOT IN ('aborted', 'finished', 'blocked', 'error')
        AND jsonb_typeof(snapshot -> 'jobs') IS NOT DISTINCT FROM 'object'
        AND jsonb_typeof(snapshot #> '{assessment,cells}') IS NOT DISTINCT FROM 'object'
        AND jsonb_typeof(snapshot #> '{assessment,checks}') IS NOT DISTINCT FROM 'object'
    ));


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

CREATE OR REPLACE FUNCTION execution.record_revision() RETURNS trigger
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

REVOKE ALL ON FUNCTION execution.array_delta(jsonb, jsonb), execution.restore_array(jsonb, jsonb),
    execution.revision_snapshot(uuid, uuid, integer) FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT ON execution.run_revision TO airstrike_service;
        GRANT EXECUTE ON FUNCTION execution.restore_array(jsonb, jsonb),
            execution.revision_snapshot(uuid, uuid, integer) TO airstrike_service;
    END IF;
END
$$;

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

-- The plan stays in planning.plan. The history keeps the remaining Run fields,
-- including job, trial, attempt and assessment state at each revision.
CREATE TABLE execution.run_revision (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    run_id uuid NOT NULL,
    revision integer NOT NULL,
    actor_id uuid NOT NULL,
    status text NOT NULL,
    snapshot jsonb NOT NULL CHECK (jsonb_typeof(snapshot) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, run_id, revision),
    FOREIGN KEY (target_id, run_id) REFERENCES execution.run (target_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, actor_id) REFERENCES access.principal_in_target (target_id, principal_id)
        ON DELETE RESTRICT
);


CREATE FUNCTION execution.record_revision() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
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
    INSERT INTO execution.run_revision (target_id, run_id, revision, actor_id, status, snapshot)
    VALUES (NEW.target_id, NEW.id, NEW.revision, access.actor_id(), NEW.status, NEW.data - 'plan');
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
SELECT access.protect('execution.run_revision');
SELECT access.protect('execution.job');
SELECT access.protect('execution.trial');
SELECT access.protect('execution.attempt');
SELECT access.protect('execution.lease');

REVOKE ALL ON ALL FUNCTIONS IN SCHEMA planning, execution FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT ON planning.assignment, planning.obligation, execution.run_revision TO airstrike_service;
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

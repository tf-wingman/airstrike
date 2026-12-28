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
    UNIQUE (target_id, id),
    UNIQUE (target_id, storage_key),
    FOREIGN KEY (target_id, run_id) REFERENCES execution.run (target_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, run_id, job_id) REFERENCES execution.job (target_id, run_id, id) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, run_id, job_id, attempt_id) REFERENCES execution.attempt (target_id, run_id, job_id, id)
        ON DELETE RESTRICT
);


CREATE INDEX run_objects ON evidence.object_version (target_id, run_id, job_id, attempt_id);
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

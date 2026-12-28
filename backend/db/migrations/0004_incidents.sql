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

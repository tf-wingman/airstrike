-- A checkpoint ties one running user request to one first run and at most one child.
ALTER TABLE agent.message ADD CONSTRAINT message_target_id UNIQUE (target_id, id);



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

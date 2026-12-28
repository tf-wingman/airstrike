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

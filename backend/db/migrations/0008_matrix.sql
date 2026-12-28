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

-- Populate projections before enabling policies.
ALTER TABLE specification.revision NO FORCE ROW LEVEL SECURITY;
SELECT specification.project_matrix(v) FROM specification.revision v;
ALTER TABLE specification.revision FORCE ROW LEVEL SECURITY;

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

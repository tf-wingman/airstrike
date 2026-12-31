DROP INDEX testing.result_per_case_and_host;

CREATE UNIQUE INDEX result_per_resource
    ON testing.result (run_id, (test->>'key'), (host->>'key'), (coalesce(test->'resource'->>'key', '')));


CREATE TABLE testing.resource_setting (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_key text NOT NULL,
    host_key text NOT NULL,
    resource_key text NOT NULL,
    enabled boolean NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_key, host_key, resource_key)
);


CREATE TABLE testing.case_revision (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_key text NOT NULL,
    case_key text NOT NULL,
    version integer NOT NULL CHECK (version > 0),
    program jsonb NOT NULL CHECK (jsonb_typeof(program) = 'object' AND program ?& ARRAY['name', 'method', 'tool', 'inputs', 'checks']),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_key, case_key, version)
);


-- A decision applies only to the recorded observation, never a future run.
CREATE TABLE testing.review (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    result_id uuid NOT NULL REFERENCES testing.result ON DELETE RESTRICT,
    diagnosis text NOT NULL CHECK (diagnosis IN ('product', 'test', 'environment', 'unknown')),
    decision text NOT NULL CHECK (decision IN ('accept', 'defer', 'investigate')),
    reason text NOT NULL CHECK (length(trim(reason)) BETWEEN 1 AND 1000),
    created_at timestamptz NOT NULL DEFAULT now()
);


CREATE INDEX latest_review ON testing.review (result_id, id DESC);

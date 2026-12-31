-- Testing

CREATE SCHEMA testing;

CREATE TABLE testing.method_setting (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_key text NOT NULL,
    method_key text NOT NULL,
    enabled boolean NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_key, method_key)
);


CREATE TABLE testing.case_setting (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_key text NOT NULL,
    case_key text NOT NULL,
    active boolean NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_key, case_key)
);


CREATE TABLE testing.run (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_key text NOT NULL,
    request_id uuid NOT NULL,
    selection jsonb NOT NULL CHECK (jsonb_typeof(selection) = 'object'),
    started_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    finished_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_key, request_id)
);


CREATE UNIQUE INDEX one_live_run_per_target
    ON testing.run (target_key) WHERE finished_at IS NULL;

CREATE INDEX run_history
    ON testing.run (target_key, started_at DESC);


-- Each row preserves the case definition and host accepted at launch.
CREATE TABLE testing.result (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    run_id uuid NOT NULL REFERENCES testing.run ON DELETE RESTRICT,
    test jsonb NOT NULL CHECK (jsonb_typeof(test) = 'object' AND test ? 'key'),
    host jsonb NOT NULL CHECK (jsonb_typeof(host) = 'object' AND host ? 'key'),
    status text NOT NULL DEFAULT 'queued'
        CHECK (status IN ('queued', 'running', 'passed', 'failed', 'blocked')),
    summary text NOT NULL DEFAULT '',
    evidence text NOT NULL DEFAULT '',
    revision text NOT NULL DEFAULT '',
    duration_ms bigint CHECK (duration_ms >= 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    CHECK ((status IN ('queued', 'running')) = (duration_ms IS NULL))
);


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

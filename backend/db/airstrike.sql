-- Local user and product workspace

CREATE SCHEMA workspace;

-- Workflow gates govern agent assignments only. Execution always needs a user or a schedule.
CREATE TABLE workspace.account (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    name text NOT NULL UNIQUE CHECK (length(btrim(name)) BETWEEN 1 AND 128),
    theme text NOT NULL DEFAULT 'material-light' CHECK (theme IN (
        'material-light', 'material-dark', 'monokai-light',
        'monokai-dark', 'solarized-light', 'solarized-dark'
    )),
    understand boolean NOT NULL DEFAULT true,
    inspect boolean NOT NULL DEFAULT true,
    scope boolean NOT NULL DEFAULT true,
    describe boolean NOT NULL DEFAULT true,
    implement boolean NOT NULL DEFAULT true,
    maintain boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);


-- One test workspace belongs to one project. Several projects can read the same source.
CREATE TABLE workspace.project (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    account_id uuid NOT NULL REFERENCES workspace.account(id) ON DELETE RESTRICT,
    name text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 128),
    source_path text NOT NULL,
    test_path text NOT NULL UNIQUE CHECK (test_path <> '' AND test_path <> source_path),
    inputs jsonb NOT NULL CHECK (jsonb_typeof(inputs) = 'array'),
    included_paths text[] NOT NULL,
    excluded_paths text[] NOT NULL,
    inspect_tests boolean NOT NULL,
    targets text[] NOT NULL,
    max_cases integer NOT NULL CHECK (max_cases BETWEEN 1 AND 100000),
    max_agent_turns integer NOT NULL CHECK (max_agent_turns BETWEEN 1 AND 100000),
    parallel integer NOT NULL CHECK (parallel BETWEEN 1 AND 32),
    timeout_secs integer NOT NULL CHECK (timeout_secs BETWEEN 1 AND 31536000),
    runner_secs integer NOT NULL CHECK (runner_secs BETWEEN 1 AND 31536000),
    max_bytes integer NOT NULL CHECK (max_bytes BETWEEN 1024 AND 67108864),
    notes text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    CHECK (source_path <> '' OR jsonb_array_length(inputs) > 0),
    UNIQUE (account_id, name)
);



-- Review decisions

CREATE SCHEMA review;

-- A decision identifies one immutable design and the exact Git snapshot reviewed.
CREATE TABLE review.acceptance (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    project_id uuid NOT NULL REFERENCES workspace.project(id) ON DELETE RESTRICT,
    account_id uuid NOT NULL REFERENCES workspace.account(id) ON DELETE RESTRICT,
    case_id text NOT NULL CHECK (case_id ~ '^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$'),
    case_revision bigint NOT NULL CHECK (case_revision BETWEEN 1 AND 4294967295),
    test_revision text NOT NULL CHECK (test_revision ~ '^[a-f0-9]{40}$'),
    design_digest bytea NOT NULL CHECK (octet_length(design_digest) = 32),
    reason text NOT NULL CHECK (length(btrim(reason)) > 0),
    accepted_at timestamptz NOT NULL DEFAULT now(),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, case_id, case_revision, design_digest)
);



-- Coordinator conversations

CREATE SCHEMA coordinator;

-- One request on one user's product. Keep the proposal separate from its Git revision.
CREATE TABLE coordinator.turn (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    project_id uuid NOT NULL REFERENCES workspace.project(id) ON DELETE RESTRICT,
    account_id uuid NOT NULL REFERENCES workspace.account(id) ON DELETE RESTRICT,
    request_id uuid NOT NULL,
    request_digest bytea NOT NULL CHECK (octet_length(request_digest) = 32),
    page text NOT NULL CHECK (page IN ('plan', 'suites', 'runs')),
    context jsonb NOT NULL CHECK (jsonb_typeof(context) = 'object'),
    message text NOT NULL CHECK (length(message) > 0),
    base_revision text NOT NULL,
    status text NOT NULL CHECK (status IN (
        'pending', 'answered', 'proposed', 'confirmation', 'applied',
        'conflict', 'failed', 'cancelled'
    )),
    reply text NOT NULL DEFAULT '',
    path text NOT NULL DEFAULT '',
    changes jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(changes) = 'array'),
    proposal jsonb CHECK (jsonb_typeof(proposal) = 'object'),
    saved_revision text,
    model text,
    thread_id text,
    turn_id text,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (project_id, account_id, request_id),
    CHECK ((status = 'applied') = (saved_revision IS NOT NULL)),
    CHECK (status NOT IN ('proposed', 'confirmation', 'applied') OR
        (proposal IS NOT NULL AND path <> '' AND jsonb_array_length(changes) > 0))
);


CREATE INDEX turn_conversation ON coordinator.turn (project_id, account_id, created_at, id);



-- Recurring test campaigns

CREATE SCHEMA scheduling;

-- One user-defined schedule. A short lease protects each due occurrence during startup.
CREATE TABLE scheduling.schedule (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    project_id uuid NOT NULL REFERENCES workspace.project(id) ON DELETE RESTRICT,
    account_id uuid NOT NULL REFERENCES workspace.account(id) ON DELETE RESTRICT,
    name text NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 128),
    selection jsonb NOT NULL CHECK (
        jsonb_typeof(selection) = 'object'
        AND selection ?& ARRAY['purpose', 'targets', 'selected']
        AND selection->>'purpose' IN ('pr', 'merge', 'broader', 'release')
        AND jsonb_typeof(selection->'purpose') = 'string'
        AND jsonb_typeof(selection->'targets') = 'array'
        AND jsonb_array_length(selection->'targets') > 0
        AND jsonb_typeof(selection->'selected') = 'array'
        AND jsonb_array_length(selection->'selected') > 0
    ),
    cron text NOT NULL CHECK (length(cron) BETWEEN 9 AND 256),
    timezone text NOT NULL CHECK (length(timezone) BETWEEN 1 AND 128),
    enabled boolean NOT NULL,
    next_run timestamptz,
    lease_until timestamptz,
    last_error text NOT NULL DEFAULT '',
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    deleted_at timestamptz,
    CHECK (enabled = (next_run IS NOT NULL)),
    CHECK (enabled OR lease_until IS NULL),
    CHECK (deleted_at IS NULL OR NOT enabled)
);


CREATE INDEX schedule_by_project ON scheduling.schedule (account_id, project_id, id)
    WHERE deleted_at IS NULL;


CREATE INDEX schedule_due ON scheduling.schedule (account_id, next_run, id)
    WHERE enabled;



-- Campaign execution

CREATE SCHEMA execution;

-- Each run freezes the authorized selection, build, limits, plan and review state.
CREATE TABLE execution.run (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    project_id uuid NOT NULL REFERENCES workspace.project(id) ON DELETE RESTRICT,
    account_id uuid NOT NULL REFERENCES workspace.account(id) ON DELETE RESTRICT,
    schedule_id uuid REFERENCES scheduling.schedule(id) ON DELETE RESTRICT,
    due_at timestamptz,
    request_id uuid,
    trigger_name text NOT NULL CHECK (trigger_name <> ''),
    source_revision text NOT NULL,
    test_revision text NOT NULL CHECK (test_revision ~ '^[0-9a-f]{40}$'),
    selection jsonb NOT NULL CHECK (
        jsonb_typeof(selection) = 'object'
        AND selection ?& ARRAY['purpose', 'targets', 'selected']
        AND selection->>'purpose' IN ('pr', 'merge', 'broader', 'release')
        AND jsonb_typeof(selection->'purpose') = 'string'
        AND jsonb_typeof(selection->'targets') = 'array'
        AND jsonb_array_length(selection->'targets') > 0
        AND jsonb_typeof(selection->'selected') = 'array'
        AND jsonb_array_length(selection->'selected') > 0
    ),
    frozen jsonb NOT NULL CHECK (
        jsonb_typeof(frozen) = 'object'
        AND frozen ?& ARRAY['campaign', 'meta', 'template']
        AND jsonb_typeof(frozen->'campaign'->'targets') = 'array'
    ),
    status text NOT NULL CHECK (status IN ('queued','running','paused','stopping','stopped','completed','interrupted','failed')),
    progress jsonb CHECK (jsonb_typeof(progress) = 'object'),
    generation integer NOT NULL DEFAULT 0 CHECK (generation >= 0),
    error text NOT NULL DEFAULT '',
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    stop_requested_at timestamptz,
    CHECK ((schedule_id IS NULL) = (due_at IS NULL)),
    CHECK (schedule_id IS NULL OR request_id IS NULL),
    UNIQUE (account_id, project_id, request_id),
    UNIQUE (schedule_id, due_at)
);


CREATE INDEX run_by_project ON execution.run (account_id, project_id, created_at DESC);


-- A retry or manual observation appends a snapshot. Event logs remain in the test workspace.
CREATE TABLE execution.report (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    run_id uuid NOT NULL REFERENCES execution.run(id) ON DELETE RESTRICT,
    generation integer NOT NULL CHECK (generation > 0),
    counts jsonb NOT NULL CHECK (jsonb_typeof(counts) = 'object'),
    result jsonb NOT NULL CHECK (
        jsonb_typeof(result) = 'object'
        AND result ?& ARRAY['results', 'events']
        AND jsonb_typeof(result->'results') = 'array'
        AND result->'events' = '[]'::jsonb
    ),
    summary_md text NOT NULL,
    summary_html text NOT NULL,
    report_md text NOT NULL,
    report_html text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    parser_revision text NOT NULL CHECK (parser_revision <> ''),
    UNIQUE (run_id, generation)
);


-- Only the identity and integrity of each raw file belong in the database.
CREATE TABLE execution.evidence (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    run_id uuid NOT NULL REFERENCES execution.run(id) ON DELETE RESTRICT,
    path text NOT NULL CHECK (path <> ''),
    byte_count bigint NOT NULL CHECK (byte_count >= 0),
    sha256 bytea NOT NULL CHECK (octet_length(sha256) = 32),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (run_id, path)
);



-- Product assessment and design

CREATE SCHEMA planning;

-- Each assessment freezes the permitted product inputs and the initial test revision.
CREATE TABLE planning.workflow (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    account_id uuid NOT NULL REFERENCES workspace.account(id) ON DELETE RESTRICT,
    project_id uuid NOT NULL REFERENCES workspace.project(id) ON DELETE RESTRICT,
    request_id uuid,
    instruction text NOT NULL,
    settings jsonb NOT NULL CHECK (
        jsonb_typeof(settings) = 'object'
        AND settings ?& ARRAY['name', 'targets', 'inspect_tests', 'budget']
        AND jsonb_typeof(settings->'budget') = 'object'
    ),
    targets jsonb NOT NULL CHECK (jsonb_typeof(targets) = 'array'),
    source_revision text NOT NULL,
    base text NOT NULL CHECK (base ~ '^[a-f0-9]{40}$'),
    head text NOT NULL CHECK (head ~ '^[a-f0-9]{40}$'),
    status text NOT NULL CHECK (status IN ('running','waiting','stopped','failed','completed')),
    turns integer NOT NULL DEFAULT 0 CHECK (turns >= 0),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (account_id, project_id, request_id)
);


CREATE INDEX workflow_by_project ON planning.workflow (account_id, project_id, created_at DESC, id DESC);


CREATE UNIQUE INDEX workflow_active ON planning.workflow (project_id) WHERE status = 'running';


-- A retry creates a new assignment. Completed and superseded assignments retain their revisions.
CREATE TABLE planning.stage (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    workflow_id uuid NOT NULL REFERENCES planning.workflow(id) ON DELETE RESTRICT,
    stage text NOT NULL CHECK (stage IN ('understand','inspect','scope','describe','implement','maintain')),
    attempt integer NOT NULL CHECK (attempt > 0),
    run_id uuid REFERENCES execution.run(id) ON DELETE RESTRICT,
    status text NOT NULL CHECK (status IN ('pending','running','waiting','stopped','failed','completed','skipped')),
    instruction text NOT NULL,
    base text NOT NULL CHECK (base = '' OR base ~ '^[a-f0-9]{40}$'),
    revision text NOT NULL CHECK (revision = '' OR revision ~ '^[a-f0-9]{40}$'),
    allowance integer NOT NULL DEFAULT 0 CHECK (allowance >= 0),
    spent integer NOT NULL DEFAULT 0 CHECK (spent >= 0 AND spent <= allowance),
    completed bigint NOT NULL DEFAULT 0 CHECK (completed >= 0),
    total bigint NOT NULL DEFAULT 0 CHECK (total >= 0),
    message text NOT NULL,
    gaps jsonb NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(gaps) = 'array'),
    active_turns text[] NOT NULL DEFAULT '{}',
    pending_write jsonb CHECK (jsonb_typeof(pending_write) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    CHECK (stage = 'maintain' OR run_id IS NULL),
    UNIQUE (workflow_id, stage, attempt)
);


-- The append-only event history links each Codex turn and control to one assignment.
CREATE TABLE planning.event (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    stage_id uuid NOT NULL REFERENCES planning.stage(id) ON DELETE RESTRICT,
    kind text NOT NULL CHECK (kind <> ''),
    detail jsonb NOT NULL CHECK (jsonb_typeof(detail) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now()
);


CREATE INDEX workflow_events ON planning.event (stage_id, created_at, id);

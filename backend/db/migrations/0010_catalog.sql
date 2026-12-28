-- Published Program roles

-- Stable IDs reserve release-owned keys. Only extension roles expose editable templates.
-- Keep these seeds aligned with defaults/programs.json and the release parity test.
CREATE TABLE catalog.program_role (
    id smallint PRIMARY KEY,
    code text NOT NULL UNIQUE,
    ownership text NOT NULL CHECK (ownership IN ('core', 'default', 'target', 'agent')),
    extension_role_id smallint UNIQUE REFERENCES catalog.extension_role ON DELETE RESTRICT,
    template jsonb,
    CHECK (extension_role_id IS NULL OR ownership IN ('default', 'target')),
    CHECK ((extension_role_id IS NULL AND template IS NULL)
        OR (extension_role_id IS NOT NULL AND jsonb_typeof(template) IS NOT DISTINCT FROM 'object')),
    UNIQUE (id, extension_role_id)
);


INSERT INTO catalog.program_role (id, code, ownership) VALUES
    (1, 'access_controller', 'core'),
    (2, 'resource_registrar', 'core'),
    (3, 'plan_compiler', 'core'),
    (4, 'test_executor', 'core'),
    (5, 'scheduler', 'core'),
    (6, 'resource_allocator', 'core'),
    (7, 'build_worker', 'core'),
    (8, 'environment_manager', 'core'),
    (9, 'case_runner', 'core'),
    (10, 'recovery_controller', 'core'),
    (11, 'evidence_recorder', 'core'),
    (12, 'results_coordinator', 'core'),
    (13, 'evaluator', 'core'),
    (14, 'scripted_test_case', 'target'),
    (15, 'coordinator', 'agent'),
    (16, 'discovery', 'agent'),
    (17, 'specification', 'agent'),
    (18, 'case_author', 'agent'),
    (19, 'program_author', 'agent'),
    (20, 'test_driver', 'agent'),
    (21, 'judge', 'agent'),
    (22, 'analyst', 'agent'),
    (23, 'solver', 'agent'),
    (24, 'incident_reviewer', 'agent');


INSERT INTO catalog.program_role (id, code, ownership, extension_role_id, template) VALUES
    (25, 'result_collector', 'default', 1, '{"require":[],"steps":[]}'),
    (26, 'result_parser', 'default', 2, '{"format":"preserve","source":"stdout"}'),
    (27, 'report_renderer', 'default', 3,
        '{"title":"AirStrike run report","subtitle":"Run {{run_id}}","accent":"indigo"}'),
    (28, 'recovery_procedure', 'target', 4, '{"max_retries":0,"cases":[]}');



-- Agent definitions

CREATE TABLE agent.definition (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    role_id smallint NOT NULL REFERENCES catalog.program_role ON DELETE RESTRICT,
    data jsonb NOT NULL CHECK (jsonb_typeof(data) = 'object'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    provider text GENERATED ALWAYS AS (data ->> 'provider') STORED NOT NULL CHECK (provider IN ('codex', 'opencode')),
    model text GENERATED ALWAYS AS (data ->> 'model') STORED NOT NULL,
    effort text GENERATED ALWAYS AS (data ->> 'effort') STORED NOT NULL,
    disabled boolean GENERATED ALWAYS AS ((data ->> 'disabled')::boolean) STORED NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, key),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT
);


CREATE FUNCTION agent.project(v specification.revision) RETURNS void
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    INSERT INTO agent.definition (target_id, revision, role_id, data)
    SELECT v.target_id, v.revision, role.id, item
    FROM jsonb_array_elements(v.definition -> 'agents') item
    LEFT JOIN catalog.program_role role ON role.code = item ->> 'role' AND role.ownership = 'agent';
END
$$;

CREATE FUNCTION agent.record_definition() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    PERFORM agent.project(NEW);
    RETURN NULL;
END
$$;

-- Populate projections before enabling policies.
ALTER TABLE specification.revision NO FORCE ROW LEVEL SECURITY;
SELECT agent.project(v) FROM specification.revision v;
ALTER TABLE specification.revision FORCE ROW LEVEL SECURITY;

CREATE TRIGGER record_agents AFTER INSERT ON specification.revision
    FOR EACH ROW EXECUTE FUNCTION agent.record_definition();

SELECT access.protect('agent.definition');
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA agent FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT ON catalog.program_role, agent.definition TO airstrike_service;
    END IF;
END
$$;

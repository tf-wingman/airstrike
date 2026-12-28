-- Inventory projections

CREATE TABLE inventory.host (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    data jsonb NOT NULL CHECK (jsonb_typeof(data) = 'object'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    binding text GENERATED ALWAYS AS (nullif(data ->> 'binding', '')) STORED,
    transport text GENERATED ALWAYS AS (data ->> 'transport') STORED NOT NULL CHECK (transport IN ('local', 'ssh')),
    platform text GENERATED ALWAYS AS (data ->> 'platform') STORED NOT NULL,
    architecture text GENERATED ALWAYS AS (data ->> 'architecture') STORED NOT NULL,
    parallelism bigint GENERATED ALWAYS AS ((data ->> 'parallelism')::bigint) STORED NOT NULL CHECK (parallelism >= 0),
    disabled boolean GENERATED ALWAYS AS ((data ->> 'disabled')::boolean) STORED NOT NULL,
    build boolean GENERATED ALWAYS AS ((data ->> 'build')::boolean) STORED NOT NULL,
    test boolean GENERATED ALWAYS AS ((data ->> 'test')::boolean) STORED NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, key),
    UNIQUE (target_id, revision, binding),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT
);


CREATE TABLE inventory.resource (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    data jsonb NOT NULL CHECK (jsonb_typeof(data) = 'object'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    kind text GENERATED ALWAYS AS (data ->> 'kind') STORED NOT NULL,
    capacity bigint GENERATED ALWAYS AS ((data ->> 'capacity')::bigint) STORED NOT NULL CHECK (capacity >= 0),
    unit text GENERATED ALWAYS AS (data ->> 'unit') STORED NOT NULL,
    disabled boolean GENERATED ALWAYS AS ((data ->> 'disabled')::boolean) STORED NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, key),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT
);


-- No relationship rows means a Target-wide resource.
CREATE TABLE inventory.resource_in_host (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    resource_key text NOT NULL,
    host_key text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, revision, resource_key, host_key),
    FOREIGN KEY (target_id, revision, resource_key) REFERENCES inventory.resource (target_id, revision, key)
        ON DELETE RESTRICT,
    FOREIGN KEY (target_id, revision, host_key) REFERENCES inventory.host (target_id, revision, key)
        ON DELETE RESTRICT
);


CREATE FUNCTION inventory.project(v specification.revision) RETURNS void
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    INSERT INTO inventory.host (target_id, revision, data)
    SELECT v.target_id, v.revision, value FROM jsonb_array_elements(v.definition -> 'hosts');
    INSERT INTO inventory.resource (target_id, revision, data)
    SELECT v.target_id, v.revision, value FROM jsonb_array_elements(v.definition -> 'resources');
    INSERT INTO inventory.resource_in_host (target_id, revision, resource_key, host_key)
    SELECT v.target_id, v.revision, resource ->> 'key', host_key
    FROM jsonb_array_elements(v.definition -> 'resources') AS resource,
        jsonb_array_elements_text(resource -> 'hosts') AS host_key;
END
$$;

CREATE FUNCTION inventory.record_revision() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF access.membership(NEW.target_id) IS DISTINCT FROM 'owner' AND NOT EXISTS (
        SELECT FROM specification.revision prior WHERE prior.target_id = NEW.target_id
        AND prior.revision = NEW.revision - 1 AND prior.definition -> 'hosts' = NEW.definition -> 'hosts'
        AND prior.definition -> 'resources' = NEW.definition -> 'resources'
    ) THEN
        RAISE insufficient_privilege;
    END IF;
    PERFORM inventory.project(NEW);
    RETURN NULL;
END
$$;

-- Populate projections before enabling policies. Only the migration owner can
-- read across all historical definitions during this transaction.
ALTER TABLE specification.revision NO FORCE ROW LEVEL SECURITY;
SELECT inventory.project(v) FROM specification.revision v;
ALTER TABLE specification.revision FORCE ROW LEVEL SECURITY;

CREATE TRIGGER record_inventory AFTER INSERT ON specification.revision
    FOR EACH ROW EXECUTE FUNCTION inventory.record_revision();

SELECT access.protect('inventory.host');
SELECT access.protect('inventory.resource');
SELECT access.protect('inventory.resource_in_host');
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA inventory FROM PUBLIC;
DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT ON inventory.host, inventory.resource, inventory.resource_in_host TO airstrike_service;
    END IF;
END
$$;

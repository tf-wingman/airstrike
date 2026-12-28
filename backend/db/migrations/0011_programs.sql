-- Target-owned Program clones

CREATE TABLE program.definition (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    revision integer NOT NULL,
    extension_role_id smallint NOT NULL REFERENCES catalog.extension_role ON DELETE RESTRICT,
    data jsonb NOT NULL CHECK (jsonb_typeof((data ->> 'content')::jsonb) IS NOT DISTINCT FROM 'object'),
    key text GENERATED ALWAYS AS (data ->> 'key') STORED NOT NULL CHECK (key <> ''),
    active boolean GENERATED ALWAYS AS ((data ->> 'active')::boolean) STORED NOT NULL,
    parent_role_id smallint,
    parent_key text,
    origin_revision integer NOT NULL CHECK (origin_revision BETWEEN 1 AND revision),
    origin_template jsonb NOT NULL CHECK (jsonb_typeof(origin_template) = 'object'),
    origin_digest text NOT NULL CHECK (origin_digest = encode(sha256(convert_to(origin_template::text, 'UTF8')), 'hex')),
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK ((parent_role_id IS NULL) <> (parent_key IS NULL)),
    CHECK (parent_key <> key),
    UNIQUE (target_id, revision, key),
    UNIQUE (target_id, revision, extension_role_id, key),
    FOREIGN KEY (target_id, revision) REFERENCES specification.revision (target_id, revision) ON DELETE RESTRICT,
    FOREIGN KEY (parent_role_id, extension_role_id) REFERENCES catalog.program_role (id, extension_role_id)
        ON DELETE RESTRICT,
    FOREIGN KEY (target_id, revision, extension_role_id, parent_key)
        REFERENCES program.definition (target_id, revision, extension_role_id, key) ON DELETE RESTRICT,
    FOREIGN KEY (target_id, origin_revision, extension_role_id, parent_key)
        REFERENCES program.definition (target_id, revision, extension_role_id, key) ON DELETE RESTRICT
);


-- Parsers are chosen by key on individual steps. All other roles have a single slot.
CREATE UNIQUE INDEX active_program ON program.definition (target_id, revision, extension_role_id)
    WHERE active AND extension_role_id <> 2;

CREATE FUNCTION program.project(v specification.revision) RETURNS void
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    inserted integer;
    reachable integer;
BEGIN
    IF EXISTS (
        SELECT FROM jsonb_array_elements(v.definition -> 'programs') item
        JOIN catalog.program_role r ON r.code = item ->> 'key'
    ) THEN
        RAISE check_violation USING MESSAGE = 'Program key is reserved by AirStrike';
    END IF;
    IF EXISTS (
        SELECT FROM jsonb_array_elements(v.definition -> 'programs') item
        JOIN program.definition prior ON prior.target_id = v.target_id
            AND prior.revision = v.revision - 1 AND prior.key = item ->> 'key'
        WHERE prior.data -> 'parent' IS DISTINCT FROM item -> 'parent'
            OR prior.data -> 'kind' IS DISTINCT FROM item -> 'kind'
    ) THEN
        RAISE check_violation USING MESSAGE = 'A new Program origin requires a new key';
    END IF;

    -- Snapshot the original template once, even if its parent is edited later.
    WITH items AS (
        SELECT item, item ->> 'key' AS key, item ->> 'kind' AS kind,
            CASE WHEN item ->> 'kind' = 'recovery' AND item ->> 'parent' = ''
                THEN 'recovery_procedure' ELSE item ->> 'parent' END AS parent
        FROM jsonb_array_elements(v.definition -> 'programs') item
    ), origins AS (
        SELECT c.item, ext.id AS extension_role_id, r.id AS parent_role_id, p.key AS parent_key,
               coalesce(prior.origin_revision, v.revision) AS origin_revision,
               coalesce(prior.origin_template, r.template, (p.item ->> 'content')::jsonb) AS template
        FROM items c
        LEFT JOIN catalog.extension_role ext ON ext.code = c.kind
        LEFT JOIN catalog.program_role r ON r.code = c.parent
        LEFT JOIN items p ON p.key = c.parent
        LEFT JOIN program.definition prior ON prior.target_id = v.target_id
            AND prior.revision = v.revision - 1 AND prior.key = c.key
    )
    INSERT INTO program.definition (target_id, revision, data, extension_role_id, parent_role_id, parent_key,
                                    origin_revision, origin_template, origin_digest)
    SELECT v.target_id, v.revision, item, extension_role_id, parent_role_id, parent_key,
           origin_revision, template, encode(sha256(convert_to(template::text, 'UTF8')), 'hex')
    FROM origins;
    GET DIAGNOSTICS inserted = ROW_COUNT;

    -- Each clone must descend from a released template of the same kind.
    IF inserted > 0 THEN
        WITH RECURSIVE rooted(key) AS (
            SELECT key FROM program.definition
            WHERE target_id = v.target_id AND revision = v.revision AND parent_role_id IS NOT NULL
            UNION ALL
            SELECT child.key FROM program.definition child JOIN rooted ON child.parent_key = rooted.key
            WHERE child.target_id = v.target_id AND child.revision = v.revision
        )
        SELECT count(*) INTO reachable FROM rooted;
        IF inserted <> reachable THEN
            RAISE check_violation USING MESSAGE = 'Program clone cycle';
        END IF;
    END IF;
    IF EXISTS (
        SELECT FROM jsonb_array_elements(v.definition -> 'cases') c, jsonb_array_elements(c -> 'steps') s
        WHERE s ->> 'parser' NOT IN ('', 'result_parser') AND NOT EXISTS (
            SELECT FROM program.definition p WHERE p.target_id = v.target_id AND p.revision = v.revision
            AND p.extension_role_id = 2 AND p.active AND p.key = s ->> 'parser'
        )
    ) THEN
        RAISE check_violation USING MESSAGE = 'Step requires an active parser in the same revision';
    END IF;
END
$$;

CREATE FUNCTION program.record_definition() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    PERFORM program.project(NEW);
    RETURN NULL;
END
$$;

-- Preserve the original parent from the first revision of each clone.
ALTER TABLE specification.revision NO FORCE ROW LEVEL SECURITY;
DO $$
DECLARE
    v specification.revision;
BEGIN
    FOR v IN SELECT * FROM specification.revision ORDER BY target_id, revision LOOP
        PERFORM program.project(v);
    END LOOP;
END
$$;
ALTER TABLE specification.revision FORCE ROW LEVEL SECURITY;

CREATE TRIGGER record_programs AFTER INSERT ON specification.revision
    FOR EACH ROW EXECUTE FUNCTION program.record_definition();

SELECT access.protect('program.definition');
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA program FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT ON program.definition TO airstrike_service;
    END IF;
END
$$;

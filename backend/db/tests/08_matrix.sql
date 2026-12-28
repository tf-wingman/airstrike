BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';

INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
SELECT target_id, 2, actor_id, 'Matrix', 'new', definition || '{
    "dimensions":[{"key":"color","name":"Color","values":["red","green"]}],
    "exclusions":[{"key":"omit","when":{"color":["green"]},"reason":"unsupported","invalid":false}],
    "actions":[{"key":"open","name":"Open","origin":"manual"},{"key":"close","name":"Close","origin":"manual"}],
    "behaviors":[{"key":"visible","action":"open","expectation":"allow","critical":true,"origin":"inferred"}],
    "cases":[{"key":"demo","trials":0,"min_pass":0,"disabled":false,"steps":[
        {"key":"first","action":"open","task":{"kind":"echo"},"behaviors":["visible"],"timeout_ms":1000}
    ]}],
    "campaigns":[{"key":"happy","policy":"exhaustive","retired":false,"cases":["demo"],"behaviors":["visible"]}]
}'::jsonb FROM specification.revision WHERE revision = 1;
UPDATE access.target SET revision = 2;
SET CONSTRAINTS ALL IMMEDIATE;

DO $$
BEGIN
    ASSERT (SELECT ordinal = 1 AND task_kind = 'echo' FROM specification.step);
    ASSERT (SELECT behavior_key = 'visible' FROM specification.behavior_in_step);
    ASSERT (SELECT case_key = 'demo' FROM planning.test_case_in_campaign);
    ASSERT (SELECT behavior_key = 'visible' FROM planning.behavior_in_campaign);
    ASSERT NOT has_table_privilege('specification.action', 'INSERT');
    SET CONSTRAINTS ALL DEFERRED;
    BEGIN
        INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
        SELECT target_id, 3, actor_id, 'Broken action', 'bad',
            jsonb_set(definition, '{cases,0,steps,0,action}', '"close"')
        FROM specification.revision WHERE revision = 2;
        RAISE EXCEPTION 'Used a behavior from a different action';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
    ASSERT NOT EXISTS (SELECT FROM specification.action WHERE revision = 3);
END
$$;
ROLLBACK;

-- Create a real baseline row before adding metadata history and typed projections.
BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000004';
SELECT access.bootstrap_principal(access.actor_id(), 'Dev');
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000014';
SELECT access.create_target(access.target_id(), 'Legacy', 'source', '{}');
INSERT INTO specification.revision (target_id, revision, actor_id, reason, digest, definition)
VALUES (access.target_id(), 1, access.actor_id(), 'Create', 'legacy',
    '{
      "hosts":[{"key":"local","binding":"main","transport":"local","platform":"linux","architecture":"x86_64",
                "parallelism":2,"build":true,"test":true,"disabled":false}],
      "resources":[{"key":"cpu","kind":"compute","capacity":4,"unit":"cores","hosts":["local"],"disabled":false}],
      "dimensions":[],"exclusions":[],"actions":[],"behaviors":[],"cases":[],"campaigns":[],"agents":[],"programs":[]
    }');


UPDATE access.target SET revision = 1;
COMMIT;

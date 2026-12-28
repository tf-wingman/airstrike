-- This writer commits after the other owner has taken a repeatable-read snapshot.
BEGIN;
SET LOCAL airstrike.actor_id = '00000000-0000-0000-0000-000000000001';
SET LOCAL airstrike.target_id = '00000000-0000-0000-0000-000000000011';
SELECT access.change_membership(access.actor_id(), 'operator');
COMMIT;

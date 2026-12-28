CREATE OR REPLACE FUNCTION access.change_membership(member uuid, new_role text) RETURNS void
    LANGUAGE plpgsql SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
    requested uuid := access.target_id();
BEGIN
    -- Serialize all membership changes, including concurrent admissions.
    PERFORM FROM access.target WHERE id = requested AND deleted_at IS NULL FOR UPDATE;
    IF NOT FOUND OR access.membership(requested) IS DISTINCT FROM 'owner' THEN
        RAISE insufficient_privilege;
    END IF;
    -- A repeatable-read writer can still hold a snapshot from before this
    -- lock. Lock each owner row to force a retry if that snapshot is stale.
    PERFORM FROM access.principal_in_target
    WHERE target_id = requested AND role = 'owner' AND deleted_at IS NULL
    ORDER BY principal_id FOR UPDATE;
    IF new_role IS NULL THEN
        UPDATE access.principal_in_target SET deleted_at = clock_timestamp()
        WHERE target_id = requested AND principal_id = member AND deleted_at IS NULL;
    ELSE
        INSERT INTO access.principal_in_target (target_id, principal_id, role)
            VALUES (requested, member, new_role)
        ON CONFLICT (target_id, principal_id) DO UPDATE SET role = excluded.role, deleted_at = NULL;
    END IF;
    IF NOT EXISTS (
        SELECT FROM access.principal_in_target
        WHERE target_id = requested AND role = 'owner' AND deleted_at IS NULL
    ) THEN
        RAISE check_violation USING MESSAGE = 'A Target requires an active owner';
    END IF;
END
$$;

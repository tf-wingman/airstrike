DO $$
BEGIN
    ASSERT current_database() IN ('airstrike_test_canonical', 'airstrike_test_migrated');
    ASSERT current_user = 'airstrike_service';
    ASSERT NOT has_database_privilege(current_database(), 'CREATE');
    ASSERT NOT has_database_privilege(current_database(), 'TEMPORARY');
    ASSERT NOT pg_has_role(current_user, (
        SELECT datdba FROM pg_database WHERE datname = current_database()
    ), 'MEMBER');
END
$$;

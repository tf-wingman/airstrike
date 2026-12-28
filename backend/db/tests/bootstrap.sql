DO $$
BEGIN
    ASSERT current_database() = 'airstrike' AND current_user = 'airstrike_service';
    ASSERT inet_server_addr() IS NULL;
    ASSERT current_setting('listen_addresses') = '';
    ASSERT NOT has_database_privilege(current_database(), 'CREATE');
    ASSERT NOT has_database_privilege(current_database(), 'TEMPORARY');
    ASSERT NOT pg_has_role(current_user, 'dbo', 'MEMBER');
END
$$;

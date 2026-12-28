-- Agent turns and private provider receipts

CREATE TABLE agent.message (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    sequence bigint GENERATED ALWAYS AS IDENTITY UNIQUE,
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    agent_key text NOT NULL CHECK (btrim(agent_key) <> ''),
    actor_id uuid NOT NULL,
    role text NOT NULL CHECK (role IN ('user', 'assistant', 'system')),
    content text NOT NULL,
    status text NOT NULL CHECK (status IN ('queued', 'running', 'completed', 'interrupted', 'failed', 'uncertain')),
    reply_to uuid CHECK (reply_to <> id),
    data jsonb NOT NULL CHECK (data @> jsonb_build_object(
        'id', id, 'target_id', target_id, 'actor', actor_id, 'agent', agent_key,
        'role', role, 'status', status, 'content', content, 'reply_to', reply_to
    )),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, agent_key, id),
    FOREIGN KEY (target_id, actor_id) REFERENCES access.principal_in_target (target_id, principal_id)
        ON DELETE RESTRICT,
    FOREIGN KEY (target_id, agent_key, reply_to) REFERENCES agent.message (target_id, agent_key, id)
        ON DELETE RESTRICT
);


CREATE INDEX conversation_order ON agent.message (target_id, sequence);
CREATE UNIQUE INDEX active_turn ON agent.message (target_id, agent_key)
    WHERE status IN ('queued', 'running');
CREATE UNIQUE INDEX assistant_reply ON agent.message (target_id, reply_to)
    WHERE role = 'assistant' AND reply_to IS NOT NULL;

CREATE FUNCTION agent.guard_turn() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog, pg_temp
AS $$
BEGIN
    IF OLD.status IN ('completed', 'interrupted', 'failed')
        OR (OLD.status = 'running' AND NEW.status = 'queued')
        OR (OLD.status = 'uncertain' AND NEW.status IN ('queued', 'running'))
        OR (OLD.role = 'user' AND NEW.content <> OLD.content)
    THEN
        RAISE check_violation USING MESSAGE = 'Turn cannot be restarted or overwritten';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER guard_turn BEFORE UPDATE ON agent.message
    FOR EACH ROW EXECUTE FUNCTION agent.guard_turn();

-- Never store provider credentials or configuration in the receipt.
CREATE TABLE agent.thread (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    target_id uuid NOT NULL REFERENCES access.target ON DELETE RESTRICT,
    agent_key text NOT NULL CHECK (btrim(agent_key) <> ''),
    binding_key text NOT NULL CHECK (btrim(binding_key) <> ''),
    binding jsonb NOT NULL CHECK (
        jsonb_typeof(binding) = 'object'
        AND binding ?& ARRAY['target_id', 'provider', 'connection', 'id']
        AND binding - ARRAY['target_id', 'provider', 'connection', 'id'] = '{}'::jsonb
        AND jsonb_typeof(binding -> 'target_id') = 'string' AND (binding ->> 'target_id')::uuid = target_id
        AND jsonb_typeof(binding -> 'provider') = 'string' AND btrim(binding ->> 'provider') <> ''
        AND jsonb_typeof(binding -> 'connection') = 'string' AND btrim(binding ->> 'connection') <> ''
        AND jsonb_typeof(binding -> 'id') = 'string' AND btrim(binding ->> 'id') <> ''
    ),
    created_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (target_id, agent_key, binding_key)
);


CREATE UNIQUE INDEX provider_thread ON agent.thread (
    (binding ->> 'provider'), (binding ->> 'connection'), (binding ->> 'id')
);


SELECT access.protect('agent.message');
SELECT access.protect('agent.thread');
CREATE POLICY prompt_author ON agent.message AS RESTRICTIVE FOR INSERT
    WITH CHECK (role <> 'user' OR actor_id = access.actor_id());
CREATE POLICY private_receipt ON agent.thread AS RESTRICTIVE FOR SELECT
    USING (access.membership(target_id) IN ('operator', 'owner'));

REVOKE ALL ON ALL FUNCTIONS IN SCHEMA agent FROM PUBLIC;

DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_roles WHERE rolname = 'airstrike_service') THEN
        GRANT SELECT, INSERT ON agent.message, agent.thread TO airstrike_service;
        GRANT UPDATE (status, content, data) ON agent.message TO airstrike_service;
    END IF;
END
$$;

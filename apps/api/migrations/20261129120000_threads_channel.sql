-- 00008 D3 and D4: what belongs to Threads' adapter. The token is sealed by
-- src/credentials.rs, per 00004 D5.
CREATE TABLE pipewhere.threads_authorization (
    id text PRIMARY KEY CHECK (pipewhere.is_typeid(id, 'tauth')),
    organization_id text NOT NULL REFERENCES auth.organization (id),
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE pipewhere.threads_channel (
    channel_id text PRIMARY KEY REFERENCES pipewhere.channel (id),
    user_id text NOT NULL,
    access_token bytea NOT NULL,
    token_expires_at timestamptz NOT NULL
);

-- 00008 D5: the container an attempt prepared, so a repeated step checks it
-- rather than make another. `ready` records that Threads finished processing
-- it, so the commit step publishes without asking again.
CREATE TABLE pipewhere.threads_container (
    attempt_id text PRIMARY KEY REFERENCES pipewhere.publication_attempt (id),
    container_id text NOT NULL,
    ready boolean NOT NULL DEFAULT false
);

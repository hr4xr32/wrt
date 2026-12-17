CREATE TABLE IF NOT EXISTS custom_roles (
 code text PRIMARY KEY,
 title text NOT NULL,
 permissions jsonb NOT NULL DEFAULT '[]',
 created_at timestamptz NOT NULL DEFAULT now()
);

ALTER TABLE accounts
 ADD COLUMN IF NOT EXISTS custom_role text REFERENCES custom_roles(code) ON DELETE SET NULL,
 ADD COLUMN IF NOT EXISTS email_alerts boolean NOT NULL DEFAULT true,
 ADD COLUMN IF NOT EXISTS push_alerts boolean NOT NULL DEFAULT true;

INSERT INTO custom_roles(code, title, permissions) VALUES
 ('content_editor', 'Редактор контента', '["categories","catalog","pages","ads"]'),
 ('accountant', 'Финансовый менеджер', '["finance","plans","services","promos"]'),
 ('senior_moderator', 'Старший модератор', '["moderate","complaints","reviews","companies","audit"]')
ON CONFLICT(code) DO NOTHING;

CREATE TABLE IF NOT EXISTS email_challenges (
 email text PRIMARY KEY,
 digest text NOT NULL,
 tries int NOT NULL DEFAULT 0,
 sent timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS oauth_identities (
 provider text NOT NULL CHECK(provider IN ('vk','yandex')),
 external_id text NOT NULL,
 uid int NOT NULL REFERENCES accounts ON DELETE CASCADE,
 email text NOT NULL DEFAULT '',
 display_name text NOT NULL DEFAULT '',
 linked_at timestamptz NOT NULL DEFAULT now(),
 PRIMARY KEY(provider, external_id)
);
CREATE INDEX IF NOT EXISTS oauth_identities_uid ON oauth_identities(uid);

CREATE TABLE IF NOT EXISTS notification_log (
 id bigserial PRIMARY KEY,
 uid int REFERENCES accounts ON DELETE SET NULL,
 channel text NOT NULL CHECK(channel IN ('email','push')),
 recipient text NOT NULL,
 body text NOT NULL,
 link text NOT NULL DEFAULT '',
 status text NOT NULL DEFAULT 'queued',
 at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS notification_log_uid ON notification_log(uid, id DESC);

CREATE TABLE IF NOT EXISTS push_subscriptions (
 id serial PRIMARY KEY,
 uid int NOT NULL REFERENCES accounts ON DELETE CASCADE,
 endpoint text UNIQUE NOT NULL,
 p256dh text NOT NULL DEFAULT '',
 auth text NOT NULL DEFAULT '',
 created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS push_subscriptions_uid ON push_subscriptions(uid);

INSERT INTO settings(key, value) VALUES
 ('map_tile_url', ''),
 ('map_attribution', '')
ON CONFLICT(key) DO NOTHING;

CREATE TABLE inventory_sync (
    company int PRIMARY KEY REFERENCES companies,
    uid int NOT NULL REFERENCES accounts,
    source text NOT NULL CHECK (source ~ '^[A-Za-z0-9_-]{1,40}$'),
    minutes int NOT NULL CHECK (minutes BETWEEN 5 AND 1440),
    sync boolean NOT NULL DEFAULT false,
    enabled boolean NOT NULL DEFAULT true,
    manual boolean NOT NULL DEFAULT false,
    next_run timestamptz,
    last_request timestamptz,
    ticket uuid,
    lease_until timestamptz,
    CHECK ((enabled OR manual) = (next_run IS NOT NULL)),
    CHECK ((ticket IS NULL) = (lease_until IS NULL))
);
CREATE INDEX inventory_due ON inventory_sync(next_run) WHERE next_run IS NOT NULL;

CREATE TABLE inventory_fingerprints (
    listing int PRIMARY KEY REFERENCES listings ON DELETE CASCADE,
    digest bytea NOT NULL
);
CREATE INDEX inventory_reserved ON orders(listing) WHERE status='new';

ALTER TABLE imports ADD COLUMN source text;
CREATE INDEX inventory_reports ON imports(company,id DESC) WHERE source IS NOT NULL;

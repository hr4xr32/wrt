CREATE TABLE promos (
    code text PRIMARY KEY CHECK (code COLLATE "C" ~ '^[A-Z0-9_-]{3,32}$'),
    percent int NOT NULL CHECK (percent BETWEEN 1 AND 99),
    scope text NOT NULL CHECK (scope IN ('all','services','plans')),
    total_limit int NOT NULL CHECK (total_limit > 0),
    per_user_limit int NOT NULL CHECK (per_user_limit BETWEEN 1 AND total_limit),
    created_at timestamptz NOT NULL DEFAULT now(),
    starts_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL CHECK (expires_at > starts_at),
    disabled_at timestamptz
);

ALTER TABLE payments
    ADD COLUMN promo text REFERENCES promos(code),
    ADD COLUMN discount int NOT NULL DEFAULT 0,
    ADD COLUMN base_amount int GENERATED ALWAYS AS (amount + discount) STORED,
    ADD CONSTRAINT payment_discount CHECK (
        (promo IS NULL AND discount = 0) OR (promo IS NOT NULL AND discount > 0)
    );

CREATE INDEX promo_invoices ON payments (promo, at DESC) INCLUDE (uid, state) WHERE promo IS NOT NULL;

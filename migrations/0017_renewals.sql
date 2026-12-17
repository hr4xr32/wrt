CREATE TABLE renewal_cycles (
    company int REFERENCES companies ON DELETE CASCADE,
    period_end timestamptz NOT NULL,
    request uuid NOT NULL UNIQUE DEFAULT gen_random_uuid(),
    checked_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY(company,period_end)
);

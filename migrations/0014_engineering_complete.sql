-- 0014: Subcategory hierarchy & conditional fields, extended fitment, dealer networks & map branches,
-- receivables, order delivery/PVZ/tracking/commission, durable background jobs.

-- 1. Category hierarchy & conditional field rules
ALTER TABLE categories
    ADD COLUMN IF NOT EXISTS parent_slug text REFERENCES categories(slug) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS field_rules jsonb NOT NULL DEFAULT '{}'::jsonb;

UPDATE categories
SET field_rules = '{
  "Шипы": {"field": "Сезон", "in": ["Зима"]},
  "Тип диска": {"field": "Вид", "in": ["Диски", "Комплект"]},
  "PCD": {"field": "Вид", "in": ["Диски", "Комплект"]},
  "Вылет ET": {"field": "Вид", "in": ["Диски", "Комплект"]}
}'::jsonb
WHERE slug = 'tires' AND field_rules = '{}'::jsonb;

UPDATE categories
SET field_rules = '{
  "Глубина копания, м": {"field": "Вид", "in": ["Экскаватор"]},
  "Грузоподъёмность, т": {"field": "Вид", "in": ["Погрузчик", "Кран", "Складская"]}
}'::jsonb
WHERE slug = 'special' AND field_rules = '{}'::jsonb;

-- 2. Extended fitment (version/generation, year range, engine, axle)
ALTER TABLE fitment
    ADD COLUMN IF NOT EXISTS version_id int REFERENCES vehicle_versions(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS year_from int,
    ADD COLUMN IF NOT EXISTS year_to int,
    ADD COLUMN IF NOT EXISTS engine text NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS axle text NOT NULL DEFAULT '' CHECK (axle IN ('', 'front', 'rear', 'all'));

-- 3. Dealer networks & map branches
ALTER TABLE companies
    ADD COLUMN IF NOT EXISTS parent_company_id int REFERENCES companies(id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS lat double precision,
    ADD COLUMN IF NOT EXISTS lon double precision,
    ADD COLUMN IF NOT EXISTS branches_geo jsonb NOT NULL DEFAULT '[]'::jsonb;

-- 4. Financial receivables (debts)
CREATE TABLE IF NOT EXISTS receivables (
    id serial PRIMARY KEY,
    company int NOT NULL REFERENCES companies(id) ON DELETE CASCADE,
    amount int NOT NULL CHECK (amount > 0),
    paid_amount int NOT NULL DEFAULT 0 CHECK (paid_amount >= 0),
    due_at timestamptz NOT NULL,
    status text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'partial', 'paid', 'overdue', 'written_off')),
    note text NOT NULL DEFAULT '',
    actor int REFERENCES accounts(id) ON DELETE SET NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS receivables_company_idx ON receivables(company, status);

-- 5. Orders delivery, PVZ, tracking & platform commission
ALTER TABLE orders
    ADD COLUMN IF NOT EXISTS delivery_provider text NOT NULL DEFAULT 'pickup'
        CHECK (delivery_provider IN ('pickup', 'cdek', 'russian_post', 'boxberry')),
    ADD COLUMN IF NOT EXISTS pvz_code text NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS pvz_address text NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS delivery_cost int NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS tracking_number text NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS commission_amount int NOT NULL DEFAULT 0;

INSERT INTO settings(key, value) VALUES ('order_commission_pct', '3')
ON CONFLICT (key) DO NOTHING;

-- 6. Durable background job queue
CREATE TABLE IF NOT EXISTS background_jobs (
    id bigserial PRIMARY KEY,
    kind text NOT NULL CHECK (kind IN ('catalog_import', 'feed_import', 'photo_reprocess')),
    uid int REFERENCES accounts(id) ON DELETE SET NULL,
    company int REFERENCES companies(id) ON DELETE CASCADE,
    payload jsonb NOT NULL DEFAULT '{}'::jsonb,
    status text NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'running', 'done', 'failed')),
    result jsonb NOT NULL DEFAULT '{}'::jsonb,
    error text NOT NULL DEFAULT '',
    attempts int NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS background_jobs_status_idx ON background_jobs(status, id);

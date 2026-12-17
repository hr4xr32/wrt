CREATE TABLE vehicle_versions (
    id serial PRIMARY KEY,
    model_id int NOT NULL REFERENCES models,
    code text NOT NULL,
    source text NOT NULL,
    details jsonb NOT NULL CHECK(jsonb_typeof(details)='object'),
    term text NOT NULL,
    enabled boolean NOT NULL DEFAULT true,
    updated timestamptz NOT NULL DEFAULT now(),
    UNIQUE(model_id,code)
);
CREATE INDEX version_terms ON vehicle_versions USING gin(term gin_trgm_ops) WHERE enabled;
CREATE TABLE catalog_releases (release text PRIMARY KEY);
UPDATE categories SET fields='{"Поколение":"text","Индекс кузова":"text","Рестайлинг":"text","Модификация":"text"}'::jsonb || fields WHERE slug='cars';

ALTER TABLE categories ADD COLUMN form_settings jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(form_settings) = 'object');

UPDATE categories SET fields = '{"Руль":["Левый","Правый"],"Обмен":["Да","Нет"],"Сертификация":["Да","Нет"],"Наличие":["В наличии","Под заказ"],"Страна марки":"text"}'::jsonb || fields WHERE slug='cars';

CREATE OR REPLACE VIEW category_paths AS
WITH RECURSIVE tree AS (
    SELECT slug, title, position, parent_slug, active_limit, period_limit, vehicle, enabled,
           fields, field_rules, slug AS root_slug, ARRAY[slug] AS path, ARRAY[title] AS titles,
           ARRAY[position] AS positions, form_settings
    FROM categories WHERE parent_slug IS NULL
    UNION ALL
    SELECT child.slug, child.title, child.position, child.parent_slug, child.active_limit,
           child.period_limit, child.vehicle, parent.enabled AND child.enabled,
           CASE WHEN parent.root_slug IN ('parts','tires') THEN parent.fields || child.fields ELSE child.fields END,
           CASE WHEN parent.root_slug IN ('parts','tires') THEN parent.field_rules || child.field_rules ELSE child.field_rules END,
           parent.root_slug, parent.path || child.slug, parent.titles || child.title,
           parent.positions || child.position,
           CASE WHEN parent.root_slug IN ('parts','tires') THEN parent.form_settings || child.form_settings ELSE child.form_settings END
    FROM tree parent JOIN categories child ON child.parent_slug=parent.slug
)
SELECT * FROM tree;

CREATE FUNCTION matches_ranges(attributes jsonb, bounds jsonb) RETURNS boolean
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT NOT EXISTS (
        SELECT FROM jsonb_each_text(bounds) entry
        WHERE left(entry.key,3) IN ('lo_', 'hi_') AND entry.value <> ''
        AND NOT CASE
            WHEN attributes->>substr(entry.key,4) ~ '^[+-]?[0-9]+([.][0-9]+)?$' THEN
                CASE WHEN left(entry.key,3)='lo_' THEN (attributes->>substr(entry.key,4))::numeric >= entry.value::numeric
                     ELSE (attributes->>substr(entry.key,4))::numeric <= entry.value::numeric END
            ELSE false END
    )
$$;

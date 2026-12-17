ALTER TABLE categories ALTER CONSTRAINT categories_parent_slug_fkey DEFERRABLE INITIALLY IMMEDIATE;

CREATE VIEW category_paths AS
WITH RECURSIVE tree AS (
    SELECT slug, title, position, parent_slug, active_limit, period_limit, vehicle, enabled,
           fields, field_rules, slug AS root_slug, ARRAY[slug] AS path, ARRAY[title] AS titles,
           ARRAY[position] AS positions
    FROM categories WHERE parent_slug IS NULL
    UNION ALL
    SELECT child.slug, child.title, child.position, child.parent_slug, child.active_limit,
           child.period_limit, child.vehicle, parent.enabled AND child.enabled,
           CASE WHEN parent.root_slug IN ('parts','tires') THEN parent.fields || child.fields ELSE child.fields END,
           CASE WHEN parent.root_slug IN ('parts','tires') THEN parent.field_rules || child.field_rules ELSE child.field_rules END,
           parent.root_slug, parent.path || child.slug, parent.titles || child.title,
           parent.positions || child.position
    FROM tree parent JOIN categories child ON child.parent_slug=parent.slug
)
SELECT * FROM tree;

CREATE OR REPLACE FUNCTION category_tree(root_slug text) RETURNS SETOF text
LANGUAGE sql STABLE AS $$
    SELECT item.slug FROM category_paths item WHERE item.enabled AND lower($1)=ANY(item.path)
$$;

CREATE OR REPLACE VIEW public_offers AS
 SELECT item.id,item.title,item.category,item.description,item.make,item.model,item.price,item.stock,item.year,item.km,
 item.city,item.lat,item.lon,item.attrs,item.media,item.demo_photo,item.updated,item.expires,item.company,item.views,
 coalesce(item.boosted>now(),false) AS promoted,coalesce(firm.name,person.name) AS seller,
 coalesce(firm.kind,'private') AS seller_type, item.search,
 coalesce(item.highlighted>now(),false) AS highlighted
 FROM listings item JOIN accounts person ON person.id=item.uid LEFT JOIN companies firm ON firm.id=item.company
 JOIN category_paths cat ON item.category=cat.slug
 WHERE item.status='published' AND item.expires>now() AND item.stock>0 AND cat.enabled
 AND NOT person.deleted AND (person.blocked_until IS NULL OR person.blocked_until<now())
 AND (item.company IS NULL OR (firm.enabled AND firm.valid_until>now()));

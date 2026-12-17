CREATE INDEX categories_by_parent ON categories(parent_slug) WHERE enabled;

CREATE FUNCTION category_tree(root_slug text) RETURNS SETOF text
LANGUAGE sql STABLE AS $$
    WITH RECURSIVE tree(slug) AS (
        SELECT slug FROM categories WHERE enabled AND lower(slug)=lower(root_slug)
        UNION
        SELECT child.slug FROM categories child JOIN tree ON child.parent_slug=tree.slug
        WHERE child.enabled
    ) SELECT slug FROM tree
$$;

CREATE FUNCTION fits_vehicle(part fitment, model_year int, requested_axle text, motor text)
RETURNS boolean LANGUAGE sql IMMUTABLE AS $$
    SELECT (model_year IS NULL OR model_year BETWEEN coalesce(part.year_from,0) AND coalesce(part.year_to,9999))
       AND (coalesce(requested_axle,'')='' OR part.axle IN ('','all',requested_axle))
       AND (coalesce(motor,'')='' OR part.engine='' OR lower(part.engine)=lower(motor))
$$;

CREATE TABLE public_prices (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    listing int NOT NULL REFERENCES listings ON DELETE CASCADE,
    price bigint NOT NULL,
    recorded_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX prices_by_listing ON public_prices(listing,id DESC);
CREATE INDEX price_subscribers ON saved(listing,uid) WHERE kind='favorite';
INSERT INTO public_prices(listing,price) SELECT id,price FROM public_offers;

CREATE FUNCTION record_public_price() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE previous_price bigint;
BEGIN
    IF NOT EXISTS(SELECT FROM public_offers WHERE id=NEW.id) THEN RETURN NULL; END IF;
    SELECT price INTO previous_price FROM public_prices WHERE listing=NEW.id ORDER BY id DESC LIMIT 1;
    IF previous_price IS DISTINCT FROM NEW.price THEN
        INSERT INTO public_prices(listing,price) VALUES(NEW.id, NEW.price);
        IF previous_price > NEW.price THEN
            INSERT INTO alerts(uid,body,link)
            SELECT uid,'Цена снизилась: '||NEW.title||' · '||previous_price||' → '||NEW.price||' ₽','/offer/'||NEW.id
            FROM saved WHERE listing=NEW.id AND kind='favorite' AND uid<>NEW.uid;
        END IF;
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER published_price AFTER INSERT OR UPDATE OF price,status,stock,expires ON listings
    FOR EACH ROW WHEN (NEW.status='published') EXECUTE FUNCTION record_public_price();

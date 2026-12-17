CREATE TABLE listing_daily (
    company int NOT NULL REFERENCES companies,
    day date NOT NULL,
    listing int NOT NULL REFERENCES listings ON DELETE CASCADE,
    views bigint NOT NULL CHECK (views >= 0),
    contacts bigint NOT NULL CHECK (contacts >= 0),
    PRIMARY KEY (company, day, listing)
);

CREATE FUNCTION collect_listing_delta() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO listing_daily(company, day, listing, views, contacts)
    VALUES (NEW.company, (statement_timestamp() AT TIME ZONE 'UTC')::date, NEW.id,
            greatest(NEW.views::bigint - OLD.views, 0),
            greatest(NEW.contacts::bigint - OLD.contacts, 0))
    ON CONFLICT (company, day, listing) DO UPDATE
        SET views = listing_daily.views + excluded.views,
            contacts = listing_daily.contacts + excluded.contacts;
    RETURN NULL;
END;
$$;

CREATE TRIGGER listing_delta AFTER UPDATE OF views, contacts ON listings
    FOR EACH ROW WHEN (NEW.company = OLD.company AND
        (NEW.views > OLD.views OR NEW.contacts > OLD.contacts))
    EXECUTE FUNCTION collect_listing_delta();

CREATE TABLE analytics_start AS SELECT statement_timestamp() AS tracked_since;

CREATE TABLE dialog_leads (
    company int NOT NULL REFERENCES companies,
    dialog int NOT NULL REFERENCES dialogs ON DELETE CASCADE,
    stage text NOT NULL CHECK (stage IN ('new', 'working', 'won', 'lost')),
    assignee int,
    note text NOT NULL CHECK (char_length(note) <= 1000),
    version int NOT NULL DEFAULT 1,
    PRIMARY KEY (company, dialog),
    FOREIGN KEY (company, assignee) REFERENCES members(company, uid)
        ON DELETE SET NULL (assignee)
);
CREATE INDEX lead_assignments ON dialog_leads(company, assignee);
CREATE INDEX buyer_dialog_start ON messages(dialog, sent) WHERE buyer_side;

CREATE TABLE fitment (
    listing int REFERENCES listings ON DELETE CASCADE,
    model_id int REFERENCES models,
    family text NOT NULL CHECK (family IN ('part','tire','rim','wheel')),
    PRIMARY KEY (listing,model_id)
);
CREATE INDEX compatible_stock ON fitment(model_id,family,listing);
CREATE INDEX inventory_sku ON listings((attrs->>'Артикул')) WHERE category='parts';
CREATE INDEX inventory_oem ON listings((attrs->>'OEM')) WHERE category='parts';
CREATE INDEX public_media ON listings USING gin(media);
CREATE INDEX private_attachments ON messages(photo) WHERE photo IS NOT NULL;
CREATE INDEX company_roles ON members(uid,company);
CREATE INDEX model_pair ON models(lower(make),lower(model)) WHERE approved;

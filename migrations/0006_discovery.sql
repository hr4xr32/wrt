ALTER TABLE listings ADD COLUMN make_key text, ADD COLUMN model_key text;
CREATE INDEX offer_make_model ON listings(make_key,model_key) WHERE status='published';
CREATE INDEX offer_model ON listings(model_key) WHERE status='published';
ALTER TABLE searches ADD COLUMN make_key text, ADD COLUMN model_key text;

CREATE TABLE garage (
    uid int NOT NULL REFERENCES accounts ON DELETE CASCADE,
    model_id int NOT NULL REFERENCES models,
    added timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY(uid,model_id)
);

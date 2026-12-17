ALTER TABLE listings ADD COLUMN IF NOT EXISTS highlighted timestamptz;

CREATE OR REPLACE VIEW public_offers AS
 SELECT item.id,item.title,item.category,item.description,item.make,item.model,item.price,item.stock,item.year,item.km,
 item.city,item.lat,item.lon,item.attrs,item.media,item.demo_photo,item.updated,item.expires,item.company,item.views,
 coalesce(item.boosted>now(),false) AS promoted,coalesce(firm.name,person.name) AS seller,
 coalesce(firm.kind,'private') AS seller_type, item.search,
 coalesce(item.highlighted>now(),false) AS highlighted
 FROM listings item JOIN accounts person ON person.id=item.uid LEFT JOIN companies firm ON firm.id=item.company
 JOIN categories cat ON item.category=cat.slug
 WHERE item.status='published' AND item.expires>now() AND item.stock>0 AND cat.enabled
 AND NOT person.deleted AND (person.blocked_until IS NULL OR person.blocked_until<now())
 AND (item.company IS NULL OR (firm.enabled AND firm.valid_until>now()));

INSERT INTO services(code,title,price) VALUES
 ('highlight','Выделение объявления на 7 дней',290),
 ('extra_pack','Пакет из 5 публикаций',1990)
ON CONFLICT(code) DO NOTHING;

ALTER TABLE companies
 ADD COLUMN IF NOT EXISTS auto_renew boolean NOT NULL DEFAULT false,
 ADD COLUMN IF NOT EXISTS auto_renew_at timestamptz;

ALTER TABLE ads
 ADD COLUMN IF NOT EXISTS placement text NOT NULL DEFAULT 'feed' CHECK(placement IN ('home_banner','feed','sidebar')),
 ADD COLUMN IF NOT EXISTS impressions int NOT NULL DEFAULT 0 CHECK(impressions>=0),
 ADD COLUMN IF NOT EXISTS clicks int NOT NULL DEFAULT 0 CHECK(clicks>=0),
 ADD COLUMN IF NOT EXISTS starts_at timestamptz,
 ADD COLUMN IF NOT EXISTS expires_at timestamptz;

CREATE TABLE IF NOT EXISTS expenses (
 id serial PRIMARY KEY,
 category text NOT NULL CHECK(category IN ('sms','payment_fee','maps','hosting','other')),
 title text NOT NULL,
 amount int NOT NULL CHECK(amount>0),
 incurred_at timestamptz NOT NULL DEFAULT now(),
 actor int REFERENCES accounts
);
CREATE INDEX IF NOT EXISTS expenses_incurred ON expenses(incurred_at DESC);

CREATE TABLE IF NOT EXISTS consent_log (
 id bigserial PRIMARY KEY,
 uid int NOT NULL REFERENCES accounts,
 kind text NOT NULL CHECK(kind IN ('pdn','marketing','auto_renew')),
 version text NOT NULL DEFAULT '1.0',
 granted boolean NOT NULL,
 at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS consent_log_uid ON consent_log(uid,id DESC);

CREATE TABLE IF NOT EXISTS settings (
 key text PRIMARY KEY,
 value text NOT NULL,
 updated timestamptz NOT NULL DEFAULT now()
);
INSERT INTO settings(key,value) VALUES
 ('site_name','ТАКТ'),
 ('yandex_metrika_id',''),
 ('support_email',''),
 ('support_phone','')
ON CONFLICT(key) DO NOTHING;

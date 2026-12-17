CREATE EXTENSION IF NOT EXISTS pg_trgm;
CREATE TABLE installation(demo boolean NOT NULL);
CREATE TABLE accounts (
 id serial PRIMARY KEY, phone text UNIQUE NOT NULL, name text NOT NULL,
 email text NOT NULL DEFAULT '', role text NOT NULL DEFAULT 'member' CHECK(role IN ('admin','moderator','member')),
 consent_at timestamptz NOT NULL DEFAULT now(), marketing boolean NOT NULL DEFAULT false,
 blocked_until timestamptz, deleted boolean NOT NULL DEFAULT false
);
CREATE TABLE challenges(phone text PRIMARY KEY, digest text NOT NULL, tries int NOT NULL DEFAULT 0,
 sent timestamptz NOT NULL DEFAULT now());
CREATE TABLE sessions(digest text PRIMARY KEY, uid int REFERENCES accounts NOT NULL, expires timestamptz NOT NULL);
CREATE TABLE categories (
 slug text PRIMARY KEY, title text NOT NULL, position serial, fields jsonb NOT NULL,
 active_limit int NOT NULL CHECK(active_limit>=0), period_limit int NOT NULL CHECK(period_limit>=0),
 vehicle boolean NOT NULL DEFAULT false, enabled boolean NOT NULL DEFAULT true
);
CREATE TABLE models (
 id serial PRIMARY KEY, kind text NOT NULL, make text NOT NULL, model text NOT NULL,
 aliases text NOT NULL DEFAULT '', specs jsonb NOT NULL DEFAULT '{}', proposer int REFERENCES accounts,
 approved boolean NOT NULL DEFAULT false, search text NOT NULL, source text NOT NULL DEFAULT 'manual'
);
CREATE UNIQUE INDEX model_unique ON models(kind,lower(make),lower(model));
CREATE INDEX model_text ON models USING gin(search gin_trgm_ops) WHERE approved;
CREATE TABLE plans (
 code text PRIMARY KEY, title text NOT NULL, monthly int NOT NULL CHECK(monthly>=0),
 capacity int NOT NULL CHECK(capacity>=0), seats int NOT NULL CHECK(seats>0), branches int NOT NULL CHECK(branches>0),
 feed boolean NOT NULL, analytics boolean NOT NULL
);
CREATE TABLE companies (
 id serial PRIMARY KEY, owner int NOT NULL REFERENCES accounts, name text NOT NULL, kind text NOT NULL,
 profile jsonb NOT NULL DEFAULT '{}', plan text NOT NULL REFERENCES plans DEFAULT 'start',
 valid_until timestamptz NOT NULL DEFAULT now()+interval '14 days', trial boolean NOT NULL DEFAULT true,
 enabled boolean NOT NULL DEFAULT true, UNIQUE(owner,kind)
);
CREATE TABLE members (
 company int REFERENCES companies, uid int REFERENCES accounts, access text CHECK(access IN ('owner','editor','support')) NOT NULL,
 PRIMARY KEY(company,uid)
);
CREATE TABLE listings (
 id serial PRIMARY KEY, uid int REFERENCES accounts NOT NULL, company int REFERENCES companies,
 category text NOT NULL REFERENCES categories, title text NOT NULL, description text NOT NULL DEFAULT '',
 make text NOT NULL DEFAULT '', model text NOT NULL DEFAULT '', year int, km int CHECK(km>=0),
 vin text NOT NULL DEFAULT '', city text NOT NULL, lat float8, lon float8,
 price bigint NOT NULL CHECK(price>=0), stock int NOT NULL DEFAULT 1 CHECK(stock>=0),
 attrs jsonb NOT NULL DEFAULT '{}', media uuid[] NOT NULL DEFAULT '{}', demo_photo int,
 status text NOT NULL CHECK(status IN ('draft','pending','published','rejected','sold','archived')),
 created timestamptz NOT NULL DEFAULT now(), updated timestamptz NOT NULL DEFAULT now(),
 expires timestamptz, boosted timestamptz, reason text NOT NULL DEFAULT '',
 views int NOT NULL DEFAULT 0, contacts int NOT NULL DEFAULT 0, external text, search text NOT NULL,
 UNIQUE(company,external)
);
CREATE UNIQUE INDEX vin_active ON listings(upper(vin)) WHERE vin<>'' AND status IN ('published','pending');
CREATE INDEX offer_order ON listings(updated DESC) WHERE status='published';
CREATE INDEX offer_search ON listings USING gin(search gin_trgm_ops) WHERE status='published';
CREATE INDEX offer_specs ON listings USING gin(attrs jsonb_path_ops) WHERE status='published';
CREATE INDEX offer_price ON listings(category,price) WHERE status='published';
CREATE INDEX offer_owner ON listings(uid,category,status);
CREATE INDEX offer_company ON listings(company,status);
CREATE TABLE images(id uuid PRIMARY KEY, uid int NOT NULL REFERENCES accounts, small bytea NOT NULL,
 large bytea NOT NULL, regions jsonb NOT NULL, created timestamptz NOT NULL DEFAULT now());
CREATE TABLE revisions(id bigserial PRIMARY KEY, listing int NOT NULL REFERENCES listings, actor int REFERENCES accounts,
 at timestamptz NOT NULL DEFAULT now(), snapshot jsonb NOT NULL);
CREATE INDEX revision_list ON revisions(listing,id DESC);
CREATE TABLE saved(uid int REFERENCES accounts, listing int REFERENCES listings, kind text NOT NULL, PRIMARY KEY(uid,listing,kind));
CREATE TABLE searches(id serial PRIMARY KEY, uid int NOT NULL REFERENCES accounts, filters jsonb NOT NULL, UNIQUE(uid,filters));
CREATE TABLE alerts(id serial PRIMARY KEY, uid int REFERENCES accounts, body text NOT NULL, link text NOT NULL,
 seen boolean NOT NULL DEFAULT false, at timestamptz NOT NULL DEFAULT now());
CREATE INDEX alerts_owner ON alerts(uid,id DESC);
CREATE TABLE dialogs(id serial PRIMARY KEY, listing int NOT NULL REFERENCES listings, buyer int NOT NULL REFERENCES accounts,
 UNIQUE(listing,buyer));
CREATE TABLE messages(id serial PRIMARY KEY, dialog int NOT NULL REFERENCES dialogs, sender int NOT NULL REFERENCES accounts,
 buyer_side boolean NOT NULL, body text NOT NULL, photo uuid REFERENCES images, sent timestamptz DEFAULT now(), seen boolean DEFAULT false);
CREATE INDEX messages_dialog ON messages(dialog,id DESC);
CREATE TABLE blocked(uid int REFERENCES accounts, other int REFERENCES accounts, PRIMARY KEY(uid,other));
CREATE TABLE complaints(id serial PRIMARY KEY, uid int REFERENCES accounts, listing int REFERENCES listings,
 message int REFERENCES messages, body text NOT NULL, resolved boolean NOT NULL DEFAULT false, at timestamptz DEFAULT now());
CREATE TABLE reviews(company int REFERENCES companies, uid int REFERENCES accounts, rating int NOT NULL CHECK(rating BETWEEN 1 AND 5),
 body text NOT NULL, approved boolean DEFAULT false, PRIMARY KEY(company,uid));
CREATE TABLE orders(id serial PRIMARY KEY, buyer int REFERENCES accounts, listing int REFERENCES listings,
 price bigint NOT NULL, quantity int NOT NULL CHECK(quantity>0), status text NOT NULL DEFAULT 'new', at timestamptz DEFAULT now());
CREATE TABLE imports(id serial PRIMARY KEY, company int NOT NULL REFERENCES companies, uid int NOT NULL REFERENCES accounts,
 format text NOT NULL, sync boolean NOT NULL, payload text NOT NULL, report jsonb NOT NULL, at timestamptz DEFAULT now());
CREATE TABLE services(code text PRIMARY KEY,title text NOT NULL, price int NOT NULL CHECK(price>0));
CREATE TABLE payments(id uuid PRIMARY KEY, uid int NOT NULL REFERENCES accounts, company int REFERENCES companies, listing int REFERENCES listings,
 product text NOT NULL, months int NOT NULL, amount int NOT NULL CHECK(amount>0), provider text NOT NULL,
 external text UNIQUE, state text NOT NULL DEFAULT 'pending', url text, at timestamptz DEFAULT now(), settled timestamptz);
CREATE TABLE credits(uid int REFERENCES accounts, product text, balance int NOT NULL CHECK(balance>=0), PRIMARY KEY(uid,product));
CREATE TABLE pages(slug text PRIMARY KEY, title text NOT NULL, body text NOT NULL, menu boolean NOT NULL DEFAULT false, indexed boolean NOT NULL DEFAULT true);
CREATE TABLE ads(id serial PRIMARY KEY, title text NOT NULL, sponsor text NOT NULL, erid text NOT NULL, url text NOT NULL, active boolean NOT NULL);
CREATE TABLE audit(id bigserial PRIMARY KEY, actor int REFERENCES accounts, action text NOT NULL, subject text NOT NULL, at timestamptz DEFAULT now());

CREATE VIEW public_offers AS
 SELECT item.id,item.title,item.category,item.description,item.make,item.model,item.price,item.stock,item.year,item.km,
 item.city,item.lat,item.lon,item.attrs,item.media,item.demo_photo,item.updated,item.expires,item.company,item.views,
 coalesce(item.boosted>now(),false) AS promoted,coalesce(firm.name,person.name) AS seller,
 coalesce(firm.kind,'private') AS seller_type, item.search
 FROM listings item JOIN accounts person ON person.id=item.uid LEFT JOIN companies firm ON firm.id=item.company
 JOIN categories cat ON item.category=cat.slug
 WHERE item.status='published' AND item.expires>now() AND item.stock>0 AND cat.enabled
 AND NOT person.deleted AND (person.blocked_until IS NULL OR person.blocked_until<now())
 AND (item.company IS NULL OR (firm.enabled AND firm.valid_until>now()));

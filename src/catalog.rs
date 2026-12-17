//! Catalog ingestion and normalization for SSR and the API. `models` serves catalog pages,
//! category directories and dependent suggestions for search and listing forms.
use super::*;
use std::collections::HashMap;

/// Stable text shared by listing and model search, including common Russian names.
pub(super) fn normalize(input: &str) -> String {
    let lower = input.to_lowercase();
    let names = lower
        .split_whitespace()
        .map(|word| match word {
            "тойота" | "тоёта" | "тойoта" => "toyota",
            "камри" => "camry",
            "ауди" => "audi",
            "бмв" | "бэха" => "bmw",
            "мерседес" | "мерс" => "mercedes",
            "бенц" => "benz",
            "шевроле" => "chevrolet",
            "камаро" => "camaro",
            "фольксваген" => "volkswagen",
            "киа" => "kia",
            "хендай" | "хёндай" => "hyundai",
            "рено" => "renault",
            "ниссан" => "nissan",
            "порше" => "porsche",
            "мицубиси" | "митсубиси" => "mitsubishi",
            "лексус" => "lexus",
            "шкода" => "skoda",
            "хонда" => "honda",
            "тесла" => "tesla",
            "форд" => "ford",
            "чери" => "chery",
            "хавал" | "хавейл" => "haval",
            "джили" => "geely",
            "ваз" | "лада" => "lada",
            "уаз" => "uaz",
            "х5" => "x5",
            "р8" => "r8",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ");
    deunicode::deunicode(&names)
        .to_ascii_lowercase()
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
/// Produce the same searchable document for manual, imported and seeded offers.
pub(super) fn document(
    title: &str,
    make: &str,
    model: &str,
    description: &str,
    attrs: &Data,
) -> String {
    normalize(&format!("{title} {make} {model} {description} {attrs}"))
}

async fn index_existing(conn: &mut PgConnection) -> Result<()> {
    loop {
        let batch:Vec<Data> = scalar("SELECT to_jsonb(item) FROM listings item WHERE make_key IS NULL ORDER BY id LIMIT 500 FOR UPDATE").fetch_all(&mut *conn).await?;
        if batch.is_empty() {
            break;
        }
        for item in batch {
            let make = item.text("make");
            let model = item.text("model");
            let words = document(
                item.text("title"),
                make,
                model,
                item.text("description"),
                &item["attrs"],
            );
            let terms = normalize(item.text("search"));
            let words = if terms.is_empty() || words == terms {
                words
            } else {
                format!("{words} {terms}")
            };
            query("UPDATE listings SET search=$2,make_key=$3,model_key=$4 WHERE id=$1")
                .bind(item.int("id")?)
                .bind(words)
                .bind(normalize(make))
                .bind(normalize(model))
                .execute(&mut *conn)
                .await?;
        }
    }
    let searches: Vec<(i32, Data)> =
        sqlx::query_as("SELECT id,filters FROM searches WHERE make_key IS NULL FOR UPDATE")
            .fetch_all(&mut *conn)
            .await?;
    for (id, filters) in searches {
        query("UPDATE searches SET make_key=$2,model_key=$3 WHERE id=$1")
            .bind(id)
            .bind(normalize(filters.text("make")))
            .bind(normalize(filters.text("model")))
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Load the licensed base exactly once, guarding against mode changes on an existing DB.
pub(super) async fn install(db: &PgPool, demo: bool) -> Result<()> {
    let mut tx = db.begin().await?;
    query("LOCK TABLE installation IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    if let Some(mode) = scalar::<_, bool>("SELECT demo FROM installation")
        .fetch_optional(&mut *tx)
        .await?
    {
        assert_eq!(
            demo, mode,
            "Use separate databases for demo and live installations"
        );
        index_existing(&mut tx).await?;
        tx.commit().await?;
        return Ok(());
    }
    query("INSERT INTO installation VALUES($1)")
        .bind(demo)
        .execute(&mut *tx)
        .await?;
    let mut rows = Vec::new();
    for record in
        csv::Reader::from_reader(include_bytes!("../data/vehicles.csv").as_slice()).records()
    {
        let row = record.expect("vehicles.csv");
        rows.push(json!({"kind":row[0],"make":row[2],"model":row[4],"aliases":row[9],"search":normalize(&format!("{} {} {}",&row[2],&row[4],&row[9])),"specs":{"body":row[5],"from":row[13],"to":row[14]}}));
    }
    for chunk in rows.chunks(1000) {
        query("INSERT INTO models(kind,make,model,aliases,search,specs,approved,source) SELECT *,true,'VehiclesDB' FROM jsonb_to_recordset($1) AS rec(kind text,make text,model text,aliases text,search text,specs jsonb) ON CONFLICT DO NOTHING").bind(json!(chunk)).execute(&mut *tx).await?;
    }
    for row in parse("csv", include_str!("../data/local.csv"))? {
        upsert(&mut tx, None, &row).await?;
    }
    if demo {
        sqlx::raw_sql(include_str!("../data/demo.sql"))
            .execute(&mut *tx)
            .await?;
        index_existing(&mut tx).await?;
    } else if let Ok(number) = env::var("ADMIN_PHONE") {
        if number.len() != 11
            || !number.starts_with('7')
            || !number.chars().all(|digit| digit.is_ascii_digit())
        {
            return Err(bad("ADMIN_PHONE"));
        }
        query("INSERT INTO accounts(phone,name,role) VALUES($1,'Администратор','admin')")
            .bind(number)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[derive(serde::Deserialize)]
struct Feed {
    item: Vec<HashMap<String, String>>,
}
/// Decode an array of objects, CSV with headers, or a feed of flat XML item elements.
pub(super) fn parse(format: &str, payload: &str) -> Result<Vec<Data>> {
    let invalid = || bad("Не удалось разобрать файл. Проверьте формат, UTF-8 и названия полей.");
    let rows: Vec<Data> = match format {
        "json" => serde_json::from_str(payload).map_err(|_| invalid())?,
        "csv" => csv::Reader::from_reader(payload.as_bytes())
            .deserialize::<HashMap<String, String>>()
            .map(|row| row.map(|val| json!(val)))
            .collect::<std::result::Result<_, _>>()
            .map_err(|_| invalid())?,
        "xml" => quick_xml::de::from_str::<Feed>(payload)
            .map_err(|_| invalid())?
            .item
            .into_iter()
            .map(|val| json!(val))
            .collect(),
        _ => return Err(invalid()),
    };
    if rows.is_empty() || rows.len() > 5000 || rows.iter().any(|row| !row.is_object()) {
        return Err(bad("Нужно от 1 до 5000 записей"));
    }
    Ok(rows)
}

async fn upsert(conn: &mut PgConnection, proposer: Option<i32>, row: &Data) -> Result<i32> {
    let (kind, make, model) = (
        row.required("kind", 32)?,
        row.required("make", 80)?,
        row.required("model", 100)?,
    );
    let aliases = row.text("aliases");
    let search = normalize(&format!("{make} {model} {aliases}"));
    let specs = if row["specs"].is_object() {
        row["specs"].clone()
    } else if !row.text("specs").is_empty() {
        serde_json::from_str(row.text("specs")).map_err(|_| bad("Проверьте JSON характеристик"))?
    } else {
        json!({})
    };
    if !specs.is_object() {
        return Err(bad("Характеристики должны быть объектом"));
    }
    let sql = if row.number("id").is_some() && proposer.is_none() {
        "UPDATE models SET kind=$1,make=$2,model=$3,aliases=$4,search=$5,specs=$6,approved=true WHERE id=$7 RETURNING id"
    } else {
        "INSERT INTO models(kind,make,model,aliases,search,specs,proposer,approved) VALUES($1,$2,$3,$4,$5,$6,$7,$7 IS NULL) ON CONFLICT(kind,lower(make),lower(model)) DO UPDATE SET aliases=excluded.aliases,search=excluded.search,specs=models.specs||excluded.specs,approved=true WHERE excluded.proposer IS NULL RETURNING id"
    };
    scalar(sql)
        .bind(kind)
        .bind(make)
        .bind(model)
        .bind(aliases)
        .bind(search)
        .bind(specs)
        .bind(proposer.or(row.number("id")))
        .fetch_optional(conn)
        .await?
        .ok_or_else(|| bad("Модель уже существует или ожидает проверки"))
}
/// Moderate suggestions and import version-independent catalog rows in one transaction.
pub(super) async fn change(app: &App, user: &User, action: &str, data: &Data) -> Result<Data> {
    let mut tx = app.db.begin().await?;
    let count = if action == "propose" {
        upsert(&mut tx, Some(user.id), data).await?;
        1
    } else if action == "model_delete" {
        user.can("catalog")?;
        let id = data.int("id")?;
        let removed = query("DELETE FROM models WHERE id=$1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        if removed.rows_affected() == 0 {
            return Err(absent());
        }
        1
    } else {
        user.can("catalog")?;
        let rows = if action == "catalog_import" {
            parse(data.text("format"), data.text("payload"))?
        } else {
            vec![data.clone()]
        };
        for row in &rows {
            let model = upsert(&mut tx, None, row).await?;
            if action == "catalog_import" && !row["versions"].is_null() && row["versions"] != "" {
                let versions: Vec<Data> = if row["versions"].is_string() {
                    serde_json::from_str(row.text("versions"))
                        .map_err(|_| bad("Проверьте массив versions"))?
                } else {
                    serde_json::from_value(row["versions"].clone())
                        .map_err(|_| bad("Проверьте массив versions"))?
                };
                if versions.len() > 200 {
                    return Err(bad("До 200 версий на строку"));
                }
                for version in versions {
                    versions::save(&mut tx, model, &version).await?;
                }
            }
        }
        rows.len()
    };
    log(&mut tx, user.id, action, count).await?;
    tx.commit().await?;
    Ok(json!({"count":count}))
}
/// Search current and historical models by name, aliases and equipment kind.
pub(super) async fn models(app: &App, data: &Data) -> Result<Data> {
    if data.flag("choices") {
        let kinds = match data.text("root") {
            "cars" => vec!["car"],
            "moto" => vec!["motorcycle", "moped"],
            "commercial" => vec!["truck", "van", "bus"],
            "parts" => vec!["part"],
            "tires" => vec!["wheel", "tire"],
            "special" => vec!["special"],
            "water" => vec!["water"],
            "services" => vec!["service"],
            _ => vec![],
        };
        let make = data.text("make");
        let model = data.text("model");
        if data.flag("directory") {
            let pairs: Vec<(String, String)> = sqlx::query_as(
                "SELECT make,model FROM models WHERE approved AND kind=ANY($1) AND make<>''
                 UNION SELECT make,model FROM public_offers
                 WHERE make<>'' AND ($2='' OR category IN (SELECT category_tree($2)))
                 ORDER BY 1,2 LIMIT 10001",
            )
            .bind(kinds)
            .bind(data.text("category"))
            .fetch_all(&app.db)
            .await?;
            let mut directory = std::collections::BTreeMap::<String, Vec<String>>::new();
            let complete = pairs.len() <= 10000;
            for (brand, name) in pairs.into_iter().take(10000) {
                let names = directory.entry(brand).or_default();
                if !name.is_empty() {
                    names.push(name);
                }
            }
            return Ok(json!({"brands":directory,"complete":complete}));
        }
        let choices:Vec<String>=scalar("WITH options AS (
            SELECT CASE WHEN $1='' THEN entry.make WHEN $2='' THEN entry.model ELSE version.details->>'generation' END AS choice
            FROM models entry LEFT JOIN vehicle_versions version ON $2<>'' AND version.model_id=entry.id AND version.enabled
            WHERE entry.approved AND entry.kind=ANY($3) AND ($1='' OR lower(entry.make) IN (lower($1),$6)) AND ($2='' OR lower(entry.model) IN (lower($2),$7))
            UNION SELECT CASE WHEN $1='' THEN make WHEN $2='' THEN model ELSE attrs->>'Поколение' END
            FROM public_offers WHERE ($4='' OR category IN (SELECT category_tree($4))) AND ($1='' OR lower(make) IN (lower($1),$6)) AND ($2='' OR lower(model) IN (lower($2),$7)))
            SELECT choice FROM options WHERE choice<>'' AND (strpos(lower(choice),lower($5))>0 OR ($8<>'' AND strpos(lower(choice),$8)>0)) ORDER BY choice LIMIT 120")
            .bind(make).bind(model).bind(kinds).bind(data.text("category")).bind(data.text("q"))
            .bind(normalize(make)).bind(normalize(model)).bind(normalize(data.text("q"))).fetch_all(&app.db).await?;
        return Ok(json!(choices));
    }
    let term = normalize(data.text("q"));
    let rows:Vec<Data>=scalar("SELECT to_jsonb(entry)-'search'-'proposer'||jsonb_build_object('versions',(SELECT count(*) FROM vehicle_versions v WHERE v.model_id=entry.id AND enabled)) FROM models entry WHERE approved AND ($1='' OR search LIKE '%'||$1||'%' OR id IN (SELECT model_id FROM vehicle_versions WHERE enabled AND term LIKE '%'||$1||'%')) AND ($2='' OR kind=$2) AND ($3='' OR lower(make)=lower($3)) ORDER BY make,model,id LIMIT 80 OFFSET $4").bind(term).bind(data.text("kind")).bind(data.text("make")).bind(data.number("offset").unwrap_or(0).max(0)).fetch_all(&app.db).await?;
    Ok(json!(rows))
}

/// Count approved catalog models grouped by category kind.
pub(super) async fn kind_counts(db: &PgPool) -> Result<Data> {
    let counts: Option<Data> = scalar(
        "SELECT jsonb_object_agg(kind, cnt) FROM (SELECT kind, count(*) AS cnt FROM models WHERE approved GROUP BY kind) s",
    )
    .fetch_one(db)
    .await?;
    Ok(counts.unwrap_or_else(|| json!({})))
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Export approved catalog models in CSV, JSON or XML (round-trip compatible with catalog_import).
pub(super) async fn export(app: &App, user: &User, data: &Data) -> Result<Data> {
    user.can("catalog")?;
    let format = match data.text("format") {
        "" | "csv" => "csv",
        "json" => "json",
        "xml" => "xml",
        _ => return Err(bad("Поддерживаются форматы csv, json и xml")),
    };
    let kind = data.text("kind");
    let term = normalize(data.text("q"));
    let rows: Vec<Data> = scalar(
        "SELECT jsonb_build_object('id',id,'kind',kind,'make',make,'model',model,'aliases',aliases,'specs',specs,'source',source)
         FROM models
         WHERE approved AND ($1='' OR kind=$1) AND ($2='' OR search LIKE '%'||$2||'%')
         ORDER BY kind, make, model, id
         LIMIT 25000",
    )
    .bind(kind)
    .bind(term)
    .fetch_all(&app.db)
    .await?;
    let suffix = if kind.is_empty() { "all" } else { kind };
    let (content, mime, ext) = match format {
        "json" => (
            serde_json::to_string_pretty(&rows).map_err(|_| bad("Ошибка JSON"))?,
            "application/json;charset=utf-8",
            "json",
        ),
        "xml" => {
            let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<feed>\n");
            for row in &rows {
                let specs_str =
                    serde_json::to_string(&row["specs"]).unwrap_or_else(|_| "{}".into());
                out.push_str(&format!(
                    "  <item><kind>{}</kind><make>{}</make><model>{}</model><aliases>{}</aliases><specs>{}</specs></item>\n",
                    xml_escape(row.text("kind")),
                    xml_escape(row.text("make")),
                    xml_escape(row.text("model")),
                    xml_escape(row.text("aliases")),
                    xml_escape(&specs_str),
                ));
            }
            out.push_str("</feed>\n");
            (out, "application/xml;charset=utf-8", "xml")
        }
        _ => {
            let mut w = csv::Writer::from_writer(Vec::new());
            w.write_record(["kind", "make", "model", "aliases", "specs"])
                .map_err(|_| bad("Ошибка CSV"))?;
            for row in &rows {
                let specs_str =
                    serde_json::to_string(&row["specs"]).unwrap_or_else(|_| "{}".into());
                w.write_record([
                    row.text("kind"),
                    row.text("make"),
                    row.text("model"),
                    row.text("aliases"),
                    specs_str.as_str(),
                ])
                .map_err(|_| bad("Ошибка CSV"))?;
            }
            let csv_text = String::from_utf8(w.into_inner().map_err(|_| bad("Ошибка CSV"))?)
                .map_err(|_| bad("Ошибка CSV"))?;
            (csv_text, "text/csv;charset=utf-8", "csv")
        }
    };
    Ok(json!({
        "filename": format!("takt-catalog-{suffix}.{ext}"),
        "mime": mime,
        "content": content,
        "count": rows.len(),
    }))
}
/// Public model fields in the current user's garage, newest first.
pub(super) const GARAGE_MODELS: &str = "SELECT jsonb_build_object('id',id,'kind',kind,'make',make,'model',model) FROM garage JOIN models ON id=model_id WHERE uid=$1 AND approved ORDER BY added DESC,model_id";

/// List or change the signed-in buyer's saved vehicle models for fitment searches.
pub(super) async fn garage(app: &App, user: &User, data: &Data) -> Result<Data> {
    let mut tx = app.db.begin().await?;
    if data.get("model").is_some() {
        let model = data.int("model")?;
        query("SELECT id FROM accounts WHERE id=$1 FOR UPDATE")
            .bind(user.id)
            .fetch_one(&mut *tx)
            .await?;
        if data.flag("remove") {
            query("DELETE FROM garage WHERE uid=$1 AND model_id=$2")
                .bind(user.id)
                .bind(model)
                .execute(&mut *tx)
                .await?;
        } else {
            let inserted=query("INSERT INTO garage(uid,model_id) SELECT $1,id FROM models WHERE approved AND id=$2 ON CONFLICT DO NOTHING").bind(user.id).bind(model).execute(&mut *tx).await?;
            if inserted.rows_affected() == 0
                && !scalar::<_, bool>(
                    "SELECT EXISTS(SELECT FROM garage WHERE uid=$1 AND model_id=$2)",
                )
                .bind(user.id)
                .bind(model)
                .fetch_one(&mut *tx)
                .await?
            {
                return Err(absent());
            }
        }
    }
    let entries: Vec<Data> = scalar(GARAGE_MODELS)
        .bind(user.id)
        .fetch_all(&mut *tx)
        .await?;
    if entries.len() > 20 {
        return Err(bad("В гараже можно сохранить до 20 моделей"));
    }
    tx.commit().await?;
    Ok(json!(entries))
}

/// Bounded public listing search. Only fixed SQL fragments determine order.
/// Search using optional Redis cache and Meilisearch/OpenSearch backend with PostgreSQL fallback.
pub(super) async fn search_with_backend(app: &App, data: &Data) -> Result<Data> {
    let q = data.text("q");
    let cache_key =
        if app.redis.configured() && data.text("id").is_empty() && data.text("except").is_empty() {
            Some(format!(
                "takt:search:{}",
                auth::sha256_hex(&data.to_string())
            ))
        } else {
            None
        };
    if let Some(key) = &cache_key
        && let Some(cached) = app.redis.get(key).await
        && let Ok(parsed) = serde_json::from_str::<Data>(&cached)
    {
        return Ok(parsed);
    }
    let ext_ids = if !q.is_empty() && app.search.configured() {
        app.search.query_ids(&app.http, q).await
    } else {
        None
    };
    let result = search_inner(&app.db, data, ext_ids.as_deref()).await?;
    if let Some(key) = &cache_key
        && let Ok(serialized) = serde_json::to_string(&result)
    {
        app.redis.set_ex(key, &serialized, 15).await;
    }
    Ok(result)
}

pub(super) async fn search(db: &PgPool, data: &Data) -> Result<Data> {
    search_inner(db, data, None).await
}

pub(super) fn ranges(data: &Data) -> Result<Data> {
    let mut bounds = json!({});
    let invalid = || bad("Проверьте границы диапазона: «от» не должно превышать «до»");
    if !data.text("alt_make").is_empty()
        && (normalize(data.text("make")).is_empty() || normalize(data.text("alt_make")).is_empty())
        || !data.text("alt_model").is_empty() && data.text("alt_make").is_empty()
        || !data.text("alt_generation").is_empty() && data.text("alt_model").is_empty()
    {
        return Err(bad("Для второго автомобиля укажите марки, затем модели"));
    }
    for (key, value) in data.as_object().into_iter().flatten() {
        if value == "" || !(key.starts_with("lo_") || key.starts_with("hi_")) {
            continue;
        }
        let number = value
            .as_f64()
            .or_else(|| data.text(key).parse().ok())
            .filter(|number| number.is_finite() && *number >= 0.0 && *number <= 1e12)
            .ok_or_else(invalid)?;
        bounds[key] = json!(number);
    }
    for (key, value) in bounds.as_object().unwrap() {
        if let Some(name) = key.strip_prefix("lo_")
            && bounds[format!("hi_{name}")]
                .as_f64()
                .is_some_and(|upper| upper < value.as_f64().unwrap())
        {
            return Err(invalid());
        }
    }
    for (lower, upper) in [("from", "to"), ("km_min", "km")] {
        for key in [lower, upper] {
            if !data[key].is_null()
                && data[key] != ""
                && !data.number(key).is_some_and(|val| val >= 0)
            {
                return Err(invalid());
            }
        }
        if let (Some(start), Some(end)) = (data.number(lower), data.number(upper))
            && start > end
        {
            return Err(invalid());
        }
    }
    if let (Some(start), Some(end)) = (price_bound(data, "min")?, price_bound(data, "max")?)
        && start > end
    {
        return Err(invalid());
    }
    Ok(bounds)
}

async fn search_inner(db: &PgPool, data: &Data, ext_ids: Option<&[i32]>) -> Result<Data> {
    let order = match data.text("sort") {
        "low" => "price",
        "high" => "price DESC",
        "km" => "km NULLS LAST",
        "popular" => "views DESC",
        "date" => "updated DESC",
        _ => "promoted DESC, updated DESC",
    };
    let offset = data.number("offset").unwrap_or(0).clamp(0, 100000);
    let mut filters = json!({});
    if let Some(map) = data.as_object() {
        for (key, val) in map {
            if let Some(name) = key.strip_prefix("f_")
                && val != ""
            {
                filters[name] = val.clone();
            }
        }
    }
    let mut sql = sqlx::QueryBuilder::new(
        "WITH matches AS NOT MATERIALIZED (SELECT offer.* FROM public_offers offer WHERE true",
    );
    let bounds = ranges(data)?;
    if bounds != json!({}) {
        sql.push(" AND matches_ranges(attrs,")
            .push_bind(bounds)
            .push(")");
    }
    if data.flag("photo") {
        sql.push(" AND (demo_photo IS NOT NULL OR cardinality(media)>0)");
    }
    if let Some(vehicle) = data.number("fits") {
        sql.push(" AND id IN (SELECT listing FROM fitment part WHERE model_id=")
            .push_bind(vehicle)
            .push(" AND fits_vehicle(part,")
            .push_bind(data.number("fits_year"))
            .push(",")
            .push_bind(data.text("fits_axle"))
            .push(",")
            .push_bind(data.text("fits_engine"))
            .push("))");
    }
    if let Some(ids) = ext_ids {
        sql.push(" AND id = ANY(").push_bind(ids.to_vec()).push(")");
    } else {
        for word in normalize(data.text("q")).split_whitespace().take(8) {
            sql.push(" AND search LIKE ").push_bind(format!("%{word}%"));
        }
    }
    let alternative = !data.text("alt_make").is_empty();
    if alternative {
        filters.as_object_mut().unwrap().remove("Поколение");
    }
    if alternative || !data.text("make").is_empty() || !data.text("model").is_empty() {
        sql.push(" AND id IN (SELECT id FROM listings WHERE status='published' AND (");
        for (make, model, generation) in [
            ("make", "model", "f_Поколение"),
            ("alt_make", "alt_model", "alt_generation"),
        ] {
            if make == "alt_make" {
                if !alternative {
                    break;
                }
                sql.push(" OR ");
            }
            sql.push("(true");
            for (field, column) in [(make, "make_key"), (model, "model_key")] {
                let term = normalize(data.text(field));
                if !term.is_empty() {
                    sql.push(format!(" AND {column}=")).push_bind(term);
                }
            }
            if alternative && !data.text(generation).is_empty() {
                sql.push(" AND attrs->>'Поколение'=")
                    .push_bind(data.text(generation));
            }
            sql.push(")");
        }
        sql.push("))");
    }
    if !data.text("category").is_empty() {
        let cat = data.text("category");
        sql.push(" AND category IN (SELECT category_tree(")
            .push_bind(cat)
            .push("))");
    }
    for key in ["city", "seller_type"] {
        if !data.text(key).is_empty() {
            sql.push(format!(" AND lower({key})=lower("))
                .push_bind(data.text(key))
                .push(")");
        }
    }
    for (key, condition) in [("min", "price>="), ("max", "price<=")] {
        if let Some(amount) = price_bound(data, key)? {
            sql.push(" AND ").push(condition).push_bind(amount);
        }
    }
    for (key, condition) in [
        ("from", "year>="),
        ("to", "year<="),
        ("km", "km<="),
        ("km_min", "km>="),
        ("company", "company="),
        ("id", "id="),
        ("except", "id<>"),
    ] {
        if let Some(number) = data.number(key) {
            sql.push(" AND ").push(condition).push_bind(number);
        }
    }
    if filters != json!({}) {
        sql.push(" AND attrs @> ").push_bind(filters);
    }
    if let Some(radius) = data.number("radius") {
        let coord = |name: &str| {
            data.text(name)
                .parse::<f64>()
                .ok()
                .filter(|val| val.is_finite())
                .ok_or_else(|| bad("Укажите координаты центра"))
        };
        let (lat, lon) = (coord("lat")?, coord("lon")?);
        sql.push(" AND lat IS NOT NULL AND lon IS NOT NULL AND (sin(radians(lat))*sin(radians(")
            .push_bind(lat)
            .push("))+cos(radians(lat))*cos(radians(")
            .push_bind(lat)
            .push("))*cos(radians(lon-")
            .push_bind(lon)
            .push(")))>=")
            .push_bind((f64::from(radius.clamp(1, 20000)) / 6371.0).cos());
    }
    if data.flag("count_only") {
        sql.push(") SELECT jsonb_build_object('count',count(*)) FROM matches");
        return Ok(sql.build_query_scalar().fetch_one(db).await?);
    }
    sql.push(format!("), page AS (SELECT * FROM matches ORDER BY {order},id DESC LIMIT 24 OFFSET "))
        .push_bind(offset)
        .push(") SELECT jsonb_build_object('count',(SELECT count(*) FROM matches), 'items',coalesce(jsonb_agg(to_jsonb(page)-'search'),'[]'::jsonb)) FROM page");
    Ok(sql.build_query_scalar().fetch_one(db).await?)
}

pub(super) fn price_bound(data: &Data, key: &str) -> Result<Option<i64>> {
    if data[key].is_null() || data[key] == "" {
        return Ok(None);
    }
    data[key]
        .as_i64()
        .or_else(|| data.text(key).parse().ok())
        .filter(|amount| *amount >= 0)
        .map(Some)
        .ok_or_else(|| bad("Укажите цену целым числом в рублях"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bilingual_model_terms() {
        for (local, latin) in [
            ("Тойота Камри", "Toyota Camry"),
            ("БМВ Х5", "BMW X5"),
            ("Ауди Р8", "Audi R8"),
            ("Лада Веста", "Lada Vesta"),
        ] {
            assert_eq!(normalize(local), normalize(latin));
        }
    }
    #[test]
    fn feed_formats_agree() {
        let expected = parse("json", r#"[{"make":"BMW","model":"X5"}]"#).unwrap();
        assert_eq!(parse("csv", "make,model\nBMW,X5").unwrap(), expected);
        assert_eq!(
            parse(
                "xml",
                "<feed><item><make>BMW</make><model>X5</model></item></feed>"
            )
            .unwrap(),
            expected
        );
    }
    #[test]
    fn invalid_snapshots_do_not_clear_stock() {
        for (format, payload) in [
            ("csv", "title,stock"),
            ("xml", "<feed/>"),
            ("json", "[]"),
            ("json", "[7]"),
        ] {
            assert!(parse(format, payload).is_err())
        }
    }
}

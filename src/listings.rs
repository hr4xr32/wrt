//! Shared publication policy for sellers, moderation, paid services and inventory feeds.
use super::*;

/// Return curated model links for a published item or for its authenticated editor.
pub(super) async fn compatibility(app: &App, data: &Data, user: Option<&User>) -> Result<Data> {
    let id = data.int("listing")?;
    let mut tx = app.db.begin().await?;
    if !scalar::<_, bool>("SELECT EXISTS(SELECT FROM public_offers WHERE id=$1)")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?
    {
        owned(&mut tx, user.ok_or_else(denied)?.id, id).await?;
    }
    let rows:Vec<Data>=scalar("SELECT jsonb_build_object('id',m.id,'make',m.make,'model',m.model,'family',f.family,'version_id',f.version_id,'year_from',f.year_from,'year_to',f.year_to,'engine',f.engine,'axle',f.axle) FROM fitment f JOIN models m ON f.model_id=m.id WHERE f.listing=$1 AND m.approved ORDER BY m.make,m.model").bind(id).fetch_all(&mut *tx).await?;
    Ok(json!(rows))
}

/// Resolve organization permissions in the current transaction and serialize quota changes.
pub(super) async fn membership(
    conn: &mut PgConnection,
    uid: i32,
    company: i32,
    write: bool,
) -> Result<Data> {
    let firm:Data=scalar("SELECT to_jsonb(org)||to_jsonb(plan.*)||jsonb_build_object('access',access,'active',valid_until>now()) FROM companies org JOIN members ON company=org.id JOIN plans plan ON plan.code=org.plan WHERE uid=$1 AND company=$2 AND org.enabled FOR UPDATE OF org").bind(uid).bind(company).fetch_optional(conn).await?.ok_or_else(denied)?;
    if write && firm["access"] == "support" {
        return Err(denied());
    }
    Ok(firm)
}
/// Lock an editable offer and enforce private or organization ownership.
pub(super) async fn owned(conn: &mut PgConnection, uid: i32, id: i32) -> Result<Data> {
    let row: Data = scalar("SELECT to_jsonb(item) FROM listings item WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    if let Some(company) = row.number("company") {
        membership(conn, uid, company, true).await?;
    } else if row.number("uid") != Some(uid) {
        return Err(denied());
    }
    Ok(row)
}
/// Append an immutable snapshot after a listing command.
pub(super) async fn snapshot(conn: &mut PgConnection, actor: i32, id: i32) -> Result<()> {
    query("INSERT INTO revisions(listing,actor,snapshot) SELECT id,$1,to_jsonb(item)-'search' FROM listings item WHERE id=$2").bind(actor).bind(id).execute(conn).await?;
    Ok(())
}
async fn quota(
    conn: &mut PgConnection,
    owner: i32,
    company: Option<&Data>,
    category: &str,
    id: i32,
    consume: bool,
) -> Result<()> {
    if let Some(firm) = company {
        let count:i64=scalar("SELECT count(*) FROM listings WHERE company=$1 AND id<>$2 AND status IN ('published','pending')").bind(firm.int("id")?).bind(id).fetch_one(&mut *conn).await?;
        if !firm.flag("active") || count >= i64::from(firm.int("capacity")?) {
            return Err(bad("Тариф истёк или количество объявлений исчерпано"));
        }
    } else {
        query("SELECT id FROM accounts WHERE id=$1 FOR UPDATE")
            .bind(owner)
            .execute(&mut *conn)
            .await?;
        let over:bool=scalar("SELECT active_limit<=(SELECT count(*) FROM listings WHERE uid=$1 AND company IS NULL AND category=$2 AND id<>$3 AND status IN ('published','pending')) OR period_limit<=(SELECT count(DISTINCT listing) FROM revisions JOIN listings ON listings.id=listing WHERE uid=$1 AND company IS NULL AND listings.category=$2 AND listing<>$3 AND snapshot->>'status'='published' AND at>now()-interval '30 days') FROM categories WHERE slug=$2").bind(owner).bind(category).bind(id).fetch_one(&mut *conn).await?;
        if over&&consume&&query("UPDATE credits SET balance=balance-1 WHERE uid=$1 AND product='extra' AND balance>0").bind(owner).execute(conn).await?.rows_affected()==0{return Err(bad("Бесплатный лимит исчерпан. Купите дополнительную публикацию или освободите место."))}
    }
    Ok(())
}
fn coordinate(data: &Data, key: &str, max: f64) -> Result<Option<f64>> {
    if data[key].is_null() || data[key] == "" {
        return Ok(None);
    }
    data[key]
        .as_f64()
        .or_else(|| data.text(key).parse().ok())
        .filter(|value| value.abs() <= max)
        .map(Some)
        .ok_or_else(|| bad("Неверные координаты"))
}
/// Insert or revise a listing without exposing publication or billing fields to the caller.
pub(super) async fn save(
    conn: &mut PgConnection,
    user: &User,
    data: &Data,
    external: Option<&str>,
) -> Result<i32> {
    let id = data.number("id").unwrap_or(0);
    let company = data.number("company");
    let previous = if id > 0 {
        let item = owned(conn, user.id, id).await?;
        if item.number("company") != company {
            return Err(denied());
        }
        item
    } else {
        Data::Null
    };
    let firm = if let Some(company) = company {
        Some(membership(conn, user.id, company, true).await?)
    } else {
        None
    };
    let category = data.required("category", 48)?;
    query("LOCK TABLE categories IN SHARE MODE")
        .execute(&mut *conn)
        .await?;
    let info: Data =
        scalar("SELECT to_jsonb(cat) FROM category_paths cat WHERE slug=$1 AND enabled")
            .bind(category)
            .fetch_optional(&mut *conn)
            .await?
            .ok_or_else(|| bad("Выберите доступную категорию"))?;
    let status = match data.text("status") {
        "draft" => "draft",
        "sold" if external.is_some() => "sold",
        _ => "pending",
    };
    let title = data.required("title", 140)?;
    let city = data.text("city");
    let description = data.text("description");
    guard::check_listing(title, description)?;
    let price = data["price"]
        .as_i64()
        .or_else(|| data.text("price").parse().ok())
        .unwrap_or(0);
    let stock = if data["stock"].is_null() {
        1
    } else {
        data.int("stock")?
    };
    let (make, model, year, km) = (
        data.text("make"),
        data.text("model"),
        data.number("year"),
        data.number("km"),
    );
    let vin = data.text("vin").to_ascii_uppercase();
    if city.len() > 180
        || description.chars().count() > 8000
        || make.len() > 160
        || model.len() > 160
        || price < 0
        || stock < 0
        || year.is_some_and(|year| !(1885..=2030).contains(&year))
        || km.is_some_and(|km| km < 0)
    {
        return Err(bad(
            "Проверьте размер описания, пробег, год, цену и остаток",
        ));
    }
    if !vin.is_empty()
        && (vin.len() != 17
            || !vin
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() && !b"IOQ".contains(&ch)))
    {
        return Err(bad(
            "VIN должен содержать 17 латинских букв и цифр без I, O и Q",
        ));
    }
    let attrs = if data["attrs"].is_object() {
        data["attrs"].clone()
    } else if !data.text("attrs").is_empty() {
        serde_json::from_str(data.text("attrs")).map_err(|_| bad("Неверный формат attrs"))?
    } else {
        json!({})
    };
    for (key, value) in attrs
        .as_object()
        .ok_or_else(|| bad("Неверные характеристики"))?
    {
        let format = &info["fields"][key];
        let text = value.as_str().unwrap_or("");
        if format.is_null()
            || text.is_empty()
            || text.len() > 600
            || format
                .as_array()
                .is_some_and(|items| !items.contains(value))
            || format == "number" && !text.parse::<f64>().is_ok_and(|num| num.is_finite())
        {
            return Err(bad(&format!("Проверьте характеристику: {key}")));
        }
    }
    let media: Vec<Uuid> = if data["media"].is_null() {
        serde_json::from_value(previous["media"].clone()).unwrap_or_default()
    } else {
        serde_json::from_value(data["media"].clone()).map_err(|_| bad("Неверный список фото"))?
    };
    if media.len() > 16 {
        return Err(bad("Максимум 16 фото"));
    }
    for photo in &media {
        if !previous["media"]
            .as_array()
            .is_some_and(|items| items.contains(&json!(photo)))
            && !scalar::<_, bool>("SELECT EXISTS(SELECT FROM images WHERE id=$1 AND uid=$2)")
                .bind(photo)
                .bind(user.id)
                .fetch_one(&mut *conn)
                .await?
        {
            return Err(denied());
        }
    }
    if status == "pending" {
        forms::required(&info, data, &attrs, !media.is_empty())?;
        if city.is_empty()
            || price <= 0
            || stock < 1
            || info.flag("vehicle") && (make.is_empty() || model.is_empty() || year.is_none())
        {
            return Err(bad(
                "Укажите город, цену и остаток, для техники — марку, модель и год",
            ));
        }
        let reserved = matches!(previous.text("status"), "pending" | "published")
            && previous.text("category") == category;
        quota(conn, user.id, firm.as_ref(), category, id, !reserved).await?;
        if info.flag("vehicle") && vin.is_empty() {
            let key = catalog::normalize(&format!("{make} {model} {city} {year:?} {km:?} {price}"));
            query("SELECT pg_advisory_xact_lock(hashtext($1))")
                .bind(key)
                .execute(&mut *conn)
                .await?;
            let duplicate:bool=scalar("SELECT EXISTS(SELECT FROM listings WHERE id<>$1 AND lower(make)=lower($2) AND lower(model)=lower($3) AND lower(city)=lower($4) AND year=$5 AND km IS NOT DISTINCT FROM $6 AND price=$7 AND status IN ('published','pending'))").bind(id).bind(make).bind(model).bind(city).bind(year).bind(km).bind(price).fetch_one(&mut *conn).await?;
            if duplicate {
                return Err(bad(
                    "Найдено похожее предложение. Укажите VIN для различения техники.",
                ));
            }
        }
    }
    let search = catalog::document(title, make, model, description, &attrs);
    let sql = if id > 0 {
        "UPDATE listings SET category=$1,title=$2,description=$3,make=$4,model=$5,year=$6,km=$7,vin=$8,city=$9,price=$10,stock=$11,attrs=$12,media=$13,status=$14,search=$15,lat=$16,lon=$17,make_key=$18,model_key=$19,auto_expired=false,reason='',updated=now() WHERE id=$20 RETURNING id"
    } else {
        "INSERT INTO listings(category,title,description,make,model,year,km,vin,city,price,stock,attrs,media,status,search,lat,lon,make_key,model_key,uid,company,external) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22) RETURNING id"
    };
    let family = match (info.text("root_slug"), attrs.text("Вид")) {
        ("parts", _) => Some("part"),
        ("tires", "Диски") => Some("rim"),
        ("tires", "Комплект") => Some("wheel"),
        ("tires", _) => Some("tire"),
        _ => None,
    };
    let mut insert = scalar(sql)
        .bind(category)
        .bind(title)
        .bind(description)
        .bind(make)
        .bind(model)
        .bind(year)
        .bind(km)
        .bind(vin)
        .bind(city)
        .bind(price)
        .bind(stock)
        .bind(attrs)
        .bind(media)
        .bind(status)
        .bind(search)
        .bind(coordinate(data, "lat", 90.)?)
        .bind(coordinate(data, "lon", 180.)?)
        .bind(catalog::normalize(make))
        .bind(catalog::normalize(model));
    insert = if id > 0 {
        insert.bind(id)
    } else {
        insert.bind(user.id).bind(company).bind(external)
    };
    let saved = insert.fetch_one(&mut *conn).await?;
    if !data["fits"].is_null() || !data["fitment_details"].is_null() || family.is_none() {
        query("DELETE FROM fitment WHERE listing=$1")
            .bind(saved)
            .execute(&mut *conn)
            .await?;
        if let Some(family) = family {
            if !data["fits"].is_null() {
                let ids: Vec<i32> = if data["fits"].is_string() {
                    data.text("fits")
                        .split('|')
                        .filter(|s| !s.is_empty())
                        .map(|part| part.parse::<i32>())
                        .collect::<std::result::Result<_, _>>()
                        .map_err(|_| bad("Неверные коды совместимости"))?
                } else {
                    serde_json::from_value(data["fits"].clone())
                        .map_err(|_| bad("Неверные коды совместимости"))?
                };
                if ids.len() > 100 {
                    return Err(bad("До 100 моделей на позицию"));
                }
                if !ids.is_empty() {
                    let matched=query("INSERT INTO fitment(listing,model_id,family) SELECT $1,id,$3 FROM models WHERE id=ANY($2) AND approved").bind(saved).bind(&ids).bind(family).execute(&mut *conn).await?;
                    if matched.rows_affected() != ids.len() as u64 {
                        return Err(bad("Укажите разные модели из утверждённого каталога"));
                    }
                }
            }
            if let Some(details) = data["fitment_details"].as_array() {
                if details.len() > 100 {
                    return Err(bad("До 100 записей применяемости на позицию"));
                }
                for row in details {
                    let model_id = row.int("model_id")?;
                    let version_id = row.number("version_id");
                    let year_from = row.number("year_from");
                    let year_to = row.number("year_to");
                    let engine = row.text("engine");
                    let axle = row.text("axle");
                    if !matches!(axle, "" | "front" | "rear" | "all")
                        || engine.chars().count() > 80
                        || year_from.is_some_and(|y| !(1885..=2030).contains(&y))
                        || year_to.is_some_and(|y| !(1885..=2030).contains(&y))
                        || matches!((year_from,year_to), (Some(start),Some(end)) if start>end)
                    {
                        return Err(bad("Проверьте параметры расширенной применяемости"));
                    }
                    let inserted = query(
                        "INSERT INTO fitment(listing,model_id,family,version_id,year_from,year_to,engine,axle)
                         SELECT $1,id,$8,$3,$4,$5,$6,$7 FROM models WHERE id=$2 AND approved
                         ON CONFLICT(listing,model_id) DO UPDATE SET
                            version_id=excluded.version_id,year_from=excluded.year_from,year_to=excluded.year_to,
                            engine=excluded.engine,axle=excluded.axle",
                    )
                    .bind(saved)
                    .bind(model_id)
                    .bind(version_id)
                    .bind(year_from)
                    .bind(year_to)
                    .bind(engine)
                    .bind(axle)
                    .bind(family)
                    .execute(&mut *conn)
                    .await?;
                    if inserted.rows_affected() == 0 {
                        return Err(bad("Укажите модель из утверждённого каталога"));
                    }
                }
            }
        }
    } else if id > 0 {
        query("UPDATE fitment SET family=$2 WHERE listing=$1 AND family<>$2")
            .bind(saved)
            .bind(family)
            .execute(&mut *conn)
            .await?;
    }
    snapshot(conn, user.id, saved).await?;
    Ok(saved)
}
/// Apply a paid renewal or promotion only to a still eligible, previously published offer.
pub(super) async fn apply_service(
    conn: &mut PgConnection,
    uid: i32,
    id: i32,
    product: &str,
) -> Result<bool> {
    use sqlx::Connection;
    let renew = product == "renew";
    let item = match owned(conn, uid, id).await {
        Ok(item) => item,
        Err(error) if error.0 == StatusCode::FORBIDDEN => return Ok(false),
        Err(error) => return Err(error),
    };
    let restore = renew && item["status"] == "archived" && item.flag("auto_expired");
    if item["status"] != "published" && !restore {
        return Ok(false);
    }
    if let Some(company) = item.number("company") {
        let available:bool=scalar("SELECT valid_until>now() AND capacity>(SELECT count(*) FROM listings WHERE company=$1 AND id<>$2 AND status IN ('published','pending')) FROM companies JOIN plans ON code=plan WHERE id=$1").bind(company).bind(id).fetch_one(&mut *conn).await?;
        if !available {
            return Ok(false);
        }
    } else if restore {
        query("SELECT id FROM accounts WHERE id=$1 FOR UPDATE")
            .bind(uid)
            .fetch_one(&mut *conn)
            .await?;
        let free:bool=scalar("SELECT active_limit>(SELECT count(*) FROM listings WHERE company IS NULL AND uid=$1 AND category=$2 AND status IN ('published','pending')) FROM categories WHERE slug=$2").bind(uid).bind(item.text("category")).fetch_one(&mut *conn).await?;
        if !free {
            return Ok(false);
        }
    }
    let mut savepoint = conn.begin().await?;
    let sql = match product {
        "renew" => {
            "UPDATE listings SET status='published',auto_expired=false,expires=greatest(expires,now())+interval '30 days' WHERE id=$1"
        }
        "highlight" => {
            "UPDATE listings SET highlighted=greatest(highlighted,now())+interval '7 days',updated=now() WHERE id=$1"
        }
        _ => {
            "UPDATE listings SET boosted=greatest(boosted,now())+interval '7 days',updated=now() WHERE id=$1"
        }
    };
    if let Err(error) = query(sql).bind(id).execute(&mut *savepoint).await {
        if error
            .as_database_error()
            .is_some_and(|cause| cause.constraint() == Some("vin_active"))
        {
            savepoint.rollback().await?;
            return Ok(false);
        }
        return Err(error.into());
    }
    if !scalar::<_, bool>("SELECT EXISTS(SELECT FROM public_offers WHERE id=$1)")
        .bind(id)
        .fetch_one(&mut *savepoint)
        .await?
    {
        savepoint.rollback().await?;
        return Ok(false);
    }
    snapshot(&mut savepoint, uid, id).await?;
    savepoint.commit().await?;
    Ok(true)
}

/// Apply a moderated state change; only pending listings can enter public results.
pub(super) async fn transition(conn: &mut PgConnection, user: &User, data: &Data) -> Result<()> {
    let id = data.int("id")?;
    let status = data.text("status");
    if matches!(status, "published" | "rejected") {
        user.moderate()?;
        let item: Data = scalar(
            "SELECT to_jsonb(item) FROM listings item WHERE id=$1 AND status='pending' FOR UPDATE",
        )
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
        if status == "published" {
            let info: Data =
                scalar("SELECT to_jsonb(cat) FROM category_paths cat WHERE slug=$1 AND enabled")
                    .bind(item.text("category"))
                    .fetch_optional(&mut *conn)
                    .await?
                    .ok_or_else(|| bad("Недоступная категория"))?;
            forms::required(
                &info,
                &item,
                &item["attrs"],
                !item["media"][0].is_null() || !item["demo_photo"].is_null(),
            )?;
        }
        if status == "published"
            && let Some(company) = item.number("company")
        {
            let firm = membership(conn, item.int("uid")?, company, true).await?;
            quota(
                conn,
                item.int("uid")?,
                Some(&firm),
                item.text("category"),
                id,
                false,
            )
            .await?;
        }
        let body = if status == "published" {
            "Объявление опубликовано"
        } else {
            "Объявление отклонено"
        };
        notify(
            conn,
            item.int("uid")?,
            &format!("{body}: {}. {}", item.text("title"), data.text("reason")),
            "/account",
        )
        .await?;
    } else if matches!(status, "sold" | "archived") {
        if user.moderate().is_err() {
            owned(conn, user.id, id).await?;
        }
    } else {
        return Err(bad("Недоступный переход"));
    }
    let updated=query("UPDATE listings SET status=$2,auto_expired=false,reason=left($3,500),updated=now(),expires=CASE WHEN $2='published' THEN greatest(expires,now()+interval '30 days') ELSE expires END WHERE id=$1").bind(id).bind(status).bind(data.text("reason")).execute(&mut *conn).await?;
    if updated.rows_affected() == 0 {
        return Err(absent());
    }
    if status == "published" {
        query("INSERT INTO alerts(uid,body,link)
            SELECT DISTINCT searches.uid,'Новое предложение: '||item.title,'/offer/'||item.id
            FROM searches CROSS JOIN public_offers item JOIN listings source ON source.id=item.id WHERE item.id=$1
            AND (((searches.make_key='' OR searches.make_key=source.make_key)
              AND (searches.model_key='' OR searches.model_key=source.model_key)
              AND (coalesce(filters->>'f_Поколение','')='' OR filters->>'f_Поколение'=item.attrs->>'Поколение'))
              OR (filters->>'alt_make_key'=source.make_key
              AND (filters->>'alt_model_key'='' OR filters->>'alt_model_key'=source.model_key)
              AND (coalesce(filters->>'alt_generation','')='' OR filters->>'alt_generation'=item.attrs->>'Поколение')))
            AND (coalesce(filters->>'category','')='' OR item.category IN (SELECT category_tree(filters->>'category')))
            AND (coalesce(filters->>'city','')='' OR lower(filters->>'city')=lower(item.city))
            AND (coalesce(filters->>'seller_type','')='' OR filters->>'seller_type'=item.seller_type)
            AND NOT EXISTS (SELECT FROM regexp_split_to_table(coalesce(filters->>'term',''),' ') word WHERE item.search NOT LIKE '%'||word||'%')
            AND item.price BETWEEN coalesce((filters->>'floor')::bigint,0) AND coalesce((filters->>'ceiling')::bigint,9223372036854775807)
            AND (filters->>'start' IS NULL OR item.year>=(filters->>'start')::int)
            AND (filters->>'end' IS NULL OR item.year<=(filters->>'end')::int)
            AND (filters->>'mileage' IS NULL OR item.km<=(filters->>'mileage')::int)
            AND (filters->>'km_min' IS NULL OR item.km>=(filters->>'km_min')::int)
            AND (coalesce(filters->>'photo','')<>'on' OR item.demo_photo IS NOT NULL OR cardinality(item.media)>0)
            AND matches_ranges(item.attrs,filters)
            AND (filters->>'vehicle' IS NULL OR EXISTS(SELECT FROM fitment part WHERE listing=item.id AND model_id=(filters->>'vehicle')::int
                 AND fits_vehicle(part,(filters->>'vehicle_year')::int,filters->>'fits_axle',filters->>'fits_engine')))
            AND (filters->>'radius_km' IS NULL OR (item.lat IS NOT NULL AND item.lon IS NOT NULL
                AND 6371.0 * 2.0 * asin(sqrt(least(1.0,
                    power(sin(radians(item.lat - (filters->>'center_lat')::float8) / 2.0), 2)
                    + cos(radians((filters->>'center_lat')::float8)) * cos(radians(item.lat))
                    * power(sin(radians(item.lon - (filters->>'center_lon')::float8) / 2.0), 2)
                ))) <= (filters->>'radius_km')::float8))
            AND NOT EXISTS(SELECT FROM jsonb_each_text(filters) entry WHERE left(entry.key,2)='f_' AND entry.key<>'f_Поколение' AND entry.value<>'' AND (item.attrs->>substr(entry.key,3)) IS DISTINCT FROM entry.value)")
            .bind(id).execute(&mut *conn).await?;
    }
    snapshot(conn, user.id, id).await?;
    log(conn, user.id, status, id).await
}
/// Dispatch authenticated seller, saved-search and collection operations.
pub(super) async fn command(app: &App, user: &User, action: &str, data: &Data) -> Result<Data> {
    let mut tx = app.db.begin().await?;
    let conn = &mut *tx;
    let result = match action {
        "save" => json!({"id":save(conn,user,data,None).await?}),
        "clone" => {
            let source_id = data.int("id")?;
            owned(conn, user.id, source_id).await?;
            let new_id: i32 = scalar(
                "INSERT INTO listings(uid,company,category,title,description,make,model,year,km,vin,city,lat,lon,price,stock,attrs,media,status,search,make_key,model_key)
                 SELECT $1,company,category,title,description,make,model,year,km,'',city,lat,lon,price,stock,attrs,media,'draft',search,make_key,model_key
                 FROM listings WHERE id=$2 RETURNING id",
            )
            .bind(user.id)
            .bind(source_id)
            .fetch_one(&mut *conn)
            .await?;
            query("INSERT INTO fitment(listing,model_id,family,version_id,year_from,year_to,engine,axle) SELECT $1,model_id,family,version_id,year_from,year_to,engine,axle FROM fitment WHERE listing=$2 ON CONFLICT DO NOTHING")
                .bind(new_id)
                .bind(source_id)
                .execute(&mut *conn)
                .await?;
            snapshot(conn, user.id, new_id).await?;
            json!({"id": new_id})
        }
        "transition" => {
            transition(conn, user, data).await?;
            json!({"ok":true})
        }
        "mine" => {
            let rows:Vec<Data>=scalar("SELECT to_jsonb(item)-'search' FROM listings item WHERE uid=$1 AND company IS NULL ORDER BY updated DESC LIMIT 200").bind(user.id).fetch_all(conn).await?;
            json!(rows)
        }
        "history" => {
            let id = data.int("id")?;
            owned(conn, user.id, id).await?;
            let rows: Vec<Data> =
                scalar("SELECT snapshot FROM revisions WHERE listing=$1 ORDER BY id DESC LIMIT 50")
                    .bind(id)
                    .fetch_all(conn)
                    .await?;
            json!(rows)
        }
        "contact" => {
            let phone:String=scalar("UPDATE listings item SET contacts=contacts+1 FROM accounts person WHERE item.id=$1 AND person.id=item.uid AND item.id IN (SELECT id FROM public_offers) RETURNING person.phone").bind(data.int("id")?).fetch_one(conn).await?;
            json!({"phone":phone})
        }
        "mark" => {
            let kind = data.text("kind");
            if !matches!(kind, "favorite" | "compare") {
                return Err(bad("Тип списка"));
            }
            let sql = if data.flag("remove") {
                "DELETE FROM saved WHERE uid=$1 AND listing=$2 AND kind=$3"
            } else {
                "INSERT INTO saved SELECT $1,id,$3 FROM public_offers WHERE id=$2 ON CONFLICT DO NOTHING"
            };
            query(sql)
                .bind(user.id)
                .bind(data.int("id")?)
                .bind(kind)
                .execute(conn)
                .await?;
            json!({"ok":true})
        }
        "collection" => {
            let rows:Vec<Data>=scalar("SELECT to_jsonb(item)-'search' FROM saved JOIN public_offers item ON id=listing WHERE uid=$1 AND kind=$2 ORDER BY item.id DESC LIMIT 100").bind(user.id).bind(data.text("kind")).fetch_all(conn).await?;
            json!(rows)
        }
        "subscribe" => {
            let mut filters = data["filters"].clone();
            if !filters.is_object() || filters.to_string().len() > 3000 {
                return Err(bad("Проверьте параметры"));
            }
            if let Some(map) = filters.as_object_mut() {
                map.retain(|key, value| {
                    (key.starts_with("f_")
                        || key.starts_with("lo_")
                        || key.starts_with("hi_")
                        || matches!(
                            key.as_str(),
                            "q" | "make"
                                | "alt_make"
                                | "alt_model"
                                | "alt_generation"
                                | "model"
                                | "category"
                                | "seller_type"
                                | "max"
                                | "min"
                                | "from"
                                | "to"
                                | "km"
                                | "km_min"
                                | "photo"
                                | "city"
                                | "fits"
                                | "fits_year"
                                | "fits_axle"
                                | "fits_engine"
                                | "lat"
                                | "lon"
                                | "radius"
                        ))
                        && !value.is_null()
                        && value != ""
                });
            }
            for (key, bound) in catalog::ranges(&filters)?.as_object().unwrap() {
                filters[key] = bound.clone();
            }
            if filters.flag("photo") {
                filters["photo"] = json!("on");
            }
            if !filters.text("alt_make").is_empty() {
                filters["alt_make_key"] = json!(catalog::normalize(filters.text("alt_make")));
                filters["alt_model_key"] = json!(catalog::normalize(filters.text("alt_model")));
            }
            filters["term"] = json!(
                catalog::normalize(filters.text("q"))
                    .split_whitespace()
                    .take(8)
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            filters["ceiling"] = json!(catalog::price_bound(&filters, "max")?);
            filters["floor"] = json!(catalog::price_bound(&filters, "min")?);
            for (source, target) in [
                ("from", "start"),
                ("to", "end"),
                ("km", "mileage"),
                ("fits", "vehicle"),
                ("fits_year", "vehicle_year"),
            ] {
                filters[target] = json!(filters.number(source));
            }
            if let (Ok(Some(lat)), Ok(Some(lon)), Some(radius)) = (
                coordinate(&filters, "lat", 90.0),
                coordinate(&filters, "lon", 180.0),
                filters.number("radius").filter(|r| *r > 0 && *r <= 5000),
            ) {
                filters["center_lat"] = json!(lat);
                filters["center_lon"] = json!(lon);
                filters["radius_km"] = json!(radius);
            }
            query("INSERT INTO searches(uid,filters,make_key,model_key) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
                .bind(user.id)
                .bind(&filters)
                .bind(catalog::normalize(filters.text("make")))
                .bind(catalog::normalize(filters.text("model")))
                .execute(conn)
                .await?;
            json!({"ok":true})
        }
        _ => {
            query("DELETE FROM searches WHERE uid=$1 AND id=$2")
                .bind(user.id)
                .bind(data.int("id")?)
                .execute(conn)
                .await?;
            json!({"ok":true})
        }
    };
    tx.commit().await?;
    Ok(result)
}

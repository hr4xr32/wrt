//! Dealer and store workspaces. All feed writes use the same policy as individual listings.
use super::*;
use listings::{membership, save, snapshot};
use sha2::{Digest, Sha256};

#[path = "sync.rs"]
mod sync;

/// Run the durable inventory queue for this server instance.
pub(super) async fn run_sync(app: Shared) {
    sync::run(app).await;
}

/// Public company card with dealer network hierarchy and branch geo coordinates.
pub(super) async fn public(app: &App, data: &Data) -> Result<Data> {
    let id = data.int("id")?;
    let mut card:Data=scalar("SELECT jsonb_build_object('id',id,'name',name,'kind',kind,'profile',profile,'parent_company_id',parent_company_id,'lat',lat,'lon',lon,'branches_geo',branches_geo) FROM companies WHERE id=$1 AND enabled").bind(id).fetch_one(&app.db).await?;
    let reviews:Vec<Data>=scalar("SELECT jsonb_build_object('name',name,'rating',rating,'body',body) FROM reviews JOIN accounts ON uid=id WHERE company=$1 AND approved").bind(id).fetch_all(&app.db).await?;
    let names: Vec<String> =
        scalar("SELECT name FROM members JOIN accounts ON uid=id WHERE company=$1 AND NOT deleted")
            .bind(id)
            .fetch_all(&app.db)
            .await?;
    let children: Vec<Data> = scalar("SELECT jsonb_build_object('id',id,'name',name,'kind',kind,'lat',lat,'lon',lon,'address',coalesce(profile->>'address','')) FROM companies WHERE parent_company_id=$1 AND enabled ORDER BY name").bind(id).fetch_all(&app.db).await?;
    if let Some(pid) = card.number("parent_company_id") {
        let parent: Option<Data> = scalar("SELECT jsonb_build_object('id',id,'name',name,'kind',kind) FROM companies WHERE id=$1 AND enabled").bind(pid).fetch_optional(&app.db).await?;
        card["parent_company"] = parent.unwrap_or(Data::Null);
    }
    card["children"] = json!(children);
    card["reviews"] = json!(reviews);
    card["team"] = json!(names);
    Ok(card)
}

/// Return enabled organizations and their branches with coordinates for the interactive map layer.
pub(super) async fn map_points(app: &App, data: &Data) -> Result<Data> {
    let kind = data.text("kind");
    let q = data.text("q").to_lowercase();
    let rows: Vec<Data> = scalar(
        "SELECT jsonb_build_object(
            'id', c.id,
            'name', c.name,
            'kind', c.kind,
            'address', coalesce(c.profile->>'address',''),
            'phone', coalesce(c.profile->>'phone',''),
            'lat', c.lat,
            'lon', c.lon,
            'branches_geo', c.branches_geo,
            'parent_company_id', c.parent_company_id,
            'listings_count', (SELECT count(*) FROM public_offers o WHERE o.company=c.id),
            'rating', (SELECT round(avg(r.rating)::numeric, 1) FROM reviews r WHERE r.company=c.id AND r.approved)
         ) FROM companies c
         WHERE c.enabled AND ($1='' OR c.kind=$1)
         ORDER BY c.id DESC LIMIT 300",
    )
    .bind(kind)
    .fetch_all(&app.db)
    .await?;
    let mut points = Vec::new();
    for c in rows {
        let cname = c.text("name").to_owned();
        let caddr = c.text("address").to_owned();
        if !q.is_empty() && !cname.to_lowercase().contains(&q) && !caddr.to_lowercase().contains(&q)
        {
            continue;
        }
        if let (Some(lat), Some(lon)) = (c["lat"].as_f64(), c["lon"].as_f64()) {
            points.push(json!({
                "company_id": c["id"],
                "name": cname,
                "kind": c["kind"],
                "address": caddr,
                "phone": c["phone"],
                "lat": lat,
                "lon": lon,
                "branch": false,
                "listings_count": c["listings_count"],
                "rating": c["rating"],
                "parent_company_id": c["parent_company_id"],
            }));
        }
        if let Some(branches) = c["branches_geo"].as_array() {
            for b in branches {
                if let (Some(lat), Some(lon)) = (b["lat"].as_f64(), b["lon"].as_f64()) {
                    let bname = b.text("name");
                    points.push(json!({
                        "company_id": c["id"],
                        "name": if bname.is_empty() { cname.clone() } else { format!("{cname} — {bname}") },
                        "kind": c["kind"],
                        "address": b.text("address"),
                        "phone": c["phone"],
                        "lat": lat,
                        "lon": lon,
                        "branch": true,
                        "listings_count": c["listings_count"],
                        "rating": c["rating"],
                        "parent_company_id": c["parent_company_id"],
                    }));
                }
            }
        }
    }
    Ok(json!(points))
}

/// Execute a queued background feed import job on behalf of an organization member.
pub(super) async fn run_feed_job(
    app: &App,
    uid: i32,
    company: i32,
    format: &str,
    payload: &str,
    sync: bool,
) -> Result<Data> {
    let mut tx = app.db.begin().await?;
    let user = User {
        id: uid,
        role: "user".into(),
        perms: Vec::new(),
    };
    let firm = membership(&mut tx, uid, company, true).await?;
    check_plan(&firm)?;
    let report = import(
        app,
        &mut tx,
        &user,
        company,
        Batch {
            format,
            payload,
            sync,
            automatic: false,
        },
    )
    .await?;
    query("INSERT INTO imports(company,uid,format,sync,payload,report) VALUES($1,$2,$3,$4,$5,$6)")
        .bind(company)
        .bind(uid)
        .bind(format)
        .bind(sync)
        .bind(payload)
        .bind(&report)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(report)
}

fn check_plan(firm: &Data) -> Result<()> {
    if !firm.flag("active") || !firm.flag("feed") {
        return Err(bad("Импорт не входит в действующий тариф"));
    }
    Ok(())
}

struct Batch<'a> {
    format: &'a str,
    payload: &'a str,
    sync: bool,
    automatic: bool,
}

fn extract_photo_urls(row: &Data) -> Vec<String> {
    for key in ["images", "photos", "photo_urls"] {
        if let Some(arr) = row[key].as_array() {
            return arr
                .iter()
                .filter_map(|v| v.as_str().map(str::trim))
                .filter(|s| !s.is_empty())
                .take(10)
                .map(str::to_owned)
                .collect();
        }
        if let Some(raw) = row[key].as_str() {
            let urls: Vec<String> = raw
                .split([',', ';', '\n', ' '])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .take(10)
                .map(str::to_owned)
                .collect();
            if !urls.is_empty() {
                return urls;
            }
        }
    }
    Vec::new()
}

async fn import(
    app: &App,
    conn: &mut PgConnection,
    user: &User,
    company: i32,
    batch: Batch<'_>,
) -> Result<Data> {
    query("SAVEPOINT batch").execute(&mut *conn).await?;
    let report = match feed(app, conn, user, company, batch).await {
        Ok(report) => report,
        Err(error) => {
            query("ROLLBACK TO SAVEPOINT batch")
                .execute(&mut *conn)
                .await?;
            json!({"error":error.1.replace('\0', "").chars().take(500).collect::<String>(),"count":0})
        }
    };
    query("RELEASE SAVEPOINT batch").execute(conn).await?;
    Ok(report)
}

async fn feed(
    app: &App,
    conn: &mut PgConnection,
    user: &User,
    company: i32,
    batch: Batch<'_>,
) -> Result<Data> {
    let mut seen = std::collections::HashSet::new();
    let mut unchanged = 0;
    let mut photos_added = 0usize;
    let mut photo_errors: Vec<String> = Vec::new();
    let rows = catalog::parse(batch.format, batch.payload)?;
    for (index, mut row) in rows.into_iter().enumerate() {
        let result = async {
            let key = row.required("external", 100)?.to_owned();
            if !seen.insert(key.clone()) {
                return Err(bad("Повтор external в одном файле"));
            }
            let id: Option<i32> =
                scalar("SELECT id FROM listings WHERE company=$1 AND external=$2 FOR UPDATE")
                    .bind(company)
                    .bind(&key)
                    .fetch_optional(&mut *conn)
                    .await?;
            let digest = batch.automatic.then(|| Sha256::digest(row.to_string()).to_vec());
            if let Some(digest) = &digest {
                row.int("stock")?;
                if let Some(id) = id {
                    let previous: Option<Vec<u8>> = scalar("SELECT digest FROM inventory_fingerprints WHERE listing=$1")
                        .bind(id).fetch_optional(&mut *conn).await?;
                    if previous.as_ref() == Some(digest) {
                        unchanged += 1;
                        return Ok(());
                    }
                    if scalar::<_, bool>("SELECT EXISTS(SELECT FROM orders WHERE listing=$1 AND status='new')")
                        .bind(id).fetch_one(&mut *conn).await? {
                        return Err(bad("Сначала завершите или отмените заказ по этой позиции"));
                    }
                }
            }
            row["id"] = json!(id);
            row["company"] = json!(company);
            row["status"] = if row.number("stock") == Some(0) || row.text("status") == "sold" {
                json!("sold")
            } else {
                json!("pending")
            };
            let photo_urls = extract_photo_urls(&row);
            if !photo_urls.is_empty() {
                let mut uploaded: Vec<Uuid> = Vec::new();
                for url in photo_urls {
                    match media::import_from_url(app, user.id, &url).await {
                        Ok(pid) => {
                            uploaded.push(pid);
                            photos_added += 1;
                        }
                        Err(err) => {
                            if photo_errors.len() < 20 {
                                photo_errors.push(format!("{key}: {}", err.1));
                            }
                        }
                    }
                }
                if !uploaded.is_empty() {
                    row["media"] = json!(uploaded);
                }
            }
            let saved = save(conn, user, &row, Some(&key)).await?;
            if let Some(digest) = digest {
                query("INSERT INTO inventory_fingerprints(listing,digest) VALUES($1,$2) ON CONFLICT(listing) DO UPDATE SET digest=excluded.digest")
                    .bind(saved).bind(digest).execute(&mut *conn).await?;
            } else if id.is_some() {
                query("DELETE FROM inventory_fingerprints WHERE listing=$1")
                    .bind(saved).execute(&mut *conn).await?;
            }
            Ok(())
        }
        .await;
        if let Err(error) = result {
            return Err(bad(&format!("Строка {}: {}", index + 1, error.1)));
        }
    }
    let count = seen.len();
    let mut archived = 0;
    if batch.sync {
        let ids:Vec<i32>=scalar("UPDATE listings SET status='archived',auto_expired=false,updated=now() WHERE company=$1 AND external IS NOT NULL AND external<>ALL($2) AND (auto_expired OR status NOT IN ('sold','archived')) RETURNING id").bind(company).bind(seen.into_iter().collect::<Vec<_>>()).fetch_all(&mut *conn).await?;
        archived = ids.len();
        query("DELETE FROM inventory_fingerprints WHERE listing=ANY($1)")
            .bind(&ids)
            .execute(&mut *conn)
            .await?;
        for id in ids {
            snapshot(conn, user.id, id).await?;
        }
    }
    let mut report = json!({"count":count,"archived":archived});
    if batch.automatic {
        report["unchanged"] = json!(unchanged);
    }
    if photos_added > 0 || !photo_errors.is_empty() {
        report["photos_added"] = json!(photos_added);
        report["photo_errors"] = json!(photo_errors);
    }
    Ok(report)
}

async fn office(conn: &mut PgConnection, mut firm: Data) -> Result<Data> {
    let company = firm.int("id")?;
    for (name, sql) in [
        (
            "team",
            "SELECT jsonb_build_object('uid',uid,'name',name,'access',access) FROM members JOIN accounts ON id=uid WHERE company=$1",
        ),
        (
            "items",
            "SELECT to_jsonb(item)-'search' FROM listings item WHERE company=$1 ORDER BY updated DESC LIMIT 200",
        ),
        (
            "imports",
            "SELECT to_jsonb(run)-'payload'-'source' FROM imports run WHERE company=$1 AND source IS NULL ORDER BY id DESC LIMIT 25",
        ),
    ] {
        if firm["access"] == "support" && name != "team" {
            continue;
        }
        let rows: Vec<Data> = scalar(sql).bind(company).fetch_all(&mut *conn).await?;
        firm[name] = json!(rows);
    }
    firm["stats"]=scalar::<_,Data>("SELECT jsonb_build_object('active',count(*) FILTER(WHERE status='published'),'views',coalesce(sum(views),0),'contacts',coalesce(sum(contacts),0),'stock',coalesce(sum(stock) FILTER(WHERE status='published'),0)) FROM listings WHERE company=$1").bind(company).fetch_one(conn).await?;
    Ok(firm)
}

/// Create a workspace, manage seats, or process an atomic full/delta feed with retry history.
pub(super) async fn command(app: &App, user: &User, action: &str, data: &Data) -> Result<Data> {
    let mut tx = app.db.begin().await?;
    let company = if action == "organization" && data.number("company").is_none() {
        let kind = data.text("kind");
        if !matches!(kind, "dealer" | "shop" | "service") {
            return Err(bad("Выберите тип организации"));
        }
        let id: i32 =
            scalar("INSERT INTO companies(owner,name,kind,plan) VALUES($1,$2,$3,$4) RETURNING id")
                .bind(user.id)
                .bind(data.required("name", 80)?)
                .bind(kind)
                .bind(if kind == "shop" { "shop" } else { "business" })
                .fetch_one(&mut *tx)
                .await?;
        query("INSERT INTO members VALUES($1,$2,'owner')")
            .bind(id)
            .bind(user.id)
            .execute(&mut *tx)
            .await?;
        id
    } else {
        data.int("company")?
    };
    let firm = membership(&mut tx, user.id, company, action != "office").await?;
    let mut result = json!({"company":company});
    match action {
        "office" => return office(&mut tx, firm).await,
        "sync_status" | "sync_save" | "sync_stop" | "sync_run" => {
            result = sync::command(&mut tx, app.demo, user, &firm, action, data).await?;
            if action == "sync_status" {
                return Ok(result);
            }
        }
        "organization" => {
            if firm["access"] != "owner" {
                return Err(denied());
            }
            let mut profile = json!({});
            for key in [
                "about", "address", "hours", "phone", "special", "branches", "logo", "cover",
            ] {
                profile[key] = json!(data.text(key));
            }
            if profile.to_string().len() > 10000
                || data.text("branches").lines().count() + 1 > firm.int("branches")? as usize
            {
                return Err(bad("Слишком много филиалов или длинное описание"));
            }
            for key in ["logo", "cover"] {
                if !data.text(key).is_empty()
                    && !scalar::<_, bool>(
                        "SELECT EXISTS(SELECT FROM images WHERE id::text=$1 AND uid=$2)",
                    )
                    .bind(data.text(key))
                    .bind(user.id)
                    .fetch_one(&mut *tx)
                    .await?
                {
                    return Err(denied());
                }
            }
            let parse_coord = |key: &str, max: f64| -> Result<Option<f64>> {
                if data[key].is_null() || data[key] == "" {
                    return Ok(None);
                }
                data[key]
                    .as_f64()
                    .or_else(|| data.text(key).parse().ok())
                    .filter(|v| v.is_finite() && v.abs() <= max)
                    .map(Some)
                    .ok_or_else(|| bad("Неверные координаты организации"))
            };
            let lat = parse_coord("lat", 90.0)?;
            let lon = parse_coord("lon", 180.0)?;
            let parent_company_id = data.number("parent_company_id");
            if parent_company_id == Some(company) {
                return Err(bad("Организация не может быть головной сама для себя"));
            }
            let branches_geo = if data["branches_geo"].is_array() {
                let arr = data["branches_geo"].as_array().unwrap();
                if arr.len() > 50 {
                    return Err(bad("До 50 гео-филиалов"));
                }
                data["branches_geo"].clone()
            } else if !data.text("branches_geo").is_empty() {
                let parsed: Data = serde_json::from_str(data.text("branches_geo"))
                    .map_err(|_| bad("Неверный JSON в branches_geo"))?;
                if !parsed.is_array() || parsed.as_array().is_some_and(|a| a.len() > 50) {
                    return Err(bad("branches_geo должен быть массивом до 50 филиалов"));
                }
                parsed
            } else {
                firm["branches_geo"].clone()
            };
            query("UPDATE companies SET name=$2,profile=$3,lat=coalesce($4,lat),lon=coalesce($5,lon),parent_company_id=$6,branches_geo=$7 WHERE id=$1")
                .bind(company)
                .bind(data.required("name", 80)?)
                .bind(profile)
                .bind(lat)
                .bind(lon)
                .bind(parent_company_id)
                .bind(if branches_geo.is_array() { branches_geo } else { json!([]) })
                .execute(&mut *tx)
                .await?;
        }
        "member" => {
            if firm["access"] != "owner" {
                return Err(denied());
            }
            if let Some(uid) = data.number("remove") {
                query("DELETE FROM members WHERE company=$1 AND uid=$2 AND access<>'owner'")
                    .bind(company)
                    .bind(uid)
                    .execute(&mut *tx)
                    .await?;
            } else {
                let role = data.required("access", 10)?;
                if !matches!(role, "support" | "editor") {
                    return Err(denied());
                }
                let uid: i32 = scalar("SELECT id FROM accounts WHERE phone=$1 AND NOT deleted")
                    .bind(data.text("phone"))
                    .fetch_one(&mut *tx)
                    .await?;
                let count: i64 =
                    scalar("SELECT count(*) FROM members WHERE company=$1 AND uid<>$2")
                        .bind(company)
                        .bind(uid)
                        .fetch_one(&mut *tx)
                        .await?;
                if !firm.flag("active") || count >= i64::from(firm.int("seats")?) {
                    return Err(bad("Лимит сотрудников исчерпан"));
                }
                query("INSERT INTO members VALUES($1,$2,$3) ON CONFLICT(company,uid) DO UPDATE SET access=$3 WHERE members.access<>'owner'").bind(company).bind(uid).bind(role).execute(&mut *tx).await?;
            }
        }
        "bulk" => {
            for item in data["ids"]
                .as_array()
                .ok_or_else(|| bad("Выберите позиции"))?
            {
                let id = i32::try_from(item.as_i64().unwrap_or_default()).map_err(|_| denied())?;
                let row = listings::owned(&mut tx, user.id, id).await?;
                if row.number("company") != Some(company) {
                    return Err(denied());
                }
                listings::transition(&mut tx, user, &json!({"id":id,"status":"archived"})).await?;
            }
        }
        "import" | "retry" => {
            check_plan(&firm)?;
            let run: Data = if action == "retry" {
                scalar("SELECT to_jsonb(run) FROM imports run WHERE company=$1 AND id=$2 AND source IS NULL")
                    .bind(company)
                    .bind(data.int("id")?)
                    .fetch_one(&mut *tx)
                    .await?
            } else {
                data.clone()
            };
            let (format, payload, sync) = (
                run.required("format", 8)?,
                run.required("payload", 1_900_000)?,
                run.flag("sync"),
            );
            result = import(
                app,
                &mut tx,
                user,
                company,
                Batch {
                    format,
                    payload,
                    sync,
                    automatic: false,
                },
            )
            .await?;
            query("INSERT INTO imports(company,uid,format,sync,payload,report) VALUES($1,$2,$3,$4,$5,$6)").bind(company).bind(user.id).bind(format).bind(sync).bind(payload).bind(&result).execute(&mut *tx).await?;
        }
        _ => return Err(bad("Неизвестная команда организации")),
    }
    log(&mut tx, user.id, action, company).await?;
    tx.commit().await?;
    Ok(result)
}

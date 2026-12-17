//! Vehicle versions shared by catalog readers, administrators and the listing editor.
use super::*;

const FIELDS: [&str; 16] = [
    "generation",
    "body_index",
    "restyling",
    "designation",
    "trim",
    "engine",
    "fuel",
    "liters",
    "hp",
    "gearbox",
    "gears",
    "drive",
    "body",
    "year_from",
    "year_to",
    "market",
];

fn clean(row: &Data) -> Result<Data> {
    let mut details = json!({});
    for key in FIELDS {
        if row[key].is_null() || row[key] == "" {
            continue;
        }
        let value = if row[key].is_number() {
            row[key].to_string()
        } else {
            row.required(key, 120)?.to_owned()
        };
        let valid = match key {
            "year_from" | "year_to" => value
                .parse::<u16>()
                .is_ok_and(|year| (1885..=2100).contains(&year)),
            "hp" | "liters" | "gears" => value
                .parse::<f64>()
                .is_ok_and(|number| number > 0.0 && number <= 100000.0),
            _ => true,
        };
        if !valid {
            return Err(bad(&format!("Проверьте поле {key}")));
        }
        details[key] = json!(value);
    }
    if let (Some(start), Some(end)) = (details.number("year_from"), details.number("year_to"))
        && start > end
    {
        return Err(bad("Год окончания раньше начала выпуска"));
    }
    if ["generation", "designation", "trim", "body_index"]
        .iter()
        .all(|key| details.text(key).is_empty())
    {
        return Err(bad(
            "Задайте поколение, индекс, модификацию или комплектацию",
        ));
    }
    Ok(details)
}

fn terms(code: &str, details: &Data) -> String {
    catalog::normalize(&format!(
        "{code} {}",
        FIELDS
            .iter()
            .map(|key| details.text(key))
            .collect::<Vec<_>>()
            .join(" ")
    ))
}

/// Load the bundled reference data once without overwriting operator changes on restart.
pub(super) async fn install(db: &PgPool) -> Result<()> {
    let mut tx = db.begin().await?;
    if query("INSERT INTO catalog_releases VALUES('epa-2010-2026-v1') ON CONFLICT DO NOTHING")
        .execute(&mut *tx)
        .await?
        .rows_affected()
        == 0
    {
        tx.commit().await?;
        return install_ru_versions(db).await;
    }
    let mut rows = Vec::new();
    for entry in csv::Reader::from_reader(include_bytes!("../data/epa.csv").as_slice())
        .deserialize::<std::collections::HashMap<String, String>>()
    {
        let row = json!(entry.expect("invalid EPA fact table"));
        let mut details = clean(&row)?;
        details["market"] = json!("США");
        details["years"] = json!(row.text("years").split('|').collect::<Vec<_>>());
        let code = row.text("code");
        rows.push(json!({"make":row.text("make"),"model":row.text("model"),"code":code,"details":details,"term":terms(code,&details)}));
    }
    for batch in rows.chunks(500) {
        query("INSERT INTO vehicle_versions(model_id,code,source,details,term)
            SELECT m.id,r.code,'US EPA',r.details,r.term FROM jsonb_to_recordset($1) r(make text,model text,code text,details jsonb,term text)
            JOIN models m ON m.kind='car' AND lower(m.make)=lower(r.make) AND lower(m.model)=lower(r.model)
            ON CONFLICT DO NOTHING").bind(json!(batch)).execute(&mut *tx).await?;
    }
    let sample = json!({"generation":"XV70","designation":"2.5 6АТ","liters":"2.5","fuel":"Бензин","hp":"181","gearbox":"Автомат","gears":"6","drive":"Передний"});
    query("INSERT INTO vehicle_versions(model_id,code,source,details,term) SELECT id,'xv70-25-6at','Локальный пример',$1,$2 FROM models WHERE kind='car' AND lower(make)='toyota' AND lower(model)='camry' ON CONFLICT DO NOTHING")
        .bind(&sample).bind(terms("xv70-25-6at",&sample)).execute(&mut *tx).await?;
    tx.commit().await?;
    install_ru_versions(db).await
}

async fn install_ru_versions(db: &PgPool) -> Result<()> {
    let mut tx = db.begin().await?;
    if query("INSERT INTO catalog_releases VALUES('ru-market-2026-v2') ON CONFLICT DO NOTHING")
        .execute(&mut *tx)
        .await?
        .rows_affected()
        == 0
    {
        return Ok(());
    }
    let mut rows = Vec::new();
    for entry in csv::Reader::from_reader(include_bytes!("../data/ru_versions.csv").as_slice())
        .deserialize::<std::collections::HashMap<String, String>>()
    {
        let row = json!(entry.expect("invalid ru_versions.csv"));
        let mut details = clean(&row)?;
        details["market"] = json!("Россия");
        let code = row.text("code");
        rows.push(json!({
            "make": row.text("make"),
            "model": row.text("model"),
            "code": code,
            "details": details,
            "term": terms(code, &details),
        }));
    }
    for batch in rows.chunks(200) {
        query("INSERT INTO vehicle_versions(model_id,code,source,details,term)
            SELECT m.id,r.code,'Справочник РФ',r.details,r.term FROM jsonb_to_recordset($1) r(make text,model text,code text,details jsonb,term text)
            JOIN models m ON m.kind='car' AND lower(m.make)=lower(r.make) AND lower(m.model)=lower(r.model)
            ON CONFLICT DO NOTHING").bind(json!(batch)).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// List public versions by catalog ID, or by exact make and model during listing creation.
pub(super) async fn read(app: &App, user: Option<&User>, data: &Data) -> Result<Data> {
    let all = data.flag("all");
    if all {
        user.ok_or_else(denied)?.admin()?;
    }
    let model = if data["model_id"].is_null() {
        None
    } else {
        Some(data.int("model_id")?)
    };
    if model.is_none() {
        data.required("make", 80)?;
        data.required("model", 100)?;
    }
    let rows:Vec<Data>=scalar("SELECT to_jsonb(v)-'term' FROM vehicle_versions v JOIN models m ON m.id=v.model_id
        WHERE m.approved AND (v.enabled OR $1) AND (m.id=$2 OR ($2 IS NULL AND lower(m.make)=lower($3) AND lower(m.model)=lower($4) AND m.kind='car'))
        ORDER BY (v.source='US EPA'),v.details->>'generation',v.details->>'year_from',v.id")
        .bind(all).bind(model).bind(data.text("make")).bind(data.text("model")).fetch_all(&app.db).await?;
    Ok(json!(rows))
}

/// Upsert an operator-owned version by stable code within an approved model.
pub(super) async fn save(conn: &mut PgConnection, model: i32, row: &Data) -> Result<i32> {
    let code = row.required("code", 72)?.to_lowercase();
    if code.starts_with("epa-") {
        return Err(bad("Коды epa- зарезервированы для первоисточника"));
    }
    let details = clean(row)?;
    let id=scalar("INSERT INTO vehicle_versions(model_id,code,source,details,term) SELECT id,$2,'Редакция',$3,$4 FROM models WHERE id=$1 AND approved
        ON CONFLICT(model_id,code) DO UPDATE SET details=excluded.details,term=excluded.term,source=excluded.source,enabled=true,updated=now() RETURNING id")
        .bind(model).bind(&code).bind(&details).bind(terms(&code,&details)).fetch_one(conn).await?;
    Ok(id)
}

/// Edit a version or change its visibility and record the operator in the audit trail.
pub(super) async fn edit(app: &App, user: &User, data: &Data) -> Result<Data> {
    user.admin()?;
    let mut tx = app.db.begin().await?;
    let id = if let Some(visible) = data["enabled"].as_bool() {
        scalar("UPDATE vehicle_versions SET enabled=$2,updated=now() WHERE id=$1 RETURNING id")
            .bind(data.int("id")?)
            .bind(visible)
            .fetch_one(&mut *tx)
            .await?
    } else {
        save(&mut tx, data.int("model_id")?, data).await?
    };
    log(&mut tx, user.id, "version", id).await?;
    tx.commit().await?;
    Ok(json!({"id":id}))
}

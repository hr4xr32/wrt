//! Company workspace commands for listing activity and shared, private dialog leads.
use super::*;

fn optional_int(data: &Data, key: &str) -> Result<Option<i32>> {
    data.get(key)
        .filter(|value| !value.is_null())
        .map(|_| data.int(key))
        .transpose()
}

fn offset(data: &Data) -> Result<i32> {
    let start = optional_int(data, "offset")?.unwrap_or(0);
    if start < 0 {
        return Err(bad("Проверьте начало страницы"));
    }
    Ok(start)
}

fn stage(data: &Data) -> Result<&str> {
    match data.text("stage") {
        value @ ("new" | "working" | "won" | "lost") => Ok(value),
        _ => Err(bad("Выберите этап работы с клиентом")),
    }
}

async fn metrics(conn: &mut PgConnection, company: i32, data: &Data) -> Result<Data> {
    let days = optional_int(data, "days")?.unwrap_or(30);
    if !(1..=90).contains(&days) {
        return Err(bad("Выберите период от 1 до 90 дней"));
    }
    let report = scalar(
        "WITH period AS (
            SELECT (now() AT TIME ZONE 'UTC')::date AS today, tracked_since FROM analytics_start
         ), events AS (
            SELECT day, listing, listing_daily.views, listing_daily.contacts, 0 AS chats
            FROM listing_daily JOIN listings ON id=listing CROSS JOIN period
            WHERE listing_daily.company=$1 AND listings.company=$1
              AND day BETWEEN today-$2::int+1 AND today
            UNION ALL
            SELECT (first_sent AT TIME ZONE 'UTC')::date, listing, 0, 0, 1
            FROM dialogs JOIN listings ON listings.id=listing CROSS JOIN period
            CROSS JOIN LATERAL (
                SELECT min(sent) AS first_sent FROM messages WHERE dialog=dialogs.id AND buyer_side
            ) first_message
            WHERE listings.company=$1 AND (first_sent AT TIME ZONE 'UTC')::date
                BETWEEN today-$2::int+1 AND today
         ), daily AS (
            SELECT day,
                CASE WHEN day >= (tracked_since AT TIME ZONE 'UTC')::date THEN coalesce(sum(views),0) END AS views,
                CASE WHEN day >= (tracked_since AT TIME ZONE 'UTC')::date THEN coalesce(sum(contacts),0) END AS contacts,
                coalesce(sum(chats),0) AS chats
            FROM (SELECT today-back AS day, tracked_since FROM period, generate_series(0,$2-1) back) calendar
            LEFT JOIN events USING(day) GROUP BY day, tracked_since
         ), per_listing AS (
            SELECT listing, sum(views) AS views, sum(contacts) AS contacts, sum(chats) AS chats
            FROM events GROUP BY listing
         ), page AS (
            SELECT listing, title, status, stats.views, stats.contacts, chats
            FROM per_listing stats JOIN listings ON id=listing AND company=$1
            ORDER BY stats.views DESC, stats.contacts DESC, chats DESC, listing LIMIT 10 OFFSET $3
         )
         SELECT jsonb_build_object(
            'tracked_since', (SELECT tracked_since FROM period),
            'daily', jsonb_agg(daily ORDER BY day),
            'totals', jsonb_build_object('views',sum(views),'contacts',sum(contacts),'chats',sum(chats)),
            'count', (SELECT count(*) FROM per_listing),
            'items', coalesce((SELECT jsonb_agg(page) FROM page),'[]')) FROM daily",
    )
    .bind(company)
    .bind(days)
    .bind(offset(data)?)
    .fetch_one(conn)
    .await?;
    Ok(report)
}

async fn leads(conn: &mut PgConnection, company: i32, data: &Data) -> Result<Data> {
    let filter = if data["stage"].is_null() || data["stage"] == "" {
        None
    } else {
        Some(stage(data)?)
    };
    let result = scalar(
        "WITH queue AS (
            SELECT chat.id AS dialog, listing, chat.buyer, coalesce(lead.stage,'new') AS stage,
                   lead.assignee, (SELECT sent FROM messages WHERE dialog=chat.id ORDER BY id DESC LIMIT 1) AS last_sent
            FROM dialogs chat JOIN listings item ON item.id=listing
            LEFT JOIN dialog_leads lead ON lead.company=item.company AND lead.dialog=chat.id
            WHERE item.company=$1 AND ($2::text IS NULL OR coalesce(lead.stage,'new')=$2)
              AND ($3::int IS NULL OR coalesce(lead.assignee,0)=$3)
              AND ($4::int IS NULL OR listing=$4)
         ), page AS (
            SELECT * FROM queue ORDER BY last_sent DESC NULLS LAST, dialog DESC LIMIT 20 OFFSET $5
         ), cards AS (
            SELECT page.dialog, page.listing, item.title, buyer.name AS customer, page.last_sent,
                   page.stage, page.assignee, coalesce(lead.note,'') AS note, coalesce(lead.version,0) AS version,
                   (SELECT count(*) FROM messages WHERE dialog=page.dialog AND buyer_side AND NOT seen) AS unread
            FROM page JOIN listings item ON item.id=page.listing AND item.company=$1
            JOIN accounts buyer ON buyer.id=page.buyer
            LEFT JOIN dialog_leads lead ON lead.company=$1 AND lead.dialog=page.dialog
         )
         SELECT jsonb_build_object(
           'count', (SELECT count(*) FROM queue),
           'items', coalesce(jsonb_agg(cards ORDER BY last_sent DESC NULLS LAST, dialog DESC),'[]'),
           'team', (SELECT jsonb_agg(jsonb_build_object('uid',uid,'name',name) ORDER BY name,uid)
                    FROM members JOIN accounts ON id=uid WHERE company=$1 AND NOT deleted
                    AND (blocked_until IS NULL OR blocked_until<=now()))) FROM cards",
    )
    .bind(company)
    .bind(filter)
    .bind(optional_int(data, "assignee")?)
    .bind(optional_int(data, "listing")?)
    .bind(offset(data)?)
    .fetch_one(conn)
    .await?;
    Ok(result)
}

async fn update(conn: &mut PgConnection, company: i32, user: &User, data: &Data) -> Result<Data> {
    let dialog = data.int("dialog")?;
    let stage = stage(data)?;
    let assignee = optional_int(data, "assignee")?;
    let note = match data.get("note") {
        None => "",
        Some(value) => value.as_str().ok_or_else(|| bad("Введите текст заметки"))?,
    };
    if note.chars().count() > 1000 || note.contains('\0') {
        return Err(bad("Заметка должна содержать не более 1000 знаков"));
    }
    if let Some(uid) = assignee {
        query(
            "SELECT uid FROM members JOIN accounts ON id=uid WHERE company=$1 AND uid=$2
             AND NOT deleted AND (blocked_until IS NULL OR blocked_until<=now()) FOR SHARE",
        )
        .bind(company)
        .bind(uid)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(|| bad("Выберите действующего сотрудника компании"))?;
    }
    let version = scalar::<_, Option<i32>>(
        "WITH target AS (
            SELECT item.company, chat.id FROM dialogs chat JOIN listings item ON item.id=listing
            WHERE item.company=$1 AND chat.id=$2
         ), saved AS (
            INSERT INTO dialog_leads(company,dialog,stage,assignee,note)
            SELECT company,id,$3,$4,$5 FROM target WHERE coalesce($6::int,0)=0 OR EXISTS (
                SELECT FROM dialog_leads WHERE company=$1 AND dialog=$2 AND version=$6
            )
            ON CONFLICT(company,dialog) DO UPDATE SET
                stage=excluded.stage,
                assignee=CASE WHEN $7 THEN excluded.assignee ELSE dialog_leads.assignee END,
                note=CASE WHEN $8 THEN excluded.note ELSE dialog_leads.note END,
                version=dialog_leads.version+1
            WHERE $6 IS NULL OR dialog_leads.version=$6
            RETURNING version
         ) SELECT (SELECT version FROM saved) FROM target",
    )
    .bind(company)
    .bind(dialog)
    .bind(stage)
    .bind(assignee)
    .bind(note.trim())
    .bind(optional_int(data, "version")?)
    .bind(data.get("assignee").is_some())
    .bind(data.get("note").is_some())
    .fetch_one(&mut *conn)
    .await?
    .ok_or_else(|| bad("Карточку уже изменили. Обновите список клиентов."))?;
    log(conn, user.id, "lead_update", dialog).await?;
    Ok(json!({"ok":true,"version":version}))
}

/// Read company performance or process a conversation for the current workspace member.
pub(super) async fn command(app: &App, user: &User, action: &str, data: &Data) -> Result<Data> {
    let company = data.int("company")?;
    let mut tx = app.db.begin().await?;
    let access: String = scalar(
        "SELECT access FROM companies org JOIN members staff ON staff.company=org.id
         JOIN plans plan ON plan.code=org.plan WHERE org.id=$1 AND staff.uid=$2
         AND org.enabled AND org.valid_until>now() AND plan.analytics FOR SHARE OF org,staff,plan",
    )
    .bind(company)
    .bind(user.id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(denied)?;
    let result = match action {
        "metrics" if access != "support" => metrics(&mut tx, company, data).await?,
        "leads" => leads(&mut tx, company, data).await?,
        "lead_update" => update(&mut tx, company, user, data).await?,
        _ => return Err(denied()),
    };
    tx.commit().await?;
    Ok(result)
}

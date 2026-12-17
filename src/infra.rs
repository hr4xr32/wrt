//! Optional infrastructure adapters: Redis cache (RESP2), Meilisearch/OpenSearch, Email & Web Push.
//! All adapters degrade gracefully to PostgreSQL-only operation when unconfigured.
use super::*;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
};

#[derive(Clone, Default)]
pub(super) struct RedisClient {
    addr: Option<String>,
    password: Option<String>,
}

impl RedisClient {
    pub(super) fn from_env() -> Self {
        let raw = match env::var("REDIS_URL") {
            Ok(v) if !v.trim().is_empty() => v,
            _ => return Self::default(),
        };
        let Ok(parsed) = url::Url::parse(&raw) else {
            eprintln!("REDIS_URL ignored: invalid URL");
            return Self::default();
        };
        let Some(host) = parsed.host_str() else {
            return Self::default();
        };
        let port = parsed.port().unwrap_or(6379);
        let password = parsed.password().map(str::to_owned);
        Self {
            addr: Some(format!("{host}:{port}")),
            password,
        }
    }

    pub(super) fn configured(&self) -> bool {
        self.addr.is_some()
    }

    fn encode_cmd(args: &[&str]) -> Vec<u8> {
        let mut buf = format!("*{}\r\n", args.len()).into_bytes();
        for arg in args {
            buf.extend_from_slice(format!("${}\r\n{}\r\n", arg.len(), arg).as_bytes());
        }
        buf
    }

    async fn run(&self, args: &[&str]) -> Option<String> {
        let addr = self.addr.as_deref()?;
        let stream = tokio::time::timeout(Duration::from_millis(600), TcpStream::connect(addr))
            .await
            .ok()?
            .ok()?;
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);
        if let Some(pwd) = &self.password {
            write_half
                .write_all(&Self::encode_cmd(&["AUTH", pwd]))
                .await
                .ok()?;
            let mut auth_line = String::new();
            reader.read_line(&mut auth_line).await.ok()?;
            if !auth_line.starts_with('+') {
                return None;
            }
        }
        write_half.write_all(&Self::encode_cmd(args)).await.ok()?;
        let mut line = String::new();
        tokio::time::timeout(Duration::from_millis(600), reader.read_line(&mut line))
            .await
            .ok()?
            .ok()?;
        let line = line.trim_end_matches(&['\r', '\n'][..]);
        if let Some(rest) = line.strip_prefix('+') {
            return Some(rest.to_owned());
        }
        if let Some(len_str) = line.strip_prefix('$') {
            let len: isize = len_str.parse().ok()?;
            if len < 0 {
                return None;
            }
            let mut data = vec![0u8; len as usize + 2];
            tokio::io::AsyncReadExt::read_exact(&mut reader, &mut data)
                .await
                .ok()?;
            data.truncate(len as usize);
            return String::from_utf8(data).ok();
        }
        if let Some(rest) = line.strip_prefix(':') {
            return Some(rest.to_owned());
        }
        None
    }

    pub(super) async fn ping(&self) -> bool {
        self.run(&["PING"]).await.as_deref() == Some("PONG")
    }

    pub(super) async fn get(&self, key: &str) -> Option<String> {
        self.run(&["GET", key]).await
    }

    pub(super) async fn set_ex(&self, key: &str, value: &str, seconds: u64) {
        let ttl = seconds.to_string();
        let _ = self.run(&["SET", key, value, "EX", &ttl]).await;
    }

    #[allow(dead_code)]
    pub(super) async fn del(&self, key: &str) {
        let _ = self.run(&["DEL", key]).await;
    }
}

#[derive(Clone)]
pub(super) enum SearchBackend {
    Postgres,
    Meilisearch {
        url: String,
        key: Option<String>,
    },
    OpenSearch {
        url: String,
        auth: Option<(String, String)>,
    },
}

impl SearchBackend {
    pub(super) fn from_env() -> Self {
        match env::var("SEARCH_ENGINE").as_deref() {
            Ok("meilisearch") => {
                if let Ok(url) = env::var("MEILISEARCH_URL")
                    && !url.trim().is_empty()
                {
                    let key = env::var("MEILISEARCH_KEY")
                        .ok()
                        .filter(|v| !v.trim().is_empty());
                    return Self::Meilisearch {
                        url: url.trim_end_matches('/').into(),
                        key,
                    };
                }
            }
            Ok("opensearch") => {
                if let Ok(url) = env::var("OPENSEARCH_URL")
                    && !url.trim().is_empty()
                {
                    let user = env::var("OPENSEARCH_USER").ok().filter(|v| !v.is_empty());
                    let pass = env::var("OPENSEARCH_PASSWORD").unwrap_or_default();
                    return Self::OpenSearch {
                        url: url.trim_end_matches('/').into(),
                        auth: user.map(|u| (u, pass)),
                    };
                }
            }
            _ => {}
        }
        Self::Postgres
    }

    pub(super) fn code(&self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::Meilisearch { .. } => "meilisearch",
            Self::OpenSearch { .. } => "opensearch",
        }
    }

    pub(super) fn configured(&self) -> bool {
        !matches!(self, Self::Postgres)
    }

    fn meili_auth(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if let Self::Meilisearch { key: Some(k), .. } = self {
            builder.bearer_auth(k)
        } else {
            builder
        }
    }

    fn os_auth(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if let Self::OpenSearch {
            auth: Some((u, p)), ..
        } = self
        {
            builder.basic_auth(u, Some(p))
        } else {
            builder
        }
    }

    pub(super) async fn health(&self, http: &reqwest::Client) -> bool {
        match self {
            Self::Postgres => true,
            Self::Meilisearch { url, .. } => self
                .meili_auth(http.get(format!("{url}/health")))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success()),
            Self::OpenSearch { url, .. } => self
                .os_auth(http.get(format!("{url}/_cluster/health")))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success()),
        }
    }

    /// Best-effort index upsert for a single published listing.
    pub(super) async fn index_listing(&self, http: &reqwest::Client, doc: &Data) {
        let Some(id) = doc.number("id") else { return };
        match self {
            Self::Postgres => {}
            Self::Meilisearch { url, .. } => {
                let _ = self
                    .meili_auth(http.post(format!("{url}/indexes/takt_listings/documents")))
                    .json(&json!([doc]))
                    .send()
                    .await;
            }
            Self::OpenSearch { url, .. } => {
                let _ = self
                    .os_auth(http.put(format!("{url}/takt_listings/_doc/{id}")))
                    .json(doc)
                    .send()
                    .await;
            }
        }
    }

    /// Best-effort index removal when a listing leaves public status.
    pub(super) async fn delete_listing(&self, http: &reqwest::Client, id: i32) {
        match self {
            Self::Postgres => {}
            Self::Meilisearch { url, .. } => {
                let _ = self
                    .meili_auth(http.delete(format!("{url}/indexes/takt_listings/documents/{id}")))
                    .send()
                    .await;
            }
            Self::OpenSearch { url, .. } => {
                let _ = self
                    .os_auth(http.delete(format!("{url}/takt_listings/_doc/{id}")))
                    .send()
                    .await;
            }
        }
    }

    /// Push all currently published listings into Meilisearch/OpenSearch.
    pub(super) async fn reindex_all(&self, http: &reqwest::Client, db: &PgPool) -> Result<usize> {
        if matches!(self, Self::Postgres) {
            return Ok(0);
        }
        let rows: Vec<Data> = scalar("SELECT to_jsonb(offer) FROM public_offers offer LIMIT 20000")
            .fetch_all(db)
            .await?;
        let count = rows.len();
        match self {
            Self::Postgres => {}
            Self::Meilisearch { url, .. } => {
                self.meili_auth(http.post(format!("{url}/indexes/takt_listings/documents")))
                    .json(&rows)
                    .send()
                    .await
                    .map_err(|_| bad("Meilisearch недоступен"))?
                    .error_for_status()
                    .map_err(|_| bad("Ошибка индексации Meilisearch"))?;
            }
            Self::OpenSearch { .. } => {
                for doc in &rows {
                    self.index_listing(http, doc).await;
                }
            }
        }
        Ok(count)
    }

    /// Query matching IDs for full-text term; returns None to let PostgreSQL handle it directly.
    pub(super) async fn query_ids(&self, http: &reqwest::Client, q: &str) -> Option<Vec<i32>> {
        if q.trim().is_empty() || matches!(self, Self::Postgres) {
            return None;
        }
        let resp: Data = match self {
            Self::Postgres => return None,
            Self::Meilisearch { url, .. } => self
                .meili_auth(http.post(format!("{url}/indexes/takt_listings/search")))
                .json(&json!({"q": q, "limit": 500, "attributesToRetrieve": ["id"]}))
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?
                .json()
                .await
                .ok()?,
            Self::OpenSearch { url, .. } => self
                .os_auth(http.post(format!("{url}/takt_listings/_search")))
                .json(&json!({
                    "size": 500,
                    "_source": ["id"],
                    "query": {"multi_match": {"query": q, "fields": ["title^3", "make^2", "model^2", "search", "description"]}}
                }))
                .send()
                .await
                .ok()?
                .error_for_status()
                .ok()?
                .json()
                .await
                .ok()?,
        };
        let ids: Vec<i32> = match self {
            Self::Meilisearch { .. } => resp["hits"]
                .as_array()?
                .iter()
                .filter_map(|h| h["id"].as_i64().and_then(|v| i32::try_from(v).ok()))
                .collect(),
            Self::OpenSearch { .. } => resp["hits"]["hits"]
                .as_array()?
                .iter()
                .filter_map(|h| {
                    h["_source"]["id"]
                        .as_i64()
                        .and_then(|v| i32::try_from(v).ok())
                })
                .collect(),
            Self::Postgres => return None,
        };
        Some(ids)
    }
}

/// Non-secret diagnostics for admin panel.
pub(super) async fn status(app: &App) -> Data {
    let redis_ok = if app.redis.configured() {
        app.redis.ping().await
    } else {
        false
    };
    let search_ok = app.search.health(&app.http).await;
    let email_provider = if app.demo {
        "demo".into()
    } else {
        env::var("EMAIL_PROVIDER").unwrap_or_else(|_| "disabled".into())
    };
    let vapid = env::var("VAPID_PUBLIC_KEY").is_ok_and(|v| !v.trim().is_empty());
    json!({
        "redis": {"configured": app.redis.configured(), "connected": redis_ok},
        "search": {"engine": app.search.code(), "configured": app.search.configured(), "connected": search_ok},
        "email": {"active": email_provider, "configured": app.demo || env::var("EMAIL_WEBHOOK_URL").is_ok_and(|v| !v.trim().is_empty())},
        "push": {"vapid_configured": vapid},
    })
}

/// Queue email/push records in notification_log whenever a user alert is inserted.
pub(super) async fn enqueue_channels(
    conn: &mut PgConnection,
    uid: i32,
    body: &str,
    link: &str,
) -> Result<()> {
    let prefs: Option<(String, bool, bool)> = scalar(
        "SELECT (email, email_alerts, push_alerts) FROM accounts WHERE id=$1 AND NOT deleted",
    )
    .bind(uid)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((email, email_alerts, push_alerts)) = prefs else {
        return Ok(());
    };
    if email_alerts && !email.is_empty() {
        query("INSERT INTO notification_log(uid,channel,recipient,body,link,status) VALUES($1,'email',$2,$3,$4,'queued')")
            .bind(uid)
            .bind(&email)
            .bind(body)
            .bind(link)
            .execute(&mut *conn)
            .await?;
    }
    if push_alerts {
        let endpoints: Vec<String> =
            scalar("SELECT endpoint FROM push_subscriptions WHERE uid=$1 LIMIT 10")
                .bind(uid)
                .fetch_all(&mut *conn)
                .await?;
        for ep in endpoints {
            query("INSERT INTO notification_log(uid,channel,recipient,body,link,status) VALUES($1,'push',$2,$3,$4,'queued')")
                .bind(uid)
                .bind(&ep)
                .bind(body)
                .bind(link)
                .execute(&mut *conn)
                .await?;
        }
    }
    Ok(())
}

/// Handle authenticated push subscription and notification preference APIs.
pub(super) async fn notifications_command(
    app: &App,
    user: &User,
    action: &str,
    data: &Data,
) -> Result<Data> {
    match action {
        "notify_prefs" => {
            let email_alerts = data.flag("email_alerts");
            let push_alerts = data.flag("push_alerts");
            query("UPDATE accounts SET email_alerts=$2, push_alerts=$3 WHERE id=$1")
                .bind(user.id)
                .bind(email_alerts)
                .bind(push_alerts)
                .execute(&app.db)
                .await?;
            Ok(json!({"ok": true, "email_alerts": email_alerts, "push_alerts": push_alerts}))
        }
        "push_subscribe" => {
            let endpoint = data.required("endpoint", 1024)?;
            if !endpoint.starts_with("https://") && !(app.demo && endpoint.starts_with("http://")) {
                return Err(bad("Требуется HTTPS endpoint подписки Web Push"));
            }
            query(
                "INSERT INTO push_subscriptions(uid,endpoint,p256dh,auth)
                 VALUES($1,$2,left($3,256),left($4,256))
                 ON CONFLICT(endpoint) DO UPDATE SET uid=$1,p256dh=excluded.p256dh,auth=excluded.auth",
            )
            .bind(user.id)
            .bind(endpoint)
            .bind(data.text("p256dh"))
            .bind(data.text("auth"))
            .execute(&app.db)
            .await?;
            Ok(json!({"ok": true}))
        }
        "push_unsubscribe" => {
            let endpoint = data.required("endpoint", 1024)?;
            query("DELETE FROM push_subscriptions WHERE uid=$1 AND endpoint=$2")
                .bind(user.id)
                .bind(endpoint)
                .execute(&app.db)
                .await?;
            Ok(json!({"ok": true}))
        }
        "notification_log" => {
            let rows: Vec<Data> = scalar(
                "SELECT to_jsonb(n) FROM notification_log n WHERE uid=$1 ORDER BY id DESC LIMIT 50",
            )
            .bind(user.id)
            .fetch_all(&app.db)
            .await?;
            let subs: i64 = scalar("SELECT count(*) FROM push_subscriptions WHERE uid=$1")
                .bind(user.id)
                .fetch_one(&app.db)
                .await?;
            Ok(json!({"items": rows, "push_subscriptions": subs}))
        }
        _ => Err(absent()),
    }
}

/// Optional background dispatcher for queued email notifications when EMAIL_WEBHOOK_URL is configured.
pub(super) async fn run_notifications(app: Shared) {
    loop {
        tokio::time::sleep(Duration::from_secs(15)).await;
        let Ok(webhook) = env::var("EMAIL_WEBHOOK_URL") else {
            continue;
        };
        if webhook.trim().is_empty() || app.demo {
            continue;
        }
        let rows: Vec<Data> = match scalar(
            "SELECT to_jsonb(n) FROM notification_log n WHERE channel='email' AND status='queued' ORDER BY id LIMIT 20",
        )
        .fetch_all(&app.db)
        .await
        {
            Ok(r) => r,
            Err(_) => continue,
        };
        let key = env::var("EMAIL_API_KEY").unwrap_or_default();
        let from = env::var("EMAIL_FROM").unwrap_or_else(|_| "noreply@takt.local".into());
        for row in rows {
            let id = row["id"].as_i64().unwrap_or(0);
            let mut req = app.http.post(&webhook).json(&json!({
                "from": from,
                "to": row.text("recipient"),
                "subject": "Уведомление ТАКТ",
                "text": row.text("body"),
                "link": format!("{}{}", app.origin, row.text("link")),
            }));
            if !key.is_empty() {
                req = req.bearer_auth(&key);
            }
            let status = if req.send().await.is_ok_and(|r| r.status().is_success()) {
                "sent"
            } else {
                "failed"
            };
            let _ = query("UPDATE notification_log SET status=$2 WHERE id=$1")
                .bind(id)
                .bind(status)
                .execute(&app.db)
                .await;
        }
    }
}

/// Enqueue or inspect durable background worker jobs (catalog import, feed import, photo reprocess).
pub(super) async fn jobs_command(
    app: &App,
    user: &User,
    action: &str,
    data: &Data,
) -> Result<Data> {
    match action {
        "job_enqueue" => {
            let kind = data.required("kind", 32)?;
            if !matches!(kind, "catalog_import" | "feed_import" | "photo_reprocess") {
                return Err(bad(
                    "Тип задачи: catalog_import, feed_import, photo_reprocess",
                ));
            }
            let company = data.number("company");
            match kind {
                "catalog_import" => user.can("catalog")?,
                "photo_reprocess" => user.moderate()?,
                "feed_import" => {
                    let cid = company.ok_or_else(|| bad("Укажите company"))?;
                    let mut tx = app.db.begin().await?;
                    listings::membership(&mut tx, user.id, cid, true).await?;
                }
                _ => {}
            }
            let payload = if data["payload"].is_object() {
                data["payload"].clone()
            } else {
                data.clone()
            };
            if payload.to_string().len() > 2_000_000 {
                return Err(bad("Слишком большой размер задачи"));
            }
            let id: i64 = scalar(
                "INSERT INTO background_jobs(kind,uid,company,payload) VALUES($1,$2,$3,$4) RETURNING id",
            )
            .bind(kind)
            .bind(user.id)
            .bind(company)
            .bind(payload)
            .fetch_one(&app.db)
            .await?;
            Ok(json!({"ok": true, "id": id, "status": "queued"}))
        }
        "jobs" => {
            let rows: Vec<Data> = if user.has_perm("settings") || user.has_perm("catalog") {
                scalar(
                    "SELECT to_jsonb(j)-'payload' FROM background_jobs j ORDER BY id DESC LIMIT 50",
                )
                .fetch_all(&app.db)
                .await?
            } else {
                scalar("SELECT to_jsonb(j)-'payload' FROM background_jobs j WHERE uid=$1 ORDER BY id DESC LIMIT 50")
                    .bind(user.id)
                    .fetch_all(&app.db)
                    .await?
            };
            Ok(json!(rows))
        }
        _ => Err(absent()),
    }
}

/// Claim and execute a single queued background job atomically.
pub(super) async fn process_one_job(app: &App) -> Result<bool> {
    let job: Option<Data> = scalar(
        "UPDATE background_jobs
         SET status='running', attempts=attempts+1, updated_at=now()
         WHERE id=(SELECT id FROM background_jobs WHERE status='queued' ORDER BY id FOR UPDATE SKIP LOCKED LIMIT 1)
         RETURNING to_jsonb(background_jobs)",
    )
    .fetch_optional(&app.db)
    .await?;
    let Some(job) = job else { return Ok(false) };
    let id = job["id"].as_i64().unwrap_or(0);
    let kind = job.text("kind");
    let uid = job.number("uid").unwrap_or(0);
    let payload = &job["payload"];
    let outcome: Result<Data> = match kind {
        "catalog_import" => {
            let actor = User {
                id: uid,
                role: "admin".into(),
                perms: vec!["catalog".into()],
            };
            catalog::change(app, &actor, "catalog_import", payload).await
        }
        "feed_import" => {
            let cid = job
                .number("company")
                .or_else(|| payload.number("company"))
                .ok_or_else(|| bad("company"))?;
            let format = payload.required("format", 8)?;
            let body = payload.required("payload", 1_900_000)?;
            let sync = payload.flag("sync");
            companies::run_feed_job(app, uid, cid, format, body, sync).await
        }
        "photo_reprocess" => {
            let count: i64 = scalar("SELECT count(*) FROM images")
                .fetch_one(&app.db)
                .await?;
            Ok(json!({"checked_images": count}))
        }
        _ => Err(bad("Неизвестный тип задачи")),
    };
    match outcome {
        Ok(res) => {
            query("UPDATE background_jobs SET status='done', result=$2, error='', updated_at=now() WHERE id=$1")
                .bind(id)
                .bind(res)
                .execute(&app.db)
                .await?;
        }
        Err(err) => {
            query("UPDATE background_jobs SET status='failed', error=left($2,500), updated_at=now() WHERE id=$1")
                .bind(id)
                .bind(err.1)
                .execute(&app.db)
                .await?;
        }
    }
    Ok(true)
}

/// Durable background job worker loop.
pub(super) async fn run_jobs(app: Shared) {
    loop {
        match process_one_job(&app).await {
            Ok(true) => continue,
            Ok(false) => tokio::time::sleep(Duration::from_secs(2)).await,
            Err(err) => {
                eprintln!("Job worker: {}", err.1);
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resp2_encodes_bulk_array() {
        let encoded = RedisClient::encode_cmd(&["SET", "takt:k", "v", "EX", "30"]);
        let text = String::from_utf8(encoded).unwrap();
        assert_eq!(
            text,
            "*5\r\n$3\r\nSET\r\n$6\r\ntakt:k\r\n$1\r\nv\r\n$2\r\nEX\r\n$2\r\n30\r\n"
        );
    }
}

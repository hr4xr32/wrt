//! ТАКТ: HTTP composition root and periodic jobs.
mod admin;
mod analytics;
mod auth;
mod billing;
mod catalog;
mod companies;
mod deals;
mod geo;
mod guard;
mod infra;
mod listings;
mod media;
mod oauth;
mod pdf;
mod site;
mod versions;

use axum::{
    Json, Router,
    extract::{ConnectInfo, DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value as Data, json};
use sqlx::{PgConnection, PgPool, Row, query, query_scalar as scalar};
use std::{env, net::SocketAddr, sync::Arc, time::Duration};
use tower_http::{compression::CompressionLayer, services::ServeDir};
use uuid::Uuid;

struct App {
    db: PgPool,
    demo: bool,
    sms_limits: auth::SmsLimits,
    origin: String,
    http: reqwest::Client,
    redis: infra::RedisClient,
    search: infra::SearchBackend,
    events: tokio::sync::broadcast::Sender<i32>,
    workers: tokio::sync::Semaphore,
    templates: minijinja::Environment<'static>,
}
type Shared = Arc<App>;
type Result<T> = std::result::Result<T, Error>;
#[derive(Debug)]
struct Error(StatusCode, String);
fn bad(reason: &str) -> Error {
    Error(StatusCode::BAD_REQUEST, reason.into())
}
fn denied() -> Error {
    Error(StatusCode::FORBIDDEN, "Нет доступа к этому действию".into())
}
fn absent() -> Error {
    Error(StatusCode::NOT_FOUND, "Запись не найдена".into())
}
impl From<sqlx::Error> for Error {
    fn from(err: sqlx::Error) -> Self {
        if matches!(err, sqlx::Error::RowNotFound) {
            return absent();
        }
        if let Some(detail) = err.as_database_error() {
            if detail.is_unique_violation() {
                return bad("Запись уже существует. Проверьте VIN, модель и номер объявления.");
            }
            if detail.is_check_violation() || detail.is_foreign_key_violation() {
                return bad("Проверьте значения полей и связанные записи");
            }
            eprintln!("SQL: {}", detail.message());
        } else {
            eprintln!("SQL: {err}");
        }
        Error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось сохранить или получить данные".into(),
        )
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}

trait Fields {
    fn text(&self, key: &str) -> &str;
    fn required(&self, key: &str, max: usize) -> Result<&str>;
    fn number(&self, key: &str) -> Option<i32>;
    fn int(&self, key: &str) -> Result<i32>;
    fn flag(&self, key: &str) -> bool;
}
impl Fields for Data {
    fn text(&self, key: &str) -> &str {
        self[key].as_str().unwrap_or("").trim()
    }
    fn required(&self, key: &str, max: usize) -> Result<&str> {
        let val = self.text(key);
        if val.is_empty() || val.chars().count() > max || val.contains('\0') {
            return Err(bad(&format!("Проверьте поле «{key}» (до {max} знаков)")));
        }
        Ok(val)
    }
    fn number(&self, key: &str) -> Option<i32> {
        self[key]
            .as_i64()
            .and_then(|num| num.try_into().ok())
            .or_else(|| self.text(key).parse().ok())
    }
    fn int(&self, key: &str) -> Result<i32> {
        self.number(key)
            .ok_or_else(|| bad(&format!("Требуется число: {key}")))
    }
    fn flag(&self, key: &str) -> bool {
        self[key] == true || self[key] == "on"
    }
}
#[derive(Clone)]
struct User {
    id: i32,
    role: String,
    perms: Vec<String>,
}
impl User {
    fn admin(&self) -> Result<()> {
        if self.role != "admin" {
            return Err(denied());
        }
        Ok(())
    }
    fn moderate(&self) -> Result<()> {
        if self.role != "moderator" && !self.perms.iter().any(|p| p == "moderate") {
            self.admin()?
        }
        Ok(())
    }
    fn has_perm(&self, perm: &str) -> bool {
        if self.role == "admin" {
            return true;
        }
        if self.role == "moderator" && matches!(perm, "moderate" | "complaints" | "reviews") {
            return true;
        }
        self.perms.iter().any(|p| p == perm)
    }
    fn can(&self, perm: &str) -> Result<()> {
        if !self.has_perm(perm) {
            return Err(denied());
        }
        Ok(())
    }
}

async fn log(
    conn: &mut PgConnection,
    actor: i32,
    action: &str,
    subject: impl ToString,
) -> Result<()> {
    query("INSERT INTO audit(actor,action,subject) VALUES($1,$2,$3)")
        .bind(actor)
        .bind(action)
        .bind(subject.to_string())
        .execute(conn)
        .await?;
    Ok(())
}
async fn notify(conn: &mut PgConnection, uid: i32, body: &str, link: &str) -> Result<()> {
    query("INSERT INTO alerts(uid,body,link) VALUES($1,$2,$3)")
        .bind(uid)
        .bind(body)
        .bind(link)
        .execute(&mut *conn)
        .await?;
    infra::enqueue_channels(conn, uid, body, link).await?;
    Ok(())
}
async fn api(
    State(app): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path(action): Path<String>,
    headers: HeaderMap,
    Json(data): Json<Data>,
) -> Result<Response> {
    auth::origin(&app, &headers)?;
    if matches!(action.as_str(), "code" | "login" | "logout") {
        return auth::enter(&app, &headers, peer.ip(), &action, &data).await;
    }
    if matches!(action.as_str(), "email_code" | "email_login") {
        return oauth::email_auth(&app, &action, &data).await;
    }
    if action == "oauth_demo" {
        return oauth::demo_login(&app, &data).await;
    }
    let user = auth::user(&app, &headers).await?;
    let value = match action.as_str() {
        "init" => site::bootstrap(&app, user.as_ref()).await?,
        "search" => catalog::search_with_backend(&app, &data).await?,
        "models" => catalog::models(&app, &data).await?,
        "versions" => versions::read(&app, user.as_ref(), &data).await?,
        "compatibility" => listings::compatibility(&app, &data, user.as_ref()).await?,
        "company" => companies::public(&app, &data).await?,
        "companies_map" => companies::map_points(&app, &data).await?,
        "pvz_points" => deals::pvz_points(&data),
        "oauth_start" => oauth::start(&app, &data).await?,
        _ => {
            let actor =
                user.ok_or_else(|| Error(StatusCode::UNAUTHORIZED, "Войдите в аккаунт".into()))?;
            match action.as_str() {
                "geocode" => geo::locate(&app, &data).await?,
                "garage" => catalog::garage(&app, &actor, &data).await?,
                "version" => versions::edit(&app, &actor, &data).await?,
                "metrics" | "leads" | "lead_update" => {
                    analytics::command(&app, &actor, &action, &data).await?
                }
                "notify_prefs" | "push_subscribe" | "push_unsubscribe" | "notification_log" => {
                    infra::notifications_command(&app, &actor, &action, &data).await?
                }
                "job_enqueue" | "jobs" => infra::jobs_command(&app, &actor, &action, &data).await?,
                "profile" | "delete_account" | "alerts" | "export_data" => {
                    auth::account(&app, &actor, &action, &data).await?
                }
                "propose" | "model" | "model_delete" | "catalog_import" => {
                    catalog::change(&app, &actor, &action, &data).await?
                }
                "catalog_export" => catalog::export(&app, &actor, &data).await?,
                "save" | "clone" | "transition" | "mine" | "history" | "mark" | "collection"
                | "subscribe" | "unsubscribe" | "contact" => {
                    let res = listings::command(&app, &actor, &action, &data).await?;
                    if action == "transition"
                        && let Some(id) = data.number("id")
                    {
                        if data.text("status") == "published" {
                            if let Ok(Some(doc)) = scalar::<_, Data>(
                                "SELECT to_jsonb(o) FROM public_offers o WHERE id=$1",
                            )
                            .bind(id)
                            .fetch_optional(&app.db)
                            .await
                            {
                                app.search.index_listing(&app.http, &doc).await;
                            }
                        } else if matches!(data.text("status"), "archived" | "sold" | "rejected") {
                            app.search.delete_listing(&app.http, id).await;
                        }
                    }
                    res
                }
                "organization" | "office" | "member" | "import" | "bulk" | "retry"
                | "sync_status" | "sync_save" | "sync_stop" | "sync_run" => {
                    companies::command(&app, &actor, &action, &data).await?
                }
                "buy" | "settle" | "refund" | "payments" | "use_credit" | "auto_renew" => {
                    billing::command(&app, &actor, &action, &data).await?
                }
                "send" | "read" | "dialogs" | "report" | "block" | "review" | "order"
                | "orders" | "fulfill" => deals::command(&app, &actor, &action, &data).await?,
                _ => admin::command(&app, &actor, &action, &data).await?,
            }
        }
    };
    Ok(Json(value).into_response())
}

async fn maintain(db: PgPool) {
    loop {
        for sql in [
            "DELETE FROM sessions WHERE expires<=now()",
            "DELETE FROM challenges WHERE sent<now()-interval '5 minutes'",
            "DELETE FROM sms_reservations WHERE reserved_at<=now()-interval '24 hours'",
            "UPDATE listings SET status='archived',auto_expired=true,updated=now() WHERE status='published' AND expires<=now()",
            "DELETE FROM images img WHERE created<now()-interval '1 day' AND NOT EXISTS(SELECT FROM listings WHERE img.id=ANY(media)) AND NOT EXISTS(SELECT FROM messages WHERE photo=img.id) AND NOT EXISTS(SELECT FROM companies WHERE profile::text like '%'||img.id::text||'%')",
        ] {
            if let Err(err) = query(sql).execute(&db).await {
                eprintln!("Maintenance: {err}")
            }
        }
        tokio::time::sleep(Duration::from_secs(300)).await;
    }
}

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();
    let db = sqlx::postgres::PgPoolOptions::new()
        .max_connections(24)
        .connect(&env::var("DATABASE_URL").expect("DATABASE_URL"))
        .await
        .expect("PostgreSQL");
    sqlx::migrate!().run(&db).await.expect("migrations");
    let demo = env::var("DEMO_MODE").as_deref() == Ok("true");
    let origin = env::var("PUBLIC_URL").unwrap_or_else(|_| "http://localhost:8080".into());
    assert!(
        demo || origin.starts_with("https://"),
        "HTTPS required outside demo"
    );
    catalog::install(&db, demo)
        .await
        .expect("catalog and installation mode");
    versions::install(&db).await.expect("vehicle versions");
    tokio::spawn(maintain(db.clone()));
    let shared = Arc::new(App {
        db,
        demo,
        sms_limits: auth::SmsLimits::from_env(),
        origin,
        templates: site::templates(),
        events: tokio::sync::broadcast::channel(256).0,
        workers: tokio::sync::Semaphore::new(3),
        redis: infra::RedisClient::from_env(),
        search: infra::SearchBackend::from_env(),
        http: reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap(),
    });
    tokio::spawn(companies::run_sync(shared.clone()));
    tokio::spawn(infra::run_notifications(shared.clone()));
    tokio::spawn(billing::run_auto_renew(shared.clone()));
    tokio::spawn(infra::run_jobs(shared.clone()));
    let routes = Router::new()
        .nest_service("/assets", ServeDir::new("frontend"))
        .route(
            "/health",
            get(|State(app): State<Shared>| async move {
                match query("SELECT 1").execute(&app.db).await {
                    Ok(_) => StatusCode::OK,
                    Err(_) => StatusCode::SERVICE_UNAVAILABLE,
                }
            }),
        )
        .route("/api/{action}", post(api))
        .route("/hooks/yookassa", post(billing::webhook))
        .route("/hooks/tbank", post(billing::webhook_tbank))
        .route("/hooks/cloudpayments", post(billing::webhook_cloudpayments))
        .route("/ad/{id}", get(site::ad_click))
        .route("/invoice/{id}/pdf", get(billing::invoice_pdf))
        .route("/invoice/{id}/doc", get(billing::invoice_doc))
        .route("/oauth/callback/{provider}", get(oauth::callback))
        .route(
            "/media",
            post(media::upload).layer(DefaultBodyLimit::max(10 * 1024 * 1024)),
        )
        .route("/photo/{id}/{size}", get(media::serve))
        .route("/events", get(deals::events))
        .route("/robots.txt", get(site::robots))
        .route("/sitemap.xml", get(site::sitemap))
        .route(
            "/credits",
            get(|| async { include_str!("../data/ATTRIBUTION.md") }),
        )
        .fallback(get(site::page))
        .layer(CompressionLayer::new())
        .layer(axum::middleware::map_response(site::secure))
        .with_state(shared);
    let address = env::var("BIND").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = tokio::net::TcpListener::bind(&address).await.expect("BIND");
    println!("ТАКТ {address} · demo={demo}");
    axum::serve(
        listener,
        routes.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .unwrap();
}

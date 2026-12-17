//! Phone challenges, revocable browser sessions, SMS providers and 152-FZ personal data controls.
use super::*;
use rand::Rng;
use sha2::{Digest, Sha256};
use std::net::IpAddr;

/// Shared rolling-window caps for login code dispatches, including demo codes.
pub(super) struct SmsLimits {
    per_peer: i64,
    daily: i64,
}

impl SmsLimits {
    /// Read nonnegative limits; zero explicitly disables dispatch.
    pub(super) fn from_env() -> Self {
        fn limit(name: &str, fallback: u32) -> i64 {
            let value = match env::var(name) {
                Ok(raw) => raw
                    .parse::<u32>()
                    .unwrap_or_else(|_| panic!("Invalid {name}")),
                Err(env::VarError::NotPresent) => fallback,
                Err(_) => panic!("Invalid {name}"),
            };
            i64::from(value)
        }
        Self {
            per_peer: limit("SMS_PER_PEER_10M", 12),
            daily: limit("SMS_DAILY_BUDGET", 500),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SmsProvider {
    SmsRu,
    MtsExolve,
}

impl SmsProvider {
    fn select() -> Self {
        match env::var("SMS_PROVIDER").as_deref() {
            Ok("mts_exolve") => Self::MtsExolve,
            _ => Self::SmsRu,
        }
    }
    fn code(&self) -> &'static str {
        match self {
            Self::SmsRu => "sms_ru",
            Self::MtsExolve => "mts_exolve",
        }
    }
    fn exolve_body(sender: &str, phone: &str, code: &str) -> Data {
        json!({
            "number": sender,
            "destination": phone,
            "text": format!("ТАКТ: код входа {code}. Никому его не сообщайте.")
        })
    }
}

/// Non-secret diagnostics of configured SMS gateways for the CMS admin panel.
pub(super) fn sms_status(demo: bool) -> Data {
    let active = if demo {
        "demo"
    } else {
        SmsProvider::select().code()
    };
    json!({
        "active": active,
        "sms_ru": env::var("SMS_RU_KEY").is_ok_and(|v| !v.trim().is_empty()),
        "mts_exolve": env::var("MTS_EXOLVE_KEY").is_ok_and(|v| !v.trim().is_empty())
            && env::var("MTS_EXOLVE_NUMBER").is_ok_and(|v| !v.trim().is_empty()),
    })
}

async fn reserve_code(app: &App, peer: IpAddr, phone: &str, code: &str) -> Result<()> {
    let requester = digest(&peer.to_canonical().to_string());
    let mut tx = app.db.begin().await?;
    query("LOCK TABLE sms_reservations IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    let available: bool = scalar(
        "SELECT count(*) < $1 AND count(*) FILTER (
            WHERE requester=$2 AND reserved_at>statement_timestamp()-interval '10 minutes'
         ) < $3 FROM sms_reservations WHERE reserved_at>statement_timestamp()-interval '24 hours'",
    )
    .bind(app.sms_limits.daily)
    .bind(&requester)
    .bind(app.sms_limits.per_peer)
    .fetch_one(&mut *tx)
    .await?;
    if !available {
        return Err(Error(
            StatusCode::TOO_MANY_REQUESTS,
            "Лимит отправки кодов исчерпан. Попробуйте позже.".into(),
        ));
    }
    query("INSERT INTO sms_reservations(requester) VALUES($1)")
        .bind(requester)
        .execute(&mut *tx)
        .await?;
    let saved = query(
        "INSERT INTO challenges(phone,digest,sent) VALUES($1,$2,statement_timestamp())
        ON CONFLICT(phone) DO UPDATE SET sent=excluded.sent,digest=excluded.digest,tries=0
        WHERE challenges.sent<excluded.sent-interval '45 seconds'",
    )
    .bind(phone)
    .bind(digest(code))
    .execute(&mut *tx)
    .await?;
    if saved.rows_affected() == 0 {
        return Err(Error(
            StatusCode::TOO_MANY_REQUESTS,
            "Повторите через 45 секунд".into(),
        ));
    }
    tx.commit().await?;
    Ok(())
}

pub(super) fn sha256_hex(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}
fn digest(value: &str) -> String {
    sha256_hex(value)
}
fn session(headers: &HeaderMap) -> String {
    digest(
        headers
            .get("cookie")
            .and_then(|raw| raw.to_str().ok())
            .unwrap_or("")
            .split(';')
            .find_map(|pair| pair.trim().strip_prefix("takt="))
            .unwrap_or(""),
    )
}
/// Enforce the exact browser origin or a non-simple API request without CORS.
pub(super) fn origin(app: &App, headers: &HeaderMap) -> Result<()> {
    if let Some(raw) = headers.get("origin") {
        if raw != app.origin.as_str() {
            return Err(denied());
        }
    } else if headers.get("x-takt").is_none_or(|raw| raw != "1") {
        return Err(denied());
    }
    Ok(())
}
/// Resolve a session against current access and account flags.
pub(super) async fn user(app: &App, headers: &HeaderMap) -> Result<Option<User>> {
    let row = query(
        "SELECT a.id, a.role, coalesce(cr.permissions, '[]'::jsonb) AS perms
         FROM accounts a
         JOIN sessions s ON s.uid=a.id
         LEFT JOIN custom_roles cr ON cr.code=a.custom_role
         WHERE s.digest=$1 AND s.expires>now() AND NOT a.deleted
         AND (a.blocked_until IS NULL OR a.blocked_until<=now())",
    )
    .bind(session(headers))
    .fetch_optional(&app.db)
    .await?;
    Ok(row.map(|item| {
        let perms_json: Data = item.get("perms");
        let perms = perms_json
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        User {
            id: item.get("id"),
            role: item.get("role"),
            perms,
        }
    }))
}
fn phone(input: &str) -> Result<String> {
    let mut digits: String = input.chars().filter(char::is_ascii_digit).collect();
    if digits.starts_with('8') {
        digits.replace_range(..1, "7")
    }
    if !digits.starts_with('7') || digits.len() != 11 {
        return Err(bad("Введите номер в формате +7 999 000-00-00"));
    }
    Ok(digits)
}
async fn sms(app: &App, phone: &str, code: &str) -> Result<()> {
    let fail = || {
        Error(
            StatusCode::BAD_GATEWAY,
            "SMS недоступны. Повторите отправку позже.".into(),
        )
    };
    match SmsProvider::select() {
        SmsProvider::SmsRu => {
            let key = env::var("SMS_RU_KEY").map_err(|_| fail())?;
            let response: Data = app
                .http
                .post("https://sms.ru/sms/send")
                .form(&[
                    ("api_id", key.as_str()),
                    ("to", phone),
                    (
                        "msg",
                        &format!("ТАКТ: код входа {code}. Никому его не сообщайте."),
                    ),
                    ("json", "1"),
                ])
                .send()
                .await
                .map_err(|_| fail())?
                .json()
                .await
                .map_err(|_| fail())?;
            if response["sms"][phone]["status"] != "OK" {
                return Err(fail());
            }
            Ok(())
        }
        SmsProvider::MtsExolve => {
            let key = env::var("MTS_EXOLVE_KEY").map_err(|_| fail())?;
            let sender = env::var("MTS_EXOLVE_NUMBER").map_err(|_| fail())?;
            let response: Data = app
                .http
                .post("https://api.exolve.ru/messaging/v1/SendSMS")
                .bearer_auth(key)
                .json(&SmsProvider::exolve_body(&sender, phone, code))
                .send()
                .await
                .map_err(|_| fail())?
                .error_for_status()
                .map_err(|_| fail())?
                .json()
                .await
                .map_err(|_| fail())?;
            if response["message_id"].as_str().is_none_or(str::is_empty) {
                return Err(fail());
            }
            Ok(())
        }
    }
}
/// Append a versioned 152-FZ consent record within the caller's transaction.
pub(super) async fn record_consent(
    conn: &mut PgConnection,
    uid: i32,
    kind: &str,
    granted: bool,
) -> Result<()> {
    query("INSERT INTO consent_log(uid,kind,version,granted) VALUES($1,$2,'1.0',$3)")
        .bind(uid)
        .bind(kind)
        .bind(granted)
        .execute(conn)
        .await?;
    Ok(())
}
/// Request or redeem a short-lived login code, or terminate the session.
pub(super) async fn enter(
    app: &App,
    headers: &HeaderMap,
    peer: IpAddr,
    action: &str,
    data: &Data,
) -> Result<Response> {
    let secure = if app.origin.starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    let cookie = |token: &str, age: i32| {
        (
            [(
                "set-cookie",
                format!("takt={token}; HttpOnly; Path=/; SameSite=Lax; Max-Age={age}{secure}"),
            )],
            Json(json!({"ok":true})),
        )
            .into_response()
    };
    if action == "logout" {
        query("DELETE FROM sessions WHERE digest=$1")
            .bind(session(headers))
            .execute(&app.db)
            .await?;
        return Ok(cookie("", 0));
    }
    let phone = phone(data.text("phone"))?;
    if action == "code" {
        let code = rand::thread_rng().gen_range(100000..1000000).to_string();
        reserve_code(app, peer, &phone, &code).await?;
        if app.demo {
            return Ok(Json(json!({"demoCode":code})).into_response());
        }
        sms(app, &phone, &code).await?;
        return Ok(Json(json!({"ok":true})).into_response());
    }
    if !data.flag("consent") {
        return Err(bad("Подтвердите согласие на обработку данных"));
    }
    let mut tx = app.db.begin().await?;
    let valid:Option<bool>=scalar("UPDATE challenges SET tries=tries+1 WHERE phone=$1 AND sent>now()-interval '5 minutes' AND tries<5 RETURNING digest=$2").bind(&phone).bind(digest(data.text("code"))).fetch_optional(&mut *tx).await?;
    if valid != Some(true) {
        tx.commit().await?;
        return Err(bad("Код неверный или устарел"));
    }
    query("DELETE FROM challenges WHERE phone=$1")
        .bind(&phone)
        .execute(&mut *tx)
        .await?;
    let name = if data.text("name").is_empty() {
        "Пользователь"
    } else {
        data.required("name", 64)?
    };
    let uid:Option<i32>=scalar("INSERT INTO accounts(phone,name) VALUES($1,$2) ON CONFLICT(phone) DO UPDATE SET phone=excluded.phone WHERE NOT accounts.deleted AND (accounts.blocked_until IS NULL OR accounts.blocked_until<=now()) RETURNING id").bind(phone).bind(name).fetch_optional(&mut *tx).await?;
    let Some(uid) = uid else {
        tx.commit().await?;
        return Err(denied());
    };
    record_consent(&mut tx, uid, "pdn", true).await?;
    let token = Uuid::new_v4().to_string();
    query("INSERT INTO sessions VALUES($1,$2,now()+interval '14 days')")
        .bind(digest(&token))
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(cookie(&token, 1209600))
}
/// Manage only the authenticated user's own contact data, consent history and 152-FZ data export.
pub(super) async fn account(app: &App, user: &User, action: &str, data: &Data) -> Result<Data> {
    if action == "export_data" {
        let profile: Data =
            scalar("SELECT to_jsonb(person)-'blocked_until' FROM accounts person WHERE id=$1")
                .bind(user.id)
                .fetch_one(&app.db)
                .await?;
        let consents: Vec<Data> =
            scalar("SELECT to_jsonb(c) FROM consent_log c WHERE uid=$1 ORDER BY id DESC LIMIT 200")
                .bind(user.id)
                .fetch_all(&app.db)
                .await?;
        let listings: Vec<Data> = scalar(
            "SELECT to_jsonb(item)-'search' FROM listings item WHERE uid=$1 ORDER BY id DESC LIMIT 200",
        )
        .bind(user.id)
        .fetch_all(&app.db)
        .await?;
        let garage: Vec<Data> = scalar(catalog::GARAGE_MODELS)
            .bind(user.id)
            .fetch_all(&app.db)
            .await?;
        let searches: Vec<Data> = scalar(
            "SELECT jsonb_build_object('id',id,'filters',filters) FROM searches WHERE uid=$1 ORDER BY id DESC LIMIT 100",
        )
        .bind(user.id)
        .fetch_all(&app.db)
        .await?;
        let orders: Vec<Data> =
            scalar("SELECT to_jsonb(o) FROM orders o WHERE buyer=$1 ORDER BY id DESC LIMIT 100")
                .bind(user.id)
                .fetch_all(&app.db)
                .await?;
        let payments: Vec<Data> = scalar(
            "SELECT to_jsonb(p)-'url'-'external' FROM payments p WHERE uid=$1 ORDER BY at DESC LIMIT 100",
        )
        .bind(user.id)
        .fetch_all(&app.db)
        .await?;
        return Ok(json!({
            "exported_at": scalar::<_, String>("SELECT now()::text").fetch_one(&app.db).await?,
            "profile": profile,
            "consents": consents,
            "listings": listings,
            "garage": garage,
            "searches": searches,
            "orders": orders,
            "payments": payments,
        }));
    }
    let mut tx = app.db.begin().await?;
    match action {
        "profile" => {
            let marketing = data.flag("marketing");
            let previous: bool = scalar("SELECT marketing FROM accounts WHERE id=$1 FOR UPDATE")
                .bind(user.id)
                .fetch_one(&mut *tx)
                .await?;
            query("UPDATE accounts SET name=$2,email=left($3,254),marketing=$4 WHERE id=$1")
                .bind(user.id)
                .bind(data.required("name", 64)?)
                .bind(data.text("email"))
                .bind(marketing)
                .execute(&mut *tx)
                .await?;
            if marketing != previous {
                record_consent(&mut tx, user.id, "marketing", marketing).await?;
            }
        }
        "alerts" => {
            query("UPDATE alerts SET seen=true WHERE uid=$1")
                .bind(user.id)
                .execute(&mut *tx)
                .await?;
        }
        _ => {
            if user.role != "member" || data.text("confirm") != "УДАЛИТЬ" {
                return Err(denied());
            }
            for sql in [
                "UPDATE accounts SET deleted=true,phone='removed-'||id,name='Удалён',email='',marketing=false WHERE id=$1",
                "DELETE FROM sessions WHERE uid=$1",
                "UPDATE companies SET enabled=false,auto_renew=false WHERE owner=$1",
                "DELETE FROM members WHERE uid=$1",
                "UPDATE listings SET status='archived',auto_expired=false WHERE uid=$1",
                "DELETE FROM searches WHERE uid=$1",
                "DELETE FROM garage WHERE uid=$1",
                "DELETE FROM saved WHERE uid=$1",
                "DELETE FROM push_subscriptions WHERE uid=$1",
                "DELETE FROM notification_log WHERE uid=$1",
            ] {
                query(sql).bind(user.id).execute(&mut *tx).await?;
            }
        }
    }
    tx.commit().await?;
    Ok(json!({"ok":true}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical_phone_number() {
        assert_eq!(
            phone("8 (000) 000-00-01").unwrap(),
            phone("+7 000 000 00 01").unwrap()
        );
        assert!(phone("123").is_err());
    }
    #[test]
    fn mts_exolve_payload_formats_sender_and_destination() {
        let body = SmsProvider::exolve_body("79001112233", "79990000001", "654321");
        assert_eq!(body["number"], "79001112233");
        assert_eq!(body["destination"], "79990000001");
        assert!(body["text"].as_str().unwrap().contains("654321"));
    }
}

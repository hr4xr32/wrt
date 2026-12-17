//! Email OTP login and OAuth2 identity adapters for VK ID and Yandex ID.
use super::*;
use rand::Rng;

const OAUTH_PROVIDERS: &[&str] = &["vk", "yandex"];

/// Non-secret status of email and OAuth2 login providers.
pub(super) fn provider_status(demo: bool) -> Data {
    let has = |k: &str| env::var(k).is_ok_and(|v| !v.trim().is_empty());
    json!({
        "email_login": demo || has("EMAIL_WEBHOOK_URL"),
        "vk_id": demo || (has("VK_CLIENT_ID") && has("VK_CLIENT_SECRET")),
        "yandex_id": demo || (has("YANDEX_CLIENT_ID") && has("YANDEX_CLIENT_SECRET")),
    })
}

fn normalize_email(raw: &str) -> Result<String> {
    let email = raw.trim().to_ascii_lowercase();
    let Some((local, domain)) = email.split_once('@') else {
        return Err(bad("Укажите корректный email"));
    };
    if email.len() > 254
        || local.is_empty()
        || domain.len() < 3
        || !domain.contains('.')
        || email.contains(char::is_whitespace)
    {
        return Err(bad("Укажите корректный email"));
    }
    Ok(email)
}

fn session_cookie(app: &App, token: &str, age: i32) -> Response {
    let secure = if app.origin.starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    (
        [(
            "set-cookie",
            format!("takt={token}; HttpOnly; Path=/; SameSite=Lax; Max-Age={age}{secure}"),
        )],
        Json(json!({"ok":true})),
    )
        .into_response()
}

/// Issue or redeem an email login code, creating or reusing the matching account.
pub(super) async fn email_auth(app: &App, action: &str, data: &Data) -> Result<Response> {
    let email = normalize_email(data.text("email"))?;
    if action == "email_code" {
        let code = rand::thread_rng().gen_range(100000..1000000).to_string();
        let saved = query(
            "INSERT INTO email_challenges(email,digest,sent) VALUES($1,$2,statement_timestamp())
             ON CONFLICT(email) DO UPDATE SET sent=excluded.sent,digest=excluded.digest,tries=0
             WHERE email_challenges.sent<excluded.sent-interval '45 seconds'",
        )
        .bind(&email)
        .bind(auth::sha256_hex(&code))
        .execute(&app.db)
        .await?;
        if saved.rows_affected() == 0 {
            return Err(Error(
                StatusCode::TOO_MANY_REQUESTS,
                "Повторите запрос кода через 45 секунд".into(),
            ));
        }
        if app.demo {
            return Ok(Json(json!({"demoCode": code})).into_response());
        }
        let webhook = env::var("EMAIL_WEBHOOK_URL")
            .map_err(|_| bad("Email-авторизация не настроена (EMAIL_WEBHOOK_URL)"))?;
        let key = env::var("EMAIL_API_KEY").unwrap_or_default();
        let from = env::var("EMAIL_FROM").unwrap_or_else(|_| "noreply@takt.local".into());
        let mut req = app.http.post(&webhook).json(&json!({
            "from": from,
            "to": email,
            "subject": "Код входа ТАКТ",
            "text": format!("Ваш код входа: {code}. Никому его не сообщайте.")
        }));
        if !key.is_empty() {
            req = req.bearer_auth(&key);
        }
        req.send()
            .await
            .map_err(|_| bad("Не удалось отправить письмо"))?
            .error_for_status()
            .map_err(|_| bad("Сервис email отклонил запрос"))?;
        return Ok(Json(json!({"ok": true})).into_response());
    }
    if !data.flag("consent") {
        return Err(bad("Подтвердите согласие на обработку данных"));
    }
    let mut tx = app.db.begin().await?;
    let valid: Option<bool> = scalar(
        "UPDATE email_challenges SET tries=tries+1
         WHERE email=$1 AND sent>now()-interval '5 minutes' AND tries<5
         RETURNING digest=$2",
    )
    .bind(&email)
    .bind(auth::sha256_hex(data.text("code")))
    .fetch_optional(&mut *tx)
    .await?;
    if valid != Some(true) {
        tx.commit().await?;
        return Err(bad("Код неверный или устарел"));
    }
    query("DELETE FROM email_challenges WHERE email=$1")
        .bind(&email)
        .execute(&mut *tx)
        .await?;
    let name = if data.text("name").is_empty() {
        email.split('@').next().unwrap_or("Пользователь")
    } else {
        data.required("name", 64)?
    };
    let existing: Option<(i32, bool, bool)> = scalar(
        "SELECT (id, deleted, coalesce(blocked_until>now(), false))
         FROM accounts WHERE lower(email)=$1 ORDER BY id LIMIT 1",
    )
    .bind(&email)
    .fetch_optional(&mut *tx)
    .await?;
    let uid = if let Some((id, deleted, blocked)) = existing {
        if deleted || blocked {
            tx.commit().await?;
            return Err(denied());
        }
        id
    } else {
        let synthetic_phone = format!("email-{}", &auth::sha256_hex(&email)[..16]);
        scalar("INSERT INTO accounts(phone,name,email) VALUES($1,$2,$3) RETURNING id")
            .bind(synthetic_phone)
            .bind(name)
            .bind(&email)
            .fetch_one(&mut *tx)
            .await?
    };
    auth::record_consent(&mut tx, uid, "pdn", true).await?;
    let token = Uuid::new_v4().to_string();
    query("INSERT INTO sessions VALUES($1,$2,now()+interval '14 days')")
        .bind(auth::sha256_hex(&token))
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(session_cookie(app, &token, 1209600))
}

/// Start an OAuth2 flow for VK ID or Yandex ID (demo returns a direct simulation payload).
pub(super) async fn start(app: &App, data: &Data) -> Result<Data> {
    let provider = data.required("provider", 16)?;
    if !OAUTH_PROVIDERS.contains(&provider) {
        return Err(bad("Поддерживаются только vk и yandex"));
    }
    let state = Uuid::new_v4().to_string();
    if app.demo {
        return Ok(json!({
            "demo": true,
            "provider": provider,
            "state": state,
        }));
    }
    let redirect = format!("{}/oauth/callback/{provider}", app.origin);
    let url = if provider == "vk" {
        let client_id =
            env::var("VK_CLIENT_ID").map_err(|_| bad("VK ID не настроен (VK_CLIENT_ID)"))?;
        let mut s = url::Url::parse("https://id.vk.com/authorize").unwrap();
        s.query_pairs_mut()
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", &redirect)
            .append_pair("response_type", "code")
            .append_pair("scope", "email")
            .append_pair("state", &state);
        s.to_string()
    } else {
        let client_id = env::var("YANDEX_CLIENT_ID")
            .map_err(|_| bad("Яндекс ID не настроен (YANDEX_CLIENT_ID)"))?;
        let mut s = url::Url::parse("https://oauth.yandex.ru/authorize").unwrap();
        s.query_pairs_mut()
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", &redirect)
            .append_pair("response_type", "code")
            .append_pair("state", &state);
        s.to_string()
    };
    app.redis
        .set_ex(&format!("takt:oauth:{state}"), provider, 300)
        .await;
    Ok(json!({"provider": provider, "url": url, "state": state}))
}

/// Complete demo OAuth2 login or link an identity inside demo mode.
pub(super) async fn demo_login(app: &App, data: &Data) -> Result<Response> {
    if !app.demo {
        return Err(denied());
    }
    let provider = data.required("provider", 16)?;
    if !OAUTH_PROVIDERS.contains(&provider) {
        return Err(bad("Поддерживаются только vk и yandex"));
    }
    if !data.flag("consent") {
        return Err(bad("Подтвердите согласие на обработку данных"));
    }
    let ext_id = data.required("external_id", 64)?;
    let display_name = if data.text("name").is_empty() {
        if provider == "vk" {
            "Демо VK ID"
        } else {
            "Демо Яндекс ID"
        }
    } else {
        data.required("name", 64)?
    };
    let email = data.text("email").to_ascii_lowercase();
    let uid = resolve_identity(app, provider, ext_id, display_name, &email).await?;
    let token = Uuid::new_v4().to_string();
    query("INSERT INTO sessions VALUES($1,$2,now()+interval '14 days')")
        .bind(auth::sha256_hex(&token))
        .bind(uid)
        .execute(&app.db)
        .await?;
    Ok(session_cookie(app, &token, 1209600))
}

async fn resolve_identity(
    app: &App,
    provider: &str,
    ext_id: &str,
    display_name: &str,
    email: &str,
) -> Result<i32> {
    let mut tx = app.db.begin().await?;
    let existing: Option<(i32, bool, bool)> = scalar(
        "SELECT (a.id, a.deleted, coalesce(a.blocked_until>now(), false))
         FROM oauth_identities oi JOIN accounts a ON a.id=oi.uid
         WHERE oi.provider=$1 AND oi.external_id=$2",
    )
    .bind(provider)
    .bind(ext_id)
    .fetch_optional(&mut *tx)
    .await?;
    let uid = if let Some((id, deleted, blocked)) = existing {
        if deleted || blocked {
            tx.commit().await?;
            return Err(denied());
        }
        id
    } else {
        let synthetic_phone = format!("{provider}-{}", &auth::sha256_hex(ext_id)[..16]);
        let id: i32 = scalar(
            "INSERT INTO accounts(phone,name,email) VALUES($1,$2,left($3,254)) RETURNING id",
        )
        .bind(synthetic_phone)
        .bind(display_name)
        .bind(email)
        .fetch_one(&mut *tx)
        .await?;
        query(
            "INSERT INTO oauth_identities(provider,external_id,uid,email,display_name)
             VALUES($1,$2,$3,left($4,254),left($5,64))",
        )
        .bind(provider)
        .bind(ext_id)
        .bind(id)
        .bind(email)
        .bind(display_name)
        .execute(&mut *tx)
        .await?;
        id
    };
    auth::record_consent(&mut tx, uid, "pdn", true).await?;
    tx.commit().await?;
    Ok(uid)
}

/// Real OAuth2 callback handler for VK ID and Yandex ID.
pub(super) async fn callback(
    State(app): State<Shared>,
    Path(provider): Path<String>,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Result<Response> {
    if !OAUTH_PROVIDERS.contains(&provider.as_str()) || app.demo {
        return Err(denied());
    }
    let code = params.get("code").ok_or_else(|| bad("Отсутствует code"))?;
    let redirect = format!("{}/oauth/callback/{provider}", app.origin);
    let (ext_id, display_name, email) = if provider == "yandex" {
        let client_id = env::var("YANDEX_CLIENT_ID").map_err(|_| bad("YANDEX_CLIENT_ID"))?;
        let secret = env::var("YANDEX_CLIENT_SECRET").map_err(|_| bad("YANDEX_CLIENT_SECRET"))?;
        let tok: Data = app
            .http
            .post("https://oauth.yandex.ru/token")
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code.as_str()),
                ("client_id", &client_id),
                ("client_secret", &secret),
                ("redirect_uri", &redirect),
            ])
            .send()
            .await
            .map_err(|_| bad("Яндекс ID недоступен"))?
            .error_for_status()
            .map_err(|_| bad("Ошибка токена Яндекс ID"))?
            .json()
            .await
            .map_err(|_| bad("Неверный ответ Яндекс ID"))?;
        let access = tok.required("access_token", 1024)?;
        let info: Data = app
            .http
            .get("https://login.yandex.ru/info?format=json")
            .bearer_auth(access)
            .send()
            .await
            .map_err(|_| bad("Профиль Яндекс ID недоступен"))?
            .json()
            .await
            .map_err(|_| bad("Неверный профиль Яндекс ID"))?;
        (
            info.required("id", 64)?.to_owned(),
            if info.text("display_name").is_empty() {
                "Пользователь Яндекс ID".to_owned()
            } else {
                info.text("display_name").to_owned()
            },
            info.text("default_email").to_owned(),
        )
    } else {
        let client_id = env::var("VK_CLIENT_ID").map_err(|_| bad("VK_CLIENT_ID"))?;
        let secret = env::var("VK_CLIENT_SECRET").map_err(|_| bad("VK_CLIENT_SECRET"))?;
        let tok: Data = app
            .http
            .post("https://id.vk.com/oauth2/auth")
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code.as_str()),
                ("client_id", &client_id),
                ("client_secret", &secret),
                ("redirect_uri", &redirect),
            ])
            .send()
            .await
            .map_err(|_| bad("VK ID недоступен"))?
            .error_for_status()
            .map_err(|_| bad("Ошибка токена VK ID"))?
            .json()
            .await
            .map_err(|_| bad("Неверный ответ VK ID"))?;
        let ext = tok["user_id"]
            .as_i64()
            .map(|v| v.to_string())
            .or_else(|| tok["user_id"].as_str().map(str::to_owned))
            .ok_or_else(|| bad("Не получен user_id VK ID"))?;
        (
            ext,
            "Пользователь VK ID".to_owned(),
            tok.text("email").to_owned(),
        )
    };
    let uid = resolve_identity(&app, &provider, &ext_id, &display_name, &email).await?;
    let token = Uuid::new_v4().to_string();
    query("INSERT INTO sessions VALUES($1,$2,now()+interval '14 days')")
        .bind(auth::sha256_hex(&token))
        .bind(uid)
        .execute(&app.db)
        .await?;
    let secure = if app.origin.starts_with("https:") {
        "; Secure"
    } else {
        ""
    };
    Ok((
        StatusCode::FOUND,
        [
            (
                "set-cookie",
                format!("takt={token}; HttpOnly; Path=/; SameSite=Lax; Max-Age=1209600{secure}"),
            ),
            ("location", "/account".to_owned()),
        ],
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_email_format() {
        assert_eq!(
            normalize_email("  User@Example.RU ").unwrap(),
            "user@example.ru"
        );
        assert!(normalize_email("bad-email").is_err());
        assert!(normalize_email("a@b").is_err());
    }
}

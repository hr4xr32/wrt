//! Delivery worker for the transactional alerts outbox. Gateways receive stable event IDs.
use super::*;

fn webhook(channel: &str) -> Option<String> {
    let value = env::var(format!("{channel}_WEBHOOK_URL")).ok()?;
    let url = url::Url::parse(value.trim()).ok()?;
    (url.scheme() == "https" || matches!(url.host_str(), Some("localhost" | "127.0.0.1")))
        .then(|| url.to_string())
}

pub(super) fn public_key() -> Option<String> {
    webhook("PUSH")?;
    env::var("VAPID_PUBLIC_KEY")
        .ok()
        .filter(|key| !key.trim().is_empty())
}

async fn deliver(app: &App, channel: &str, target: &str) -> Result<bool> {
    let job: Option<Data> = scalar(
        "WITH due AS (
             SELECT id FROM notification_log WHERE channel=lower($1) AND status IN ('queued','sending')
             AND next_attempt<=now() ORDER BY next_attempt,id FOR UPDATE SKIP LOCKED LIMIT 1
         ), claimed AS (
             UPDATE notification_log AS entry SET status='sending',attempts=attempts+1,
             next_attempt=now()+interval '90 seconds' FROM due WHERE entry.id=due.id RETURNING entry.*
         ) SELECT to_jsonb(job) || jsonb_build_object('allowed',
             NOT account.deleted AND CASE WHEN job.channel='email' THEN account.email_alerts AND account.email=job.recipient
             ELSE account.push_alerts AND device.id IS NOT NULL END,
             'keys', jsonb_build_object('auth',device.auth,'p256dh',device.p256dh))
         FROM claimed job LEFT JOIN accounts account ON account.id=job.uid
         LEFT JOIN push_subscriptions device ON job.channel='push' AND device.uid=job.uid AND device.endpoint=job.recipient",
    ).bind(channel).fetch_optional(&app.db).await?;
    let Some(job) = job else { return Ok(false) };
    let id = job["id"].as_i64().expect("outbox id");
    let attempt = job.int("attempts")?;
    let mut code = None;
    let status = if !job.flag("allowed") {
        "cancelled"
    } else {
        let payload = if channel == "PUSH" {
            json!({"id":id,"subscription":{"endpoint":job["recipient"],"keys":job["keys"]},
                   "payload":{"title":"ТАКТ","body":job["body"],"url":job["link"]}})
        } else {
            json!({"id":id,"from":env::var("EMAIL_FROM").unwrap_or_else(|_| "noreply@takt.local".into()),
                   "to":job["recipient"],"subject":"Уведомление ТАКТ","text":job["body"],
                   "link":format!("{}{}",app.origin,job.text("link"))})
        };
        let mut request = app
            .http
            .post(target)
            .header("Idempotency-Key", format!("takt-alert-{id}"))
            .json(&payload);
        if let Ok(key) = env::var(format!("{channel}_API_KEY"))
            && !key.is_empty()
        {
            request = request.bearer_auth(key);
        }
        code = request
            .send()
            .await
            .ok()
            .map(|response| i32::from(response.status().as_u16()));
        match code {
            Some(200..=299) => "sent",
            None | Some(408 | 429 | 500..=599) if attempt < 5 => "queued",
            _ => "failed",
        }
    };
    let mut tx = app.db.begin().await?;
    if channel == "PUSH" && code == Some(410) {
        query("DELETE FROM push_subscriptions WHERE uid=$1 AND endpoint=$2")
            .bind(job.int("uid")?)
            .bind(job.text("recipient"))
            .execute(&mut *tx)
            .await?;
    }
    query("UPDATE notification_log SET status=$2,last_http=$3,next_attempt=now()+interval '15 seconds'*power(2,$4::int) WHERE id=$1 AND attempts=$4 AND status='sending'")
        .bind(id).bind(status).bind(code).bind(attempt).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(true)
}

pub(super) async fn run(app: Shared) {
    if app.demo {
        return;
    }
    loop {
        for channel in ["EMAIL", "PUSH"] {
            let Some(target) = webhook(channel) else {
                continue;
            };
            for _ in 0..20 {
                match deliver(&app, channel, &target).await {
                    Ok(true) => (),
                    Ok(false) => break,
                    Err(_) => {
                        eprintln!("Сбой очереди уведомлений: {channel}");
                        break;
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

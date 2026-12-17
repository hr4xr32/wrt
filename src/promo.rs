//! Shared promotion rules for CMS issuance and billing quotes. A payment is its own reservation.
use super::*;

/// Canonical key shared by the administrator, the invoice and idempotent retries.
pub(crate) fn normalize(raw: &str) -> Result<String> {
    let code = raw.trim();
    if !(3..=32).contains(&code.len())
        || !code
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(bad(
            "Промокод: от 3 до 32 латинских букв, цифр, дефисов или подчёркиваний",
        ));
    }
    Ok(code.to_ascii_uppercase())
}

/// Issue a new, non-reusable code in the CMS audit transaction.
pub(crate) async fn issue(conn: &mut PgConnection, code: &str, data: &Data) -> Result<()> {
    let percent = data.int("percent")?;
    let total = data.int("total_limit")?;
    let per_user = data.int("per_user_limit")?;
    if !(1..=99).contains(&percent) || !(1..=total).contains(&per_user) {
        return Err(bad(
            "Скидка от 1 до 99 %. Лимит на пользователя — от 1 до общего лимита",
        ));
    }
    let scope = data.required("scope", 8)?;
    if !matches!(scope, "all" | "services" | "plans") {
        return Err(bad("Выберите, на что распространяется скидка"));
    }
    let starts_at = if data["starts_at"].is_null() {
        None
    } else {
        Some(data.required("starts_at", 30)?)
    };
    let invalid = || bad("Проверьте даты: нужен период с окончанием в будущем и временем в UTC");
    let inserted = query(
        r"INSERT INTO promos(code,percent,scope,total_limit,per_user_limit,starts_at,expires_at)
          SELECT $1,$2,$3,$4,$5,coalesce($6::text::timestamptz,now()),$7::text::timestamptz
           WHERE ($6 IS NULL OR $6 ~ $8) AND $7 ~ $8 AND $7::text::timestamptz > now()",
    )
    .bind(code)
    .bind(percent)
    .bind(scope)
    .bind(total)
    .bind(per_user)
    .bind(starts_at)
    .bind(data.required("expires_at", 30)?)
    .bind(r"^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d{1,6})?Z$")
    .execute(conn)
    .await
    .map_err(|err| match err.as_database_error() {
        Some(detail) if detail.is_unique_violation() => bad("Такой промокод уже выпущен"),
        Some(detail) if detail.is_check_violation() => invalid(),
        Some(detail) if matches!(detail.code().as_deref(), Some("22007" | "22008" | "22009")) => {
            invalid()
        }
        _ => Error::from(err),
    })?;
    if inserted.rows_affected() == 0 {
        return Err(invalid());
    }
    Ok(())
}

/// Quote the discount while reserving exclusive access to this code until invoice insertion.
pub(super) async fn discount(
    conn: &mut PgConnection,
    code: &str,
    uid: i32,
    plan: bool,
    base: i32,
) -> Result<i32> {
    let unavailable = || bad("Промокод недействителен или не подходит для этой покупки");
    query("SELECT code FROM promos WHERE code=$1 FOR UPDATE")
        .bind(code)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or_else(unavailable)?;
    let (percent, remaining): (i32, bool) = sqlx::query_as(
        "SELECT percent, usage.total < total_limit AND usage.personal < per_user_limit
           FROM promos CROSS JOIN (
               SELECT count(*) AS total, count(*) FILTER (WHERE uid=$2) AS personal
                 FROM payments WHERE promo=$1 AND state <> 'failed'
           ) usage
          WHERE code=$1 AND disabled_at IS NULL AND scope IN ('all',$3)
            AND starts_at <= statement_timestamp() AND expires_at > statement_timestamp()",
    )
    .bind(code)
    .bind(uid)
    .bind(if plan { "plans" } else { "services" })
    .fetch_optional(conn)
    .await?
    .ok_or_else(unavailable)?;
    if !remaining {
        return Err(bad(
            "Лимит промокода исчерпан. Проверьте ожидающие счета в истории",
        ));
    }
    let discount = (i64::from(base) * i64::from(percent) / 100) as i32;
    if discount <= 0 || discount >= base {
        return Err(bad("Для этой цены скидка меньше рубля"));
    }
    Ok(discount)
}

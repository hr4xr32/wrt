//! Platform-service invoices across YooKassa, T-Bank EACQ, CloudPayments and Demo gateways.
//! The marketplace never settles vehicle or shop purchases.
use super::*;
use sha2::{Digest, Sha256};

#[path = "promo.rs"]
pub(super) mod promo;

#[derive(PartialEq)]
enum Gateway {
    Demo,
    YooKassa,
    TBank,
    CloudPayments,
}

impl Gateway {
    fn select(app: &App) -> Result<Self> {
        if app.demo {
            Ok(Self::Demo)
        } else {
            match env::var("PAYMENT_PROVIDER").as_deref() {
                Ok("yookassa") => Ok(Self::YooKassa),
                Ok("tbank") => Ok(Self::TBank),
                Ok("cloudpayments") => Ok(Self::CloudPayments),
                _ => Err(bad("Приём платежей выключен")),
            }
        }
    }
    fn code(&self) -> &'static str {
        match self {
            Self::Demo => "demo",
            Self::YooKassa => "yookassa",
            Self::TBank => "tbank",
            Self::CloudPayments => "cloudpayments",
        }
    }
    fn checkout_body(invoice: &Data, origin: &str) -> Result<Data> {
        let id = invoice.text("id");
        Ok(json!({
            "amount":{"value":format!("{}.00",invoice.int("amount")?),"currency":"RUB"},
            "confirmation":{"type":"redirect","return_url":format!("{origin}/billing?invoice={id}")},
            "capture":true,"metadata":{"invoice":id},"description":"Услуги ТАКТ"
        }))
    }
    fn check_amount(invoice: &Data, result: &Data) -> Result<()> {
        if result["metadata"]["invoice"] != invoice["id"]
            || result["amount"]["currency"] != "RUB"
            || result["amount"]["value"] != format!("{}.00", invoice.int("amount")?)
        {
            return Err(denied());
        }
        Ok(())
    }
    /// Compute official T-Bank EACQ SHA-256 Token from root scalar key-value pairs + Password.
    fn tbank_token(mut fields: Vec<(String, String)>, password: &str) -> String {
        fields.push(("Password".into(), password.into()));
        fields.sort_by(|a, b| a.0.cmp(&b.0));
        let concatenated: String = fields.into_iter().map(|(_, v)| v).collect();
        format!("{:x}", Sha256::digest(concatenated.as_bytes()))
    }
    fn tbank_init_body(
        invoice: &Data,
        origin: &str,
        terminal: &str,
        password: &str,
    ) -> Result<Data> {
        let id = invoice.text("id");
        let amount_kopecks = i64::from(invoice.int("amount")?) * 100;
        let success_url = format!("{origin}/billing?invoice={id}");
        let fail_url = format!("{origin}/billing?invoice={id}&fail=1");
        let desc = "Услуги ТАКТ";
        let token = Self::tbank_token(
            vec![
                ("TerminalKey".into(), terminal.into()),
                ("Amount".into(), amount_kopecks.to_string()),
                ("OrderId".into(), id.into()),
                ("Description".into(), desc.into()),
                ("SuccessURL".into(), success_url.clone()),
                ("FailURL".into(), fail_url.clone()),
            ],
            password,
        );
        Ok(json!({
            "TerminalKey": terminal,
            "Amount": amount_kopecks,
            "OrderId": id,
            "Description": desc,
            "SuccessURL": success_url,
            "FailURL": fail_url,
            "Token": token
        }))
    }
    fn cloudpayments_order_body(invoice: &Data, origin: &str) -> Result<Data> {
        let id = invoice.text("id");
        Ok(json!({
            "Amount": invoice.int("amount")?,
            "Currency": "RUB",
            "Description": "Услуги ТАКТ",
            "InvoiceId": id,
            "SuccessRedirectUrl": format!("{origin}/billing?invoice={id}"),
            "FailRedirectUrl": format!("{origin}/billing?invoice={id}&fail=1")
        }))
    }
    async fn checkout(&self, app: &App, invoice: &Data) -> Result<(String, String)> {
        let id = invoice.text("id");
        match self {
            Self::Demo => Ok((id.to_string(), format!("/billing?invoice={id}"))),
            Self::YooKassa => {
                let result = yookassa_request(
                    app.http
                        .post("https://api.yookassa.ru/v3/payments")
                        .header("Idempotence-Key", id)
                        .json(&Self::checkout_body(invoice, &app.origin)?),
                )
                .await?;
                Self::check_amount(invoice, &result)?;
                let url = result["confirmation"].required("confirmation_url", 2048)?;
                if !url.starts_with("https://") {
                    return Err(bad("Неверная ссылка на оплату"));
                }
                Ok((result.required("id", 100)?.into(), url.into()))
            }
            Self::TBank => {
                let unavailable = || {
                    Error(
                        StatusCode::BAD_GATEWAY,
                        "Т-Банк недоступен. Проверьте подключение или повторите позже.".into(),
                    )
                };
                let terminal = env::var("TBANK_TERMINAL_KEY").map_err(|_| unavailable())?;
                let password = env::var("TBANK_PASSWORD").map_err(|_| unavailable())?;
                let body = Self::tbank_init_body(invoice, &app.origin, &terminal, &password)?;
                let result: Data = app
                    .http
                    .post("https://securepay.tinkoff.ru/v2/Init")
                    .json(&body)
                    .send()
                    .await
                    .map_err(|_| unavailable())?
                    .error_for_status()
                    .map_err(|_| unavailable())?
                    .json()
                    .await
                    .map_err(|_| unavailable())?;
                if !result.flag("Success") {
                    return Err(unavailable());
                }
                let url = result.required("PaymentURL", 2048)?;
                if !url.starts_with("https://") {
                    return Err(bad("Неверная ссылка на оплату"));
                }
                let ext = result["PaymentId"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| result["PaymentId"].as_i64().map(|v| v.to_string()))
                    .filter(|s| !s.is_empty() && s.len() <= 100)
                    .ok_or_else(unavailable)?;
                Ok((ext, url.into()))
            }
            Self::CloudPayments => {
                let unavailable = || {
                    Error(
                        StatusCode::BAD_GATEWAY,
                        "CloudPayments недоступен. Проверьте подключение или повторите позже."
                            .into(),
                    )
                };
                let pub_id = env::var("CLOUDPAYMENTS_PUBLIC_ID").map_err(|_| unavailable())?;
                let secret = env::var("CLOUDPAYMENTS_API_SECRET").map_err(|_| unavailable())?;
                let result: Data = app
                    .http
                    .post("https://api.cloudpayments.ru/orders/create")
                    .basic_auth(pub_id, Some(secret))
                    .json(&Self::cloudpayments_order_body(invoice, &app.origin)?)
                    .send()
                    .await
                    .map_err(|_| unavailable())?
                    .error_for_status()
                    .map_err(|_| unavailable())?
                    .json()
                    .await
                    .map_err(|_| unavailable())?;
                if !result.flag("Success") {
                    return Err(unavailable());
                }
                let url = result["Model"].required("Url", 2048)?;
                if !url.starts_with("https://") {
                    return Err(bad("Неверная ссылка на оплату"));
                }
                let ext = result["Model"].required("Id", 100)?;
                Ok((ext.into(), url.into()))
            }
        }
    }
    async fn verify(&self, app: &App, invoice: &Data, demo_success: bool) -> Result<&'static str> {
        if invoice["provider"] != self.code() {
            return Err(denied());
        }
        match self {
            Self::Demo => Ok(if demo_success { "paid" } else { "failed" }),
            Self::YooKassa => {
                let result = yookassa_request(app.http.get(format!(
                    "https://api.yookassa.ru/v3/payments/{}",
                    invoice.required("external", 100)?
                )))
                .await?;
                Self::check_amount(invoice, &result)?;
                if result["id"] != invoice["external"] {
                    return Err(denied());
                }
                Ok(match result.text("status") {
                    "succeeded" if result.flag("paid") => "paid",
                    "canceled" => "failed",
                    _ => "pending",
                })
            }
            Self::TBank => {
                let unavailable = || {
                    Error(
                        StatusCode::BAD_GATEWAY,
                        "Т-Банк недоступен. Проверьте подключение или повторите позже.".into(),
                    )
                };
                let terminal = env::var("TBANK_TERMINAL_KEY").map_err(|_| unavailable())?;
                let password = env::var("TBANK_PASSWORD").map_err(|_| unavailable())?;
                let ext = invoice.required("external", 100)?;
                let token = Self::tbank_token(
                    vec![
                        ("TerminalKey".into(), terminal.clone()),
                        ("PaymentId".into(), ext.into()),
                    ],
                    &password,
                );
                let result: Data = app
                    .http
                    .post("https://securepay.tinkoff.ru/v2/GetState")
                    .json(&json!({"TerminalKey": terminal, "PaymentId": ext, "Token": token}))
                    .send()
                    .await
                    .map_err(|_| unavailable())?
                    .error_for_status()
                    .map_err(|_| unavailable())?
                    .json()
                    .await
                    .map_err(|_| unavailable())?;
                if !result.flag("Success")
                    || result.text("OrderId") != invoice.text("id")
                    || result["Amount"].as_i64() != Some(i64::from(invoice.int("amount")?) * 100)
                {
                    return Err(denied());
                }
                Ok(match result.text("Status") {
                    "CONFIRMED" => "paid",
                    "REJECTED" | "CANCELED" | "DEADLINE_EXPIRED" => "failed",
                    _ => "pending",
                })
            }
            Self::CloudPayments => {
                let unavailable = || {
                    Error(
                        StatusCode::BAD_GATEWAY,
                        "CloudPayments недоступен. Проверьте подключение или повторите позже."
                            .into(),
                    )
                };
                let pub_id = env::var("CLOUDPAYMENTS_PUBLIC_ID").map_err(|_| unavailable())?;
                let secret = env::var("CLOUDPAYMENTS_API_SECRET").map_err(|_| unavailable())?;
                let result: Data = app
                    .http
                    .post("https://api.cloudpayments.ru/payments/find")
                    .basic_auth(pub_id, Some(secret))
                    .json(&json!({"InvoiceId": invoice.text("id")}))
                    .send()
                    .await
                    .map_err(|_| unavailable())?
                    .error_for_status()
                    .map_err(|_| unavailable())?
                    .json()
                    .await
                    .map_err(|_| unavailable())?;
                if !result.flag("Success") {
                    return Ok("pending");
                }
                let model = &result["Model"];
                let expected = f64::from(invoice.int("amount")?);
                let paid_amount = model["Amount"].as_f64().unwrap_or(-1.0);
                if model.text("Currency") != "RUB" || (paid_amount - expected).abs() > 0.001 {
                    return Err(denied());
                }
                Ok(match model.text("Status") {
                    "Completed" => "paid",
                    "Declined" | "Cancelled" => "failed",
                    _ => "pending",
                })
            }
        }
    }
}

/// Non-secret diagnostics of configured payment providers for CMS admin panel.
pub(super) fn provider_status(demo: bool) -> Data {
    let active = if demo {
        "demo".into()
    } else {
        env::var("PAYMENT_PROVIDER").unwrap_or_else(|_| "disabled".into())
    };
    let present = |k: &str| env::var(k).is_ok_and(|v| !v.trim().is_empty());
    json!({
        "active": active,
        "yookassa": present("YOOKASSA_SHOP") && present("YOOKASSA_KEY"),
        "tbank": present("TBANK_TERMINAL_KEY") && present("TBANK_PASSWORD"),
        "cloudpayments": present("CLOUDPAYMENTS_PUBLIC_ID") && present("CLOUDPAYMENTS_API_SECRET"),
    })
}

async fn yookassa_request(builder: reqwest::RequestBuilder) -> Result<Data> {
    let unavailable = || {
        Error(
            StatusCode::BAD_GATEWAY,
            "ЮKassa недоступна. Проверьте подключение или повторите позже.".into(),
        )
    };
    builder
        .basic_auth(
            env::var("YOOKASSA_SHOP").map_err(|_| unavailable())?,
            Some(env::var("YOOKASSA_KEY").map_err(|_| unavailable())?),
        )
        .send()
        .await
        .map_err(|_| unavailable())?
        .error_for_status()
        .map_err(|_| unavailable())?
        .json()
        .await
        .map_err(|_| unavailable())
}

async fn eligible_plan(
    conn: &mut PgConnection,
    company: i32,
    plan: &str,
    uid: i32,
) -> Result<Option<i32>> {
    query("SELECT id FROM companies WHERE id=$1 FOR UPDATE")
        .bind(company)
        .fetch_one(&mut *conn)
        .await?;
    Ok(scalar(include_str!("eligible_plan.sql"))
        .bind(company)
        .bind(plan)
        .bind(uid)
        .fetch_optional(conn)
        .await?)
}

async fn base_price(
    conn: &mut PgConnection,
    uid: i32,
    code: &str,
    company: Option<i32>,
    listing: Option<i32>,
    months: i32,
) -> Result<i32> {
    if let Some(company) = company {
        let firm = listings::membership(conn, uid, company, true).await?;
        if firm["access"] != "owner" || listing.is_some() {
            return Err(denied());
        }
        if (firm["kind"] == "shop") != matches!(code, "shop" | "wholesale") {
            return Err(bad("Неподходящий тариф"));
        }
        let monthly = eligible_plan(conn, company, code, uid)
            .await?
            .ok_or_else(|| bad("Проверьте лимиты объявлений, сотрудников и филиалов"))?;
        monthly
            .checked_mul(if months == 12 { 10 } else { 1 })
            .filter(|amount| *amount > 0)
            .ok_or_else(|| bad("Тариф недоступен для оплаты"))
    } else {
        if matches!(code, "boost" | "renew" | "highlight") {
            let id = listing.ok_or_else(|| bad("Выберите объявление"))?;
            let item = listings::owned(conn, uid, id).await?;
            if item["status"] != "published" {
                return Err(bad("Услуга доступна только для опубликованного объявления"));
            }
        } else if listing.is_some() || !matches!(code, "extra" | "extra_pack" | "pack") {
            return Err(denied());
        }
        Ok(scalar("SELECT price FROM services WHERE code=$1 FOR SHARE")
            .bind(code)
            .fetch_one(conn)
            .await?)
    }
}

async fn buy(app: &App, user: &User, data: &Data) -> Result<Data> {
    let gateway = Gateway::select(app)?;
    let id: Uuid = data
        .required("request", 36)?
        .parse()
        .map_err(|_| bad("Нужен UUID запроса"))?;
    let code = data.required("product", 48)?;
    let optional_id = |key: &str| (!data[key].is_null()).then(|| data.int(key)).transpose();
    let company = optional_id("company")?;
    let listing = optional_id("listing")?;
    let months = match &data["annual"] {
        Data::Null | Data::Bool(false) => 1,
        _ if data.flag("annual") => 12,
        _ => return Err(bad("Проверьте срок подписки")),
    };
    let promo = match &data["promo"] {
        Data::Null => None,
        Data::String(raw) if raw.trim().is_empty() => None,
        Data::String(raw) => Some(promo::normalize(raw)?),
        _ => return Err(bad("Проверьте промокод")),
    };
    if !data["preview"].is_null() && !data["preview"].is_boolean() {
        return Err(bad("Проверьте параметр preview"));
    }
    let preview = data.flag("preview");
    let mut tx = app.db.begin().await?;
    query("SELECT pg_advisory_xact_lock(hashtextextended($1::uuid::text,0))")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let existing: Option<Data> = scalar("SELECT to_jsonb(pay) FROM payments pay WHERE id=$1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let invoice = if let Some(invoice) = existing {
        if invoice["uid"] != user.id {
            return Err(absent());
        }
        if invoice["product"] != code
            || invoice.number("company") != company
            || invoice.number("listing") != listing
            || invoice["months"] != months
            || invoice["promo"].as_str() != promo.as_deref()
            || invoice["provider"] != gateway.code()
        {
            return Err(bad("Номер счёта уже используется"));
        }
        invoice
    } else {
        if company.is_none() && months != 1 {
            return Err(bad("Годовой период доступен только для подписки"));
        }
        let base = base_price(&mut tx, user.id, code, company, listing, months).await?;
        let discount = match &promo {
            Some(key) => promo::discount(&mut tx, key, user.id, company.is_some(), base).await?,
            None => 0,
        };
        let amount = base - discount;
        if preview {
            return Ok(json!({
                "preview":true,"base_amount":base,"discount":discount,"amount":amount,"promo":promo
            }));
        }
        scalar(
            "INSERT INTO payments AS pay(id,uid,company,listing,product,months,amount,provider,promo,discount)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) RETURNING to_jsonb(pay)",
        )
            .bind(id)
            .bind(user.id)
            .bind(company)
            .bind(listing)
            .bind(code)
            .bind(months)
            .bind(amount)
            .bind(gateway.code())
            .bind(promo)
            .bind(discount)
            .fetch_one(&mut *tx)
            .await?
    };
    if !data["expected_amount"].is_null() && invoice["amount"] != data.int("expected_amount")? {
        return Err(bad("Цена изменилась. Проверьте сумму ещё раз"));
    }
    tx.commit().await?;
    if preview || invoice["state"] != "pending" || !invoice["url"].is_null() {
        return Ok(invoice);
    }
    let (external, url) = gateway.checkout(app, &invoice).await?;
    query("UPDATE payments SET external=$2,url=$3 WHERE id=$1 AND state='pending' AND url IS NULL")
        .bind(id)
        .bind(external)
        .bind(url)
        .execute(&app.db)
        .await?;
    Ok(scalar("SELECT to_jsonb(pay) FROM payments pay WHERE id=$1")
        .bind(id)
        .fetch_one(&app.db)
        .await?)
}

fn credit_grant(product: &str) -> (&'static str, i32) {
    match product {
        "pack" => ("pack", 5),
        "extra_pack" => ("extra", 5),
        _ => ("extra", 1),
    }
}

async fn reconcile(app: &App, invoice: Data, success: bool, retry: bool) -> Result<Data> {
    let reapply = retry && invoice["state"] == "paid" && !invoice.text("issue").is_empty();
    if invoice["state"] != "pending" && !reapply {
        return Ok(invoice);
    }
    let state = if reapply {
        "paid"
    } else {
        Gateway::select(app)?.verify(app, &invoice, success).await?
    };
    let mut tx = app.db.begin().await?;
    let payment:Option<Data>=scalar("UPDATE payments pay SET state=$2,issue='',settled=CASE WHEN $3 THEN settled WHEN $2<>'pending' THEN now() END WHERE id::text=$1 AND (CASE WHEN $3 THEN state='paid' AND issue<>'' ELSE state='pending' END) RETURNING to_jsonb(pay)").bind(invoice.text("id")).bind(state).bind(reapply).fetch_optional(&mut *tx).await?;
    if let Some(mut payment) = payment {
        let uid = payment.int("uid")?;
        let mut issue = "";
        if state == "paid" {
            if let Some(company) = payment.number("company") {
                if eligible_plan(&mut tx, company, payment.text("product"), uid)
                    .await?
                    .is_none()
                {
                    issue = "Тариф не активирован. Проверьте доступ к компании, лимиты объявлений, сотрудников и филиалов, затем повторите активацию.";
                } else {
                    query(include_str!("activate_plan.sql"))
                        .bind(company)
                        .bind(payment.text("product"))
                        .bind(payment.int("months")?)
                        .bind(
                            payment
                                .text("id")
                                .parse::<Uuid>()
                                .map_err(|_| bad("Номер счёта"))?,
                        )
                        .bind(payment.int("amount")?)
                        .execute(&mut *tx)
                        .await?;
                }
            } else if let Some(listing) = payment.number("listing") {
                if !listings::apply_service(&mut tx, uid, listing, payment.text("product")).await? {
                    issue = "Услуга не применена. Проверьте статус объявления, остатки и лимиты, затем повторите активацию.";
                }
            } else {
                let (credit_product, qty) = credit_grant(payment.text("product"));
                query("INSERT INTO credits(uid,product,balance) VALUES($1,$2,$3) ON CONFLICT(uid,product) DO UPDATE SET balance=credits.balance+excluded.balance")
                    .bind(uid)
                    .bind(credit_product)
                    .bind(qty)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        if !issue.is_empty() {
            query("UPDATE payments SET issue=$2 WHERE id::text=$1")
                .bind(payment.text("id"))
                .bind(issue)
                .execute(&mut *tx)
                .await?;
            payment["issue"] = json!(issue);
        }
        if state != "pending" && (!reapply || issue.is_empty()) {
            notify(
                &mut tx,
                uid,
                if !issue.is_empty() {
                    issue
                } else if state == "paid" {
                    "Услуга оплачена и активирована"
                } else {
                    "Платёж отклонён"
                },
                "/billing",
            )
            .await?;
        }
        tx.commit().await?;
        return Ok(payment);
    }
    Ok(
        scalar("SELECT to_jsonb(pay) FROM payments pay WHERE id::text=$1")
            .bind(invoice.text("id"))
            .fetch_one(&app.db)
            .await?,
    )
}
/// Treat the YooKassa event only as a trigger to fetch authoritative payment state.
pub(super) async fn webhook(
    State(app): State<Shared>,
    Json(event): Json<Data>,
) -> Result<StatusCode> {
    if app.demo {
        return Err(denied());
    }
    let invoice =
        scalar("SELECT to_jsonb(pay) FROM payments pay WHERE external=$1 AND provider='yookassa'")
            .bind(event["object"].required("id", 100)?)
            .fetch_one(&app.db)
            .await?;
    reconcile(&app, invoice, false, false).await?;
    Ok(StatusCode::OK)
}
/// Verify T-Bank EACQ notification token and reconcile via GetState.
pub(super) async fn webhook_tbank(
    State(app): State<Shared>,
    Json(event): Json<Data>,
) -> Result<&'static str> {
    if app.demo {
        return Err(denied());
    }
    let password = env::var("TBANK_PASSWORD").map_err(|_| denied())?;
    let given = event.required("Token", 128)?;
    let mut fields = Vec::new();
    if let Some(map) = event.as_object() {
        for (k, v) in map {
            if k == "Token" || v.is_object() || v.is_array() || v.is_null() {
                continue;
            }
            let val = match v {
                Data::String(s) => s.clone(),
                Data::Bool(b) => b.to_string(),
                Data::Number(n) => n.to_string(),
                _ => continue,
            };
            fields.push((k.clone(), val));
        }
    }
    if Gateway::tbank_token(fields, &password) != given {
        return Err(denied());
    }
    let ext = event["PaymentId"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| event["PaymentId"].as_i64().map(|v| v.to_string()))
        .ok_or_else(|| bad("PaymentId"))?;
    let invoice =
        scalar("SELECT to_jsonb(pay) FROM payments pay WHERE external=$1 AND provider='tbank'")
            .bind(ext)
            .fetch_one(&app.db)
            .await?;
    reconcile(&app, invoice, false, false).await?;
    Ok("OK")
}
/// Trigger authoritative CloudPayments status lookup from notification payload.
pub(super) async fn webhook_cloudpayments(
    State(app): State<Shared>,
    Json(event): Json<Data>,
) -> Result<Json<Data>> {
    if app.demo {
        return Err(denied());
    }
    let invoice_id = event.required("InvoiceId", 64)?;
    let invoice = scalar(
        "SELECT to_jsonb(pay) FROM payments pay WHERE id::text=$1 AND provider='cloudpayments'",
    )
    .bind(invoice_id)
    .fetch_one(&app.db)
    .await?;
    reconcile(&app, invoice, false, false).await?;
    Ok(Json(json!({"code": 0})))
}
async fn load_invoice_for_doc(app: &App, headers: &HeaderMap, id: &str) -> Result<(Data, String)> {
    let user = auth::user(app, headers)
        .await?
        .ok_or_else(|| Error(StatusCode::UNAUTHORIZED, "Войдите в аккаунт".into()))?;
    let invoice: Data = scalar(
        "SELECT to_jsonb(p)||jsonb_build_object(
            'company_name', coalesce(c.name,''),
            'user_name', coalesce(a.name,''),
            'base_amount', p.amount + p.discount
         )
         FROM payments p
         LEFT JOIN companies c ON c.id=p.company
         LEFT JOIN accounts a ON a.id=p.uid
         WHERE p.id::text=$1",
    )
    .bind(id)
    .fetch_one(&app.db)
    .await?;
    if invoice.number("uid") != Some(user.id) && !user.has_perm("finance") {
        return Err(denied());
    }
    let site_name: String = scalar("SELECT value FROM settings WHERE key='site_name'")
        .fetch_optional(&app.db)
        .await?
        .unwrap_or_else(|| "ТАКТ".into());
    Ok((invoice, site_name))
}

/// Serve a downloadable PDF 1.4 invoice & closing act for a payment.
pub(super) async fn invoice_pdf(
    State(app): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    let (invoice, site_name) = load_invoice_for_doc(&app, &headers, &id).await?;
    let bytes = pdf::render_invoice_pdf(&invoice, &site_name);
    let safe_id: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    Ok((
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/pdf".to_string(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                format!("inline; filename=\"invoice-{safe_id}.pdf\""),
            ),
        ],
        bytes,
    )
        .into_response())
}

/// Serve a Russian UTF-8 printable HTML invoice & closing act document.
pub(super) async fn invoice_doc(
    State(app): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    let (invoice, site_name) = load_invoice_for_doc(&app, &headers, &id).await?;
    let html = pdf::render_invoice_html(&invoice, &site_name);
    Ok((
        [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
        html,
    )
        .into_response())
}

/// Process due auto-renewing company subscriptions (called by scheduler and admin tick).
pub(super) async fn process_auto_renewals(app: &App) -> Result<Data> {
    let due: Vec<Data> = scalar(
        "WITH due AS (
             SELECT c.id,c.owner,c.plan,c.valid_until FROM companies c
             LEFT JOIN renewal_cycles r ON r.company=c.id AND r.period_end=c.valid_until
             WHERE enabled AND auto_renew AND valid_until <= now() + interval '1 day'
               AND (r.checked_at IS NULL OR r.checked_at < now() - interval '30 minutes')
             ORDER BY r.checked_at NULLS FIRST,c.id LIMIT 50 FOR UPDATE OF c SKIP LOCKED
         ), claimed AS (
             INSERT INTO renewal_cycles(company,period_end) SELECT id,valid_until FROM due
             ON CONFLICT(company,period_end) DO UPDATE SET checked_at=now()
             WHERE renewal_cycles.checked_at < now() - interval '30 minutes'
             RETURNING company,request
         ) SELECT jsonb_build_object('id',id,'owner',owner,'plan',plan,'request',request)
           FROM due JOIN claimed ON company=id",
    )
    .fetch_all(&app.db)
    .await?;
    let mut renewed = 0usize;
    let mut invoices = Vec::new();
    for firm in &due {
        let cid = firm.int("id")?;
        let owner = firm.int("owner")?;
        let plan = firm.text("plan");
        let actor = User {
            id: owner,
            role: "user".into(),
            perms: Vec::new(),
        };
        let payload = json!({
            "request": firm["request"],
            "product": plan,
            "company": cid,
            "annual": false,
        });
        if let Ok(inv) = buy(app, &actor, &payload).await {
            let inv_id = inv.text("id").to_owned();
            if app.demo
                && let Ok(settled) = reconcile(app, inv, true, false).await
                && settled.text("state") == "paid"
            {
                renewed += 1;
            }
            invoices.push(inv_id);
        }
    }
    Ok(json!({"checked": due.len(), "renewed": renewed, "invoices": invoices}))
}

/// Background scheduler that runs recurring subscription renewals hourly.
pub(super) async fn run_auto_renew(app: Shared) {
    loop {
        tokio::time::sleep(Duration::from_secs(3600)).await;
        if let Err(err) = process_auto_renewals(&app).await {
            eprintln!("Auto-renew: {}", err.1);
        }
    }
}

/// Retrieve ledger history, consume a bump, toggle auto-renew, create/settle an invoice or refund unused demo credits.
pub(super) async fn command(app: &App, user: &User, action: &str, data: &Data) -> Result<Data> {
    match action {
        "buy" => buy(app, user, data).await,
        "settle" => {
            let invoice =
                scalar("SELECT to_jsonb(pay) FROM payments pay WHERE id::text=$1 AND uid=$2")
                    .bind(data.text("id"))
                    .bind(user.id)
                    .fetch_one(&app.db)
                    .await?;
            reconcile(app, invoice, data.flag("success"), data.flag("retry")).await
        }
        "payments" => {
            let items: Vec<Data> = scalar(
                "SELECT to_jsonb(pay) FROM payments pay WHERE uid=$1 ORDER BY at DESC LIMIT 100",
            )
            .bind(user.id)
            .fetch_all(&app.db)
            .await?;
            let credits: Option<Data> =
                scalar("SELECT jsonb_object_agg(product,balance) FROM credits WHERE uid=$1")
                    .bind(user.id)
                    .fetch_one(&app.db)
                    .await?;
            let firms: Vec<Data> = scalar(
                "SELECT jsonb_build_object('id',id,'name',name,'plan',plan,'valid_until',valid_until,'auto_renew',auto_renew,'auto_renew_at',auto_renew_at) FROM companies WHERE owner=$1 AND enabled ORDER BY id",
            )
            .bind(user.id)
            .fetch_all(&app.db)
            .await?;
            let receivables: Vec<Data> = scalar(
                "SELECT to_jsonb(r)||jsonb_build_object('company_name',c.name)
                 FROM receivables r JOIN companies c ON c.id=r.company
                 WHERE c.owner=$1 ORDER BY r.status, r.due_at LIMIT 50",
            )
            .bind(user.id)
            .fetch_all(&app.db)
            .await?;
            Ok(json!({"items":items,"credits":credits,"firms":firms,"receivables":receivables}))
        }
        "auto_renew" => {
            let company = data.int("company")?;
            let enabled = data.flag("enabled");
            let mut tx = app.db.begin().await?;
            let firm = listings::membership(&mut tx, user.id, company, true).await?;
            if firm["access"] != "owner" {
                return Err(denied());
            }
            query("UPDATE companies SET auto_renew=$2,auto_renew_at=now() WHERE id=$1")
                .bind(company)
                .bind(enabled)
                .execute(&mut *tx)
                .await?;
            auth::record_consent(&mut tx, user.id, "auto_renew", enabled).await?;
            log(
                &mut tx,
                user.id,
                "auto_renew",
                format!("{company}:{enabled}"),
            )
            .await?;
            tx.commit().await?;
            Ok(json!({"ok":true,"company":company,"auto_renew":enabled}))
        }
        "use_credit" => {
            let id = data.int("listing")?;
            let mut tx = app.db.begin().await?;
            let item = listings::owned(&mut tx, user.id, id).await?;
            if item["status"]!="published"||query("UPDATE credits SET balance=balance-1 WHERE uid=$1 AND product='pack' AND balance>0").bind(user.id).execute(&mut *tx).await?.rows_affected()!=1{return Err(bad("Нет доступных поднятий или объявление не опубликовано"))}
            query("UPDATE listings SET updated=now() WHERE id=$1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            Ok(json!({"ok":true}))
        }
        _ => {
            user.admin()?;
            if !app.demo {
                return Err(denied());
            }
            let mut tx = app.db.begin().await?;
            let invoice:Data=scalar("UPDATE payments pay SET state='refunded' WHERE id::text=$1 AND state='paid' AND provider='demo' AND (product IN ('extra','extra_pack','pack') OR issue<>'') RETURNING to_jsonb(pay)").bind(data.text("id")).fetch_one(&mut *tx).await?;
            let (credit_product, quantity) = credit_grant(invoice.text("product"));
            if invoice.text("issue").is_empty() && query(
                "UPDATE credits SET balance=balance-$3 WHERE uid=$1 AND product=$2 AND balance>=$3",
            )
            .bind(invoice.int("uid")?)
            .bind(credit_product)
            .bind(quantity)
            .execute(&mut *tx)
            .await?
            .rows_affected()
                != 1
            {
                return Err(bad("Пакет уже использован"));
            }
            log(&mut tx, user.id, action, data.text("id")).await?;
            tx.commit().await?;
            Ok(invoice)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkout_and_verification_use_net_rubles() {
        let invoice = json!({
            "id":Uuid::new_v4(), "promo":"TEST", "base_amount":1290,"discount":322,"amount":968
        });
        let mut body = Gateway::checkout_body(&invoice, "https://example.test").unwrap();
        assert_eq!(body["amount"], json!({"value":"968.00","currency":"RUB"}));
        assert_eq!(body["metadata"]["invoice"], invoice["id"]);
        Gateway::check_amount(&invoice, &body).unwrap();
        body["amount"]["value"] = json!("1290.00");
        assert!(Gateway::check_amount(&invoice, &body).is_err());
    }

    #[test]
    fn tbank_token_and_init_payload_match_eacq_spec() {
        let id = Uuid::new_v4();
        let invoice = json!({"id": id, "amount": 1990});
        let body =
            Gateway::tbank_init_body(&invoice, "https://takt.example", "TERM1", "SECRET").unwrap();
        assert_eq!(body["Amount"], 199000);
        assert_eq!(body["OrderId"], id.to_string());
        assert_eq!(body["TerminalKey"], "TERM1");
        let token = body["Token"].as_str().unwrap();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn cloudpayments_order_payload_uses_rub_and_invoice_id() {
        let id = Uuid::new_v4();
        let invoice = json!({"id": id, "amount": 290});
        let body = Gateway::cloudpayments_order_body(&invoice, "https://takt.example").unwrap();
        assert_eq!(body["Amount"], 290);
        assert_eq!(body["Currency"], "RUB");
        assert_eq!(body["InvoiceId"], id.to_string());
    }
}

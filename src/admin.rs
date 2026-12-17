//! Privileged CMS commands with granular custom RBAC roles and audit trail.
use super::*;
use billing::promo;

const VALID_PERMS: &[&str] = &[
    "moderate",
    "complaints",
    "reviews",
    "users",
    "categories",
    "catalog",
    "companies",
    "plans",
    "services",
    "promos",
    "finance",
    "pages",
    "ads",
    "settings",
    "roles",
    "audit",
];

async fn dashboard(app: &App, user: &User) -> Result<Data> {
    let db = &app.db;
    let mut result = json!({});
    let mut sections: Vec<(&str, &str, &str)> = vec![
        (
            "pending",
            "moderate",
            "SELECT to_jsonb(item)-'search' FROM listings item WHERE status='pending' ORDER BY updated LIMIT 120",
        ),
        (
            "complaints",
            "complaints",
            "SELECT to_jsonb(c)||jsonb_build_object('content',m.body) FROM complaints c LEFT JOIN messages m ON m.id=c.message WHERE NOT resolved ORDER BY c.id LIMIT 100",
        ),
        (
            "reviews",
            "reviews",
            "SELECT to_jsonb(review) FROM reviews review WHERE NOT approved LIMIT 100",
        ),
        (
            "promos",
            "promos",
            "SELECT to_jsonb(campaign.*) || jsonb_build_object(
                'reserved',count(pay.id) FILTER (WHERE pay.state='pending'),
                'used',count(pay.id) FILTER (WHERE pay.state IN ('paid','refunded')),
                'expired',campaign.expires_at<=now(),'scheduled',campaign.starts_at>now())
             FROM promos campaign LEFT JOIN payments pay ON pay.promo=campaign.code
             GROUP BY campaign.code ORDER BY campaign.created_at DESC",
        ),
        (
            "users",
            "users",
            "SELECT jsonb_build_object('id',id,'name',name,'role',role,'custom_role',custom_role,'phone',phone,'email',email,'blocked',blocked_until>now()) FROM accounts WHERE NOT deleted ORDER BY id DESC LIMIT 200",
        ),
        (
            "roles",
            "roles",
            "SELECT to_jsonb(r) FROM custom_roles r ORDER BY created_at, code",
        ),
        (
            "suggestions",
            "catalog",
            "SELECT to_jsonb(model.*) FROM models model WHERE NOT approved LIMIT 100",
        ),
        (
            "companies",
            "companies",
            "SELECT to_jsonb(firm) FROM companies firm ORDER BY id DESC LIMIT 200",
        ),
        (
            "payments",
            "finance",
            "SELECT to_jsonb(pay) FROM payments pay ORDER BY at DESC LIMIT 100",
        ),
        (
            "expenses",
            "finance",
            "SELECT to_jsonb(exp) FROM expenses exp ORDER BY incurred_at DESC, id DESC LIMIT 100",
        ),
        (
            "receivables",
            "finance",
            "SELECT to_jsonb(r)||jsonb_build_object('company_name',c.name) FROM receivables r JOIN companies c ON c.id=r.company ORDER BY r.status, r.due_at LIMIT 100",
        ),
        (
            "jobs",
            "settings",
            "SELECT to_jsonb(j)-'payload' FROM background_jobs j ORDER BY id DESC LIMIT 50",
        ),
        (
            "audit",
            "audit",
            "SELECT to_jsonb(event) FROM audit event ORDER BY id DESC LIMIT 100",
        ),
        (
            "categories",
            "categories",
            "SELECT to_jsonb(cat) || jsonb_build_object('path',tree.path,'titles',tree.titles,'effective',to_jsonb(tree))
             FROM categories cat LEFT JOIN category_paths tree USING(slug) ORDER BY tree.positions,cat.slug",
        ),
        ("ads", "ads", "SELECT to_jsonb(ad) FROM ads ad ORDER BY id"),
        (
            "pages",
            "pages",
            "SELECT to_jsonb(page) FROM pages page ORDER BY slug",
        ),
    ];
    let mut has_any = false;
    for (key, perm, sql) in sections.drain(..) {
        if user.has_perm(perm) {
            has_any = true;
            let mut rows: Vec<Data> = scalar(sql).fetch_all(db).await?;
            if key == "categories" {
                for row in &mut rows {
                    let effective = row.as_object_mut().unwrap().remove("effective").unwrap();
                    row["controls"] = json!(forms::controls(&effective));
                    row["inherited"] = effective["form_settings"].clone();
                    row["rules"] = effective["field_rules"].clone();
                }
            }
            result[key] = json!(rows);
        }
    }
    if user.has_perm("catalog") {
        has_any = true;
        result["catalog_counts"] = catalog::kind_counts(db).await?;
    }
    if user.has_perm("finance") {
        has_any = true;
        result["finance"] = scalar::<_, Data>(
            "WITH p AS (
                SELECT
                    coalesce(sum(amount) FILTER(WHERE state='paid' AND issue=''),0) AS revenue,
                    coalesce(sum(amount) FILTER(WHERE state='paid' AND issue<>''),0) AS held,
                    coalesce(sum(amount) FILTER(WHERE state='refunded'),0) AS refunds,
                    coalesce(sum(amount) FILTER(WHERE state='paid' AND issue='' AND company IS NOT NULL),0) AS subscriptions,
                    coalesce(sum(amount) FILTER(WHERE state='paid' AND issue='' AND company IS NULL),0) AS services,
                    count(*) FILTER(WHERE state='pending') AS pending,
                    count(*) FILTER(WHERE state='paid' AND issue='' AND product='renew') AS renewals
                FROM payments
            ), e AS (
                SELECT coalesce(sum(amount),0) AS expenses FROM expenses
            ), r AS (
                SELECT coalesce(sum(greatest(amount - paid_amount, 0)) FILTER(WHERE status IN ('open','partial','overdue')),0) AS receivables_open FROM receivables
            ), o AS (
                SELECT coalesce(sum(commission_amount) FILTER(WHERE status='done'),0) AS order_commissions FROM orders
            )
            SELECT jsonb_build_object(
                'revenue',p.revenue,'held',p.held,'refunds',p.refunds,
                'subscriptions',p.subscriptions,'services',p.services,
                'pending',p.pending,'renewals',p.renewals,
                'expenses',e.expenses,'receivables_open',r.receivables_open,
                'order_commissions',o.order_commissions,
                'net_profit',p.revenue + o.order_commissions - p.refunds - e.expenses
            ) FROM p, e, r, o",
        )
        .fetch_one(db)
        .await?;
    }
    if user.has_perm("plans") {
        has_any = true;
        let plans: Vec<Data> = scalar("SELECT to_jsonb(p) FROM plans p ORDER BY monthly")
            .fetch_all(db)
            .await?;
        result["plans"] = json!(plans);
    }
    if user.has_perm("services") {
        has_any = true;
        let services: Vec<Data> = scalar("SELECT to_jsonb(s) FROM services s ORDER BY price")
            .fetch_all(db)
            .await?;
        result["services"] = json!(services);
    }
    if user.has_perm("settings") {
        has_any = true;
        let settings: Option<Data> = scalar("SELECT jsonb_object_agg(key,value) FROM settings")
            .fetch_one(db)
            .await?;
        result["settings"] = settings.unwrap_or_else(|| json!({}));
        let geo_provider = if app.demo {
            "demo".into()
        } else {
            env::var("GEO_PROVIDER").unwrap_or_else(|_| "disabled".into())
        };
        let infra_stat = infra::status(app).await;
        result["integrations"] = json!({
            "demo": app.demo,
            "payment": billing::provider_status(app.demo),
            "sms": auth::sms_status(app.demo),
            "oauth": oauth::provider_status(app.demo),
            "geo": {
                "active": geo_provider,
                "configured": env::var("GEO_KEY").is_ok_and(|v| !v.trim().is_empty())
            },
            "redis": infra_stat["redis"],
            "search": infra_stat["search"],
            "email": infra_stat["email"],
            "push": infra_stat["push"],
        });
    }
    if !has_any {
        return Err(denied());
    }
    if user.has_perm("users") || user.has_perm("roles") {
        let all_roles: Vec<Data> =
            scalar("SELECT to_jsonb(r) FROM custom_roles r ORDER BY created_at, code")
                .fetch_all(db)
                .await?;
        result["all_roles"] = json!(all_roles);
        result["valid_perms"] = json!(VALID_PERMS);
    }
    Ok(result)
}

fn slug(data: &Data) -> Result<&str> {
    let slug = data.required("slug", 48)?;
    if !slug
        .bytes()
        .all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == b'-')
    {
        return Err(bad("Код: латинские строчные буквы, цифры и дефис"));
    }
    Ok(slug)
}

fn role_code(raw: &str) -> Result<&str> {
    let code = raw.trim();
    if code.is_empty()
        || code.len() > 40
        || !code
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return Err(bad("Код роли: латиница, цифры, дефис или _"));
    }
    Ok(code)
}

fn optional_timestamp(data: &Data, key: &str) -> Result<Option<String>> {
    let val = data.text(key);
    if val.is_empty() {
        return Ok(None);
    }
    if val.len() > 64 {
        return Err(bad("Неверный формат даты"));
    }
    Ok(Some(val.into()))
}

fn required_perm_for_action(action: &str) -> Option<&'static str> {
    match action {
        "resolve" => Some("complaints"),
        "rate" => Some("reviews"),
        "access" => Some("users"),
        "role" | "role_delete" => Some("roles"),
        "company_status" => Some("companies"),
        "category" | "categories_export" | "categories_import" => Some("categories"),
        "page" => Some("pages"),
        "plan" => Some("plans"),
        "service" => Some("services"),
        "ad" => Some("ads"),
        "promo" | "promo_disable" | "promo_history" => Some("promos"),
        "expense" | "finance_export" | "receivable" | "auto_renew_tick" => Some("finance"),
        "settings" | "search_reindex" => Some("settings"),
        _ => None,
    }
}

/// Restrict administrative mutations to explicit operations and audit successful changes.
pub(super) async fn command(app: &App, user: &User, action: &str, data: &Data) -> Result<Data> {
    if action == "dashboard" {
        return dashboard(app, user).await;
    }
    let perm = required_perm_for_action(action).ok_or_else(absent)?;
    user.can(perm)?;

    if action == "search_reindex" {
        let count = app.search.reindex_all(&app.http, &app.db).await?;
        let mut tx = app.db.begin().await?;
        log(&mut tx, user.id, "search_reindex", count).await?;
        tx.commit().await?;
        return Ok(json!({"ok": true, "engine": app.search.code(), "indexed": count}));
    }
    if action == "promo_history" {
        let items: Vec<Data> = scalar(
            "SELECT to_jsonb(pay)-'url'-'external' FROM payments pay
              WHERE promo=$1 ORDER BY at DESC LIMIT 100",
        )
        .bind(promo::normalize(data.text("code"))?)
        .fetch_all(&app.db)
        .await?;
        return Ok(json!(items));
    }
    if action == "categories_export" {
        let rows: Vec<Data> =
            scalar("SELECT to_jsonb(cat) FROM categories cat ORDER BY position, slug")
                .fetch_all(&app.db)
                .await?;
        let content = serde_json::to_string_pretty(&rows).map_err(|_| bad("Ошибка JSON"))?;
        return Ok(json!({
            "filename": "takt-categories.json",
            "mime": "application/json;charset=utf-8",
            "content": content,
            "count": rows.len(),
        }));
    }
    if matches!(action, "category" | "categories_import") {
        let import = action == "categories_import";
        let items: Vec<Data> = if import {
            serde_json::from_str(data.text("payload"))
                .map_err(|_| bad("Ожидается JSON-массив категорий"))?
        } else {
            vec![data.clone()]
        };
        if items.is_empty() || items.len() > 200 {
            return Err(bad("Нужно от 1 до 200 категорий"));
        }
        let mut tx = app.db.begin().await?;
        query("LOCK TABLE categories IN SHARE ROW EXCLUSIVE MODE")
            .execute(&mut *tx)
            .await?;
        query("SET CONSTRAINTS categories_parent_slug_fkey DEFERRED")
            .execute(&mut *tx)
            .await?;
        let roots: Data =
            scalar("SELECT coalesce(jsonb_object_agg(slug,root_slug),'{}') FROM category_paths")
                .fetch_one(&mut *tx)
                .await?;
        let mut seen = std::collections::HashSet::new();
        for item in &items {
            let fields = item["fields"]
                .as_object()
                .ok_or_else(|| bad("Нужен JSON-объект полей"))?;
            if fields.len() > 50
                || fields.iter().any(|(name, field)| {
                    name.trim().is_empty()
                        || name.len() > 100
                        || !(field == "number"
                            || field == "text"
                            || field
                                .as_array()
                                .is_some_and(|options| options.iter().all(Data::is_string)))
                })
            {
                return Err(bad("Тип поля: text, number или массив вариантов"));
            }
            let item_slug = slug(item)?;
            if !seen.insert(item_slug) {
                return Err(bad(&format!("Код категории повторяется: {item_slug}")));
            }
            if !item["parent_slug"].is_null() && !item["parent_slug"].is_string() {
                return Err(bad("Укажите код родительской категории"));
            }
            let parent_slug = match item.text("parent_slug") {
                "" => None,
                p if p == item_slug => {
                    return Err(bad("Категория не может быть родителем сама себе"));
                }
                _ if matches!(item_slug, "parts" | "tires") => {
                    return Err(bad(
                        "Запчасти и шины должны оставаться корневыми категориями",
                    ));
                }
                p => Some(p.to_owned()),
            };
            let field_rules = match &item["field_rules"] {
                Data::Null => json!({}),
                Data::String(raw) if raw.trim().is_empty() => json!({}),
                Data::String(raw) => {
                    serde_json::from_str(raw).map_err(|_| bad("Неверный JSON в field_rules"))?
                }
                rules => rules.clone(),
            };
            if !field_rules.is_object() {
                return Err(bad("field_rules должен быть JSON-объектом"));
            }
            let settings = item.get("form_settings");
            if settings.is_some_and(|value| !value.is_object()) {
                return Err(bad("Проверьте настройки формы"));
            }
            query(
                "INSERT INTO categories(slug,title,fields,active_limit,period_limit,vehicle,enabled,parent_slug,field_rules,form_settings)
                 VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,coalesce($10,'{}'::jsonb))
                 ON CONFLICT(slug) DO UPDATE SET title=$2,fields=$3,active_limit=$4,period_limit=$5,vehicle=$6,enabled=$7,parent_slug=$8,field_rules=$9,form_settings=coalesce($10,categories.form_settings)",
            )
            .bind(item_slug)
            .bind(item.required("title", 70)?)
            .bind(&item["fields"])
            .bind(item.int("active_limit")?)
            .bind(item.int("period_limit")?)
            .bind(item.flag("vehicle"))
            .bind(item.flag("enabled") || (import && item.get("enabled").is_none()))
            .bind(parent_slug)
            .bind(field_rules)
            .bind(settings)
            .execute(&mut *tx)
            .await?;
        }
        if let Some(parent) = scalar::<_,String>("SELECT parent_slug FROM categories child WHERE parent_slug IS NOT NULL AND NOT EXISTS (SELECT FROM categories WHERE slug=child.parent_slug) LIMIT 1")
            .fetch_optional(&mut *tx).await? {
            return Err(bad(&format!("Не найдена родительская категория: {parent}")));
        }
        if let Some(code) = scalar::<_, String>(
            "SELECT slug FROM categories EXCEPT SELECT slug FROM category_paths LIMIT 1",
        )
        .fetch_optional(&mut *tx)
        .await?
        {
            return Err(bad(&format!(
                "Цикл в дереве категорий. Проверьте путь к {code}"
            )));
        }
        if let Some(code) = scalar::<_, String>(
            "SELECT slug FROM category_paths WHERE $1::jsonb->>slug <> root_slug
             AND (root_slug IN ('parts','tires') OR $1::jsonb->>slug IN ('parts','tires'))
             AND EXISTS (SELECT FROM listings WHERE category=slug) LIMIT 1",
        )
        .bind(roots)
        .fetch_optional(&mut *tx)
        .await?
        {
            return Err(bad(&format!(
                "Сначала перенесите объявления из категории {code}: изменится тип товара"
            )));
        }
        let categories: Vec<Data> =
            scalar("SELECT to_jsonb(cat) FROM category_paths cat WHERE path && $1::text[]")
                .bind(seen.into_iter().collect::<Vec<_>>())
                .fetch_all(&mut *tx)
                .await?;
        for info in categories {
            forms::validate(&info)?;
        }
        if !import {
            log(&mut tx, user.id, action, slug(data)?).await?;
            tx.commit().await?;
            return Ok(json!({"ok": true}));
        }
        log(&mut tx, user.id, action, items.len()).await?;
        tx.commit().await?;
        return Ok(json!({"ok": true, "count": items.len()}));
    }
    if action == "finance_export" {
        let rows: Vec<Data> = scalar(
            "SELECT jsonb_build_object(
                'kind','payment','id',id::text,'at',at,'product',product,
                'amount',amount,'state',state,'provider',provider,'promo',coalesce(promo,''),'issue',issue
             ) FROM payments
             UNION ALL
             SELECT jsonb_build_object(
                'kind','expense','id',id::text,'at',incurred_at,'product',category,
                'amount',-amount,'state','recorded','provider',title,'promo','','issue',''
             ) FROM expenses
             ORDER BY 1 LIMIT 2000",
        )
        .fetch_all(&app.db)
        .await?;
        let mut out = csv::Writer::from_writer(Vec::new());
        out.write_record([
            "kind", "id", "at", "product", "amount", "state", "provider", "promo", "issue",
        ])
        .map_err(|_| bad("Ошибка CSV"))?;
        for row in rows {
            out.write_record([
                row.text("kind"),
                row.text("id"),
                row.text("at"),
                row.text("product"),
                &row["amount"].to_string(),
                row.text("state"),
                row.text("provider"),
                row.text("promo"),
                row.text("issue"),
            ])
            .map_err(|_| bad("Ошибка CSV"))?;
        }
        let csv_text = String::from_utf8(out.into_inner().map_err(|_| bad("Ошибка CSV"))?)
            .map_err(|_| bad("Ошибка CSV"))?;
        return Ok(json!({"csv": csv_text}));
    }
    let mut tx = app.db.begin().await?;
    if action == "role" {
        let code = role_code(data.text("code"))?;
        let title = data.required("title", 64)?;
        let perms_arr = data["permissions"]
            .as_array()
            .ok_or_else(|| bad("Укажите список прав"))?;
        let mut perms: Vec<String> = Vec::new();
        for p in perms_arr {
            let name = p.as_str().ok_or_else(|| bad("Неверное право"))?;
            if !VALID_PERMS.contains(&name) {
                return Err(bad(&format!("Неизвестное право: {name}")));
            }
            if !perms.iter().any(|x| x == name) {
                perms.push(name.to_owned());
            }
        }
        query(
            "INSERT INTO custom_roles(code,title,permissions) VALUES($1,$2,$3)
             ON CONFLICT(code) DO UPDATE SET title=$2,permissions=$3",
        )
        .bind(code)
        .bind(title)
        .bind(json!(perms))
        .execute(&mut *tx)
        .await?;
        log(&mut tx, user.id, "role", code).await?;
        tx.commit().await?;
        return Ok(json!({"ok": true, "code": code}));
    }
    if action == "role_delete" {
        let code = role_code(data.text("code"))?;
        let removed = query("DELETE FROM custom_roles WHERE code=$1")
            .bind(code)
            .execute(&mut *tx)
            .await?;
        if removed.rows_affected() == 0 {
            return Err(absent());
        }
        log(&mut tx, user.id, "role_delete", code).await?;
        tx.commit().await?;
        return Ok(json!({"ok": true}));
    }
    if action == "auto_renew_tick" {
        let report = billing::process_auto_renewals(app).await?;
        let mut tx = app.db.begin().await?;
        log(
            &mut tx,
            user.id,
            "auto_renew_tick",
            report["renewed"].to_string(),
        )
        .await?;
        tx.commit().await?;
        return Ok(report);
    }
    if action == "receivable" {
        if data.flag("delete") {
            let id = data.int("id")?;
            let removed = query("DELETE FROM receivables WHERE id=$1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            if removed.rows_affected() == 0 {
                return Err(absent());
            }
            log(&mut tx, user.id, "receivable_delete", id).await?;
            tx.commit().await?;
            return Ok(json!({"ok": true}));
        }
        if let Some(id) = data.number("id") {
            let pay_amount = data.int("pay_amount")?;
            if pay_amount <= 0 {
                return Err(bad("Сумма оплаты должна быть больше нуля"));
            }
            let updated: Data = scalar(
                "UPDATE receivables r
                 SET paid_amount = least(amount, paid_amount + $2),
                     status = CASE WHEN paid_amount + $2 >= amount THEN 'paid' ELSE 'partial' END
                 WHERE id=$1 RETURNING to_jsonb(r)",
            )
            .bind(id)
            .bind(pay_amount)
            .fetch_one(&mut *tx)
            .await?;
            log(
                &mut tx,
                user.id,
                "receivable_pay",
                format!("{id}:{pay_amount}"),
            )
            .await?;
            tx.commit().await?;
            return Ok(updated);
        }
        let company = data.int("company")?;
        let amount = data.int("amount")?;
        if amount <= 0 {
            return Err(bad("Сумма задолженности должна быть больше нуля"));
        }
        let due_at = optional_timestamp(data, "due_at")?;
        let note = data.text("note");
        if note.chars().count() > 300 {
            return Err(bad("Комментарий до 300 знаков"));
        }
        let id: i32 = scalar(
            "INSERT INTO receivables(company,amount,due_at,note,actor)
             VALUES($1,$2,coalesce($3::timestamptz, now() + interval '14 days'),$4,$5) RETURNING id",
        )
        .bind(company)
        .bind(amount)
        .bind(due_at)
        .bind(note)
        .bind(user.id)
        .fetch_one(&mut *tx)
        .await?;
        log(&mut tx, user.id, "receivable", format!("{id}:{amount}")).await?;
        tx.commit().await?;
        return Ok(json!({"ok": true, "id": id}));
    }
    if action == "settings" {
        let site_name = data.required("site_name", 60)?;
        let metrika = data.text("yandex_metrika_id");
        if !metrika.is_empty()
            && (metrika.len() > 16 || !metrika.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(bad("ID Яндекс Метрики должен содержать только цифры"));
        }
        let support_email = data.text("support_email");
        let support_phone = data.text("support_phone");
        let map_tile_url = data.text("map_tile_url");
        let map_attribution = data.text("map_attribution");
        if support_email.len() > 120
            || support_phone.len() > 40
            || map_tile_url.len() > 500
            || map_attribution.len() > 200
        {
            return Err(bad("Проверьте длину настроек"));
        }
        if !map_tile_url.is_empty() && !map_tile_url.starts_with("https://") {
            return Err(bad("URL тайлов карты должен начинаться с https://"));
        }
        let commission_pct = data.text("order_commission_pct");
        if !commission_pct.is_empty()
            && !commission_pct
                .parse::<i32>()
                .is_ok_and(|v| (0..=30).contains(&v))
        {
            return Err(bad("Комиссия заказов должна быть числом от 0 до 30%"));
        }
        let mut pairs = vec![
            ("site_name", site_name),
            ("yandex_metrika_id", metrika),
            ("support_email", support_email),
            ("support_phone", support_phone),
            ("map_tile_url", map_tile_url),
            ("map_attribution", map_attribution),
        ];
        if !commission_pct.is_empty() {
            pairs.push(("order_commission_pct", commission_pct));
        }
        for (k, v) in pairs {
            query("INSERT INTO settings(key,value,updated) VALUES($1,$2,now()) ON CONFLICT(key) DO UPDATE SET value=$2,updated=now()")
                .bind(k)
                .bind(v)
                .execute(&mut *tx)
                .await?;
        }
        log(&mut tx, user.id, "settings", site_name).await?;
        tx.commit().await?;
        return Ok(json!({"ok": true}));
    }
    if action == "expense" {
        if data.flag("delete") {
            let id = data.int("id")?;
            let removed = query("DELETE FROM expenses WHERE id=$1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            if removed.rows_affected() == 0 {
                return Err(absent());
            }
            log(&mut tx, user.id, "expense_delete", id).await?;
            tx.commit().await?;
            return Ok(json!({"ok": true}));
        }
        let cat = data.required("category", 32)?;
        if !matches!(cat, "sms" | "payment_fee" | "maps" | "hosting" | "other") {
            return Err(bad(
                "Категория расхода: sms, payment_fee, maps, hosting, other",
            ));
        }
        let title = data.required("title", 140)?;
        let amount = data.int("amount")?;
        if amount <= 0 {
            return Err(bad("Сумма расхода должна быть больше нуля"));
        }
        let id: i32 = scalar(
            "INSERT INTO expenses(category,title,amount,actor) VALUES($1,$2,$3,$4) RETURNING id",
        )
        .bind(cat)
        .bind(title)
        .bind(amount)
        .bind(user.id)
        .fetch_one(&mut *tx)
        .await?;
        log(&mut tx, user.id, "expense", format!("{id}:{amount}")).await?;
        tx.commit().await?;
        return Ok(json!({"ok": true, "id": id}));
    }
    if matches!(action, "promo" | "promo_disable") {
        let code = promo::normalize(data.text("code"))?;
        if action == "promo" {
            promo::issue(&mut tx, &code, data).await?;
        } else {
            let changed =
                query("UPDATE promos SET disabled_at=now() WHERE code=$1 AND disabled_at IS NULL")
                    .bind(&code)
                    .execute(&mut *tx)
                    .await?;
            if changed.rows_affected() == 0 {
                query("SELECT code FROM promos WHERE code=$1")
                    .bind(&code)
                    .fetch_one(&mut *tx)
                    .await?;
                return Ok(json!({"ok":true,"code":code}));
            }
        }
        log(&mut tx, user.id, action, &code).await?;
        tx.commit().await?;
        return Ok(json!({"ok":true,"code":code}));
    }
    let affected=match action{
  "resolve"=>query("UPDATE complaints SET resolved=true WHERE id=$1").bind(data.int("id")?),
  "rate"=>query(if data.flag("approve"){"UPDATE reviews SET approved=true WHERE company=$1 AND uid=$2"}else{"DELETE FROM reviews WHERE company=$1 AND uid=$2"}).bind(data.int("company")?).bind(data.int("uid")?),
  "access"=>{
   let id=data.int("id")?;if id==user.id{return Err(bad("Нельзя менять собственные права"))}
   let days=if data["days"].is_null() || data["days"]=="" {None} else {
       let days=data.int("days")?;
       if !(-1..=36500).contains(&days){return Err(bad("Укажите от 1 до 36500 дней, 0 для снятия или -1 для бессрочной блокировки"))}
       Some(days)
   };
   let custom_role: Option<String> = if data.text("custom_role").is_empty() {
       None
   } else {
       Some(role_code(data.text("custom_role"))?.to_owned())
   };
   query("DELETE FROM sessions WHERE uid=$1").bind(id).execute(&mut *tx).await?;
   query("UPDATE accounts SET role=$2,custom_role=CASE WHEN $4::boolean THEN $5 ELSE custom_role END,blocked_until=CASE
          WHEN $3::int IS NULL THEN blocked_until WHEN $3=-1 THEN 'infinity'::timestamptz
          WHEN $3=0 THEN NULL ELSE now()+make_interval(days=>$3) END WHERE id=$1")
       .bind(id)
       .bind(data.required("role",20)?)
       .bind(days)
       .bind(!data["custom_role"].is_null())
       .bind(custom_role)
  }
  "company_status"=>query("UPDATE companies SET enabled=$2 WHERE id=$1").bind(data.int("id")?).bind(data.flag("enabled")),
  "page"=>query("INSERT INTO pages VALUES($1,$2,$3,$4,$5) ON CONFLICT(slug) DO UPDATE SET title=$2,body=$3,menu=$4,indexed=$5").bind(slug(data)?).bind(data.required("title",150)?).bind(data.required("body",50000)?).bind(data.flag("menu")).bind(data.flag("indexed")),
  "plan"=>query("UPDATE plans SET title=$2,monthly=$3,capacity=$4,seats=$5,branches=$6,feed=$7,analytics=$8 WHERE code=$1").bind(data.text("code")).bind(data.required("title",60)?).bind(data.int("monthly")?).bind(data.int("capacity")?).bind(data.int("seats")?).bind(data.int("branches")?).bind(data.flag("feed")).bind(data.flag("analytics")),
  "service"=>query("UPDATE services SET title=$2,price=$3 WHERE code=$1").bind(data.text("code")).bind(data.required("title",100)?).bind(data.int("price")?),
  "ad"=>{
   if !data.text("url").starts_with("https://"){return Err(bad("Укажите HTTPS-ссылку"))}
   let placement = match data.text("placement") {
       "" => "feed",
       v @ ("home_banner" | "feed" | "sidebar") => v,
       _ => return Err(bad("Слот рекламы: home_banner, feed или sidebar")),
   };
   let starts_at = optional_timestamp(data, "starts_at")?;
   let expires_at = optional_timestamp(data, "expires_at")?;
   let mut change=query(if data.number("id").is_some(){"UPDATE ads SET title=$1,sponsor=$2,erid=$3,url=$4,active=$5,placement=$6,starts_at=$7::timestamptz,expires_at=$8::timestamptz WHERE id=$9"}else{"INSERT INTO ads(title,sponsor,erid,url,active,placement,starts_at,expires_at) VALUES($1,$2,$3,$4,$5,$6,$7::timestamptz,$8::timestamptz)"}).bind(data.required("title",120)?).bind(data.required("sponsor",120)?).bind(data.required("erid",120)?).bind(data.required("url",800)?).bind(data.flag("active")).bind(placement).bind(starts_at).bind(expires_at);
   if let Some(id)=data.number("id"){change=change.bind(id)}change
  }
  _=>return Err(absent())
 }.execute(&mut *tx).await?;
    if affected.rows_affected() == 0 {
        return Err(absent());
    }
    let subject = data.number("id").map_or_else(
        || format!("{}{}", data.text("slug"), data.text("code")),
        |id| id.to_string(),
    );
    log(&mut tx, user.id, action, subject).await?;
    tx.commit().await?;
    Ok(json!({"ok":true}))
}

//! Public HTML, account bootstrap, crawler endpoints and shared browser headers.
use super::*;
use axum::{extract::OriginalUri, response::Html};
use minijinja::{Environment, context};

#[path = "landing.rs"]
mod landing;

/// Load HTML templates with automatic escaping.
pub(super) fn templates() -> Environment<'static> {
    let mut templates = Environment::new();
    templates.add_filter("price", |value: i64| {
        value
            .to_string()
            .chars()
            .rev()
            .enumerate()
            .fold(String::new(), |mut text, (index, digit)| {
                if index != 0 && index % 3 == 0 {
                    text.push(' ')
                }
                text.push(digit);
                text
            })
            .chars()
            .rev()
            .collect::<String>()
    });
    templates
        .add_template("site.html", include_str!("../templates/site.html"))
        .expect("site template");
    templates
}
/// Add common privacy and script boundaries to browser responses.
pub(super) async fn secure(mut response: Response) -> Response {
    for (key, value) in [
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "same-origin"),
        (
            "content-security-policy",
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' https: blob: data:; frame-ancestors 'none'; object-src 'none'; base-uri 'none'; form-action 'self'",
        ),
        ("cache-control", "private, no-store"),
    ] {
        response
            .headers_mut()
            .entry(key)
            .or_insert(value.parse().unwrap());
    }
    response
}
/// Supply public dictionaries and the current member's own UI context.
pub(super) async fn bootstrap(app: &App, user: Option<&User>) -> Result<Data> {
    let mut data = json!({"demo":app.demo,"user":null});
    data["push_key"] = json!(notifications::public_key());
    for (name, sql) in [
        (
            "categories",
            "SELECT to_jsonb(cat)-'positions' FROM category_paths cat WHERE enabled ORDER BY positions",
        ),
        (
            "plans",
            "SELECT to_jsonb(plan) FROM plans plan ORDER BY monthly",
        ),
        (
            "services",
            "SELECT to_jsonb(service) FROM services service ORDER BY price",
        ),
        (
            "ads",
            "WITH shown AS (
                UPDATE ads SET impressions=impressions+1
                WHERE id IN (
                    SELECT id FROM ads
                    WHERE active AND (starts_at IS NULL OR starts_at<=now()) AND (expires_at IS NULL OR expires_at>now())
                    ORDER BY id LIMIT 3
                )
                RETURNING *
            ) SELECT to_jsonb(shown) FROM shown ORDER BY id",
        ),
    ] {
        let items: Vec<Data> = scalar(sql).fetch_all(&app.db).await?;
        data[name] = json!(items);
    }
    data["model_count"] = json!(
        scalar::<_, i64>("SELECT count(*) FROM models WHERE approved")
            .fetch_one(&app.db)
            .await?
    );
    let settings: Option<Data> = scalar("SELECT jsonb_object_agg(key,value) FROM settings")
        .fetch_one(&app.db)
        .await?;
    data["settings"] = settings.unwrap_or_else(|| json!({"site_name":"ТАКТ"}));
    if let Some(user) = user {
        data["user"] = scalar::<_, Data>(
            "SELECT to_jsonb(person)-'blocked_until' FROM accounts person WHERE id=$1",
        )
        .bind(user.id)
        .fetch_one(&app.db)
        .await?;
        for (name, sql) in [
            (
                "firms",
                "SELECT jsonb_build_object('id',id,'name',name,'access',access,'kind',kind) FROM companies JOIN members ON id=company WHERE uid=$1 AND enabled",
            ),
            (
                "alerts",
                "SELECT to_jsonb(alert) FROM alerts alert WHERE uid=$1 ORDER BY id DESC LIMIT 40",
            ),
            (
                "saved",
                "SELECT to_jsonb(mark) FROM saved mark WHERE uid=$1",
            ),
            (
                "searches",
                "SELECT jsonb_build_object('id',id,'filters',filters-ARRAY['term','ceiling','floor','start','end','mileage','vehicle','vehicle_year','center_lat','center_lon','radius_km','alt_make_key','alt_model_key']) FROM searches WHERE uid=$1 ORDER BY id DESC LIMIT 50",
            ),
            ("garage", catalog::GARAGE_MODELS),
        ] {
            let rows: Vec<Data> = scalar(sql).bind(user.id).fetch_all(&app.db).await?;
            data[name] = json!(rows);
        }
    }
    Ok(data)
}
const PAGE_SIZE: i32 = 24;
const MAX_OFFSET: i32 = 100_000;

fn pagination(
    path: &str,
    filters: &Data,
    selection: Option<&landing::Selection>,
    count: i64,
) -> Data {
    let offset = filters.number("offset").unwrap_or(0).clamp(0, MAX_OFFSET);
    let link = |start: i32| {
        let mut params = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in filters.as_object().unwrap() {
            let fixed = selection.is_some_and(|view| view.filters.contains_key(key.as_str()));
            if key != "offset" && !fixed && value != "" {
                params.append_pair(key, value.as_str().unwrap_or_default());
            }
        }
        if start > 0 {
            params.append_pair("offset", &start.to_string());
        }
        let query = params.finish();
        if query.is_empty() {
            path.to_owned()
        } else {
            format!("{path}?{query}")
        }
    };
    let mut pager = json!({});
    if offset >= PAGE_SIZE {
        pager["prev"] = json!(link(offset - PAGE_SIZE));
    }
    if offset + PAGE_SIZE <= MAX_OFFSET && i64::from(offset + PAGE_SIZE) < count {
        pager["next"] = json!(link(offset + PAGE_SIZE));
    }
    pager
}

/// Render indexable offers, sellers, inventory selections and managed pages on the server.
pub(super) async fn page(
    State(app): State<Shared>,
    OriginalUri(uri): OriginalUri,
) -> Result<Html<String>> {
    let path = uri.path();
    let parts: Vec<_> = path.trim_matches('/').split('/').collect();
    let mut filters: Data = Data::Object(
        url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes())
            .map(|(key, value)| (key.into_owned(), json!(value)))
            .collect(),
    );
    let mut title = "Автомобили, техника и запчасти".to_owned();
    let mut description =
        "Поиск и продажа автомобилей, запчастей и техники по всей России.".to_owned();
    let mut indexed = uri.query().is_none() && !app.demo;
    let mut entry = Data::Null;
    let mut results = Data::Null;
    let mut schema = Data::Null;
    let mut selection = None;
    let mut offer_links = Vec::new();
    let mut compatibility = None;
    let mut pager = Data::Null;
    let cats: Vec<Data> = scalar(
        "SELECT to_jsonb(cat)-'positions' FROM category_paths cat WHERE enabled ORDER BY positions",
    )
    .fetch_all(&app.db)
    .await?;
    let menu: Vec<Data> = scalar("SELECT to_jsonb(page)-'body' FROM pages page WHERE menu")
        .fetch_all(&app.db)
        .await?;
    let category = |slug: &str| {
        cats.iter()
            .find(|cat| cat["slug"] == slug)
            .ok_or_else(absent)
    };
    let number = |raw: &str| raw.parse::<i32>().map_err(|_| absent());
    let origin = app.origin.trim_end_matches('/');
    let canonical = format!("{origin}{path}");
    let mode = match parts.as_slice() {
        [""] => {
            let default = cats
                .iter()
                .filter(|cat| cat["parent_slug"].is_null())
                .min_by_key(|cat| cat["slug"] != "cars");
            filters = json!({"category":default.map(|cat|cat.text("slug")).unwrap_or("")});
            results = catalog::search(&app.db, &filters).await?;
            "home"
        }
        ["search"] | ["category", _, ..] => {
            if uri.query().is_some_and(|raw| raw.contains("%00")) {
                return Err(bad("Проверьте параметры поиска"));
            }
            if let ["category", slug, tail @ ..] = parts.as_slice() {
                let view = landing::browse(&app.db, category(slug)?, tail).await?;
                if view.path != path {
                    return Err(absent());
                }
                for (key, value) in &view.filters {
                    filters[*key] = json!(value);
                }
                selection = Some(view);
                if !filters.text("offset").is_empty()
                    && !matches!(filters.number("offset"), Some(start @ 0..=MAX_OFFSET) if start % PAGE_SIZE == 0)
                {
                    return Err(bad("Неверное смещение страницы"));
                }
            } else {
                indexed = false;
            }
            results = catalog::search(&app.db, &filters).await?;
            let count = results["count"].as_i64().unwrap_or_default();
            pager = pagination(path, &filters, selection.as_ref(), count);
            if let Some(view) = &selection {
                let offset = filters.number("offset").unwrap_or(0);
                if offset > 0 && i64::from(offset) >= count {
                    return Err(absent());
                }
                let heading = &view.heading;
                title = format!("{heading} — цены и предложения");
                if offset > 0 {
                    title.push_str(&format!(" — страница {}", offset / PAGE_SIZE + 1));
                }
                description = format!(
                    "{heading}. Найдено объявлений: {count}. Сравните цены, характеристики и предложения продавцов на ТАКТ."
                );
                schema = landing::structured(origin, view, &results, offset);
            }
            "search"
        }
        ["offer", raw] => {
            let id = number(raw)?;
            let (item, city_key) = sqlx::query_as(
                "SELECT to_jsonb(item)-'search', lower(city) FROM public_offers item WHERE id=$1",
            )
            .bind(id)
            .fetch_one(&app.db)
            .await?;
            entry = item;
            let prices: Vec<Data> = scalar(
                "SELECT jsonb_build_object('price',price,'date',recorded_at)
                 FROM public_prices WHERE listing=$1 ORDER BY id DESC LIMIT 20",
            )
            .bind(id)
            .fetch_all(&app.db)
            .await?;
            entry["prices"] = json!(prices);
            let section = category(entry.text("category"))?;
            if matches!(section.text("root_slug"), "parts" | "tires") {
                compatibility =
                    Some(listings::compatibility(&app, &json!({"listing": id}), None).await?);
            }
            offer_links = landing::category_links(section);
            offer_links.extend(landing::offer_links(&entry, city_key));
            query("UPDATE listings SET views=views+1 WHERE id=$1")
                .bind(id)
                .execute(&app.db)
                .await?;
            title = format!(
                "{} — {} ₽, {}",
                entry.text("title"),
                entry["price"],
                entry.text("city")
            );
            description = entry.text("description").chars().take(170).collect();
            schema = json!({"@context":"https://schema.org","@type":"Product","name":entry["title"],"description":description,"offers":{"@type":"Offer","price":entry["price"],"priceCurrency":"RUB","url":canonical}});
            results = catalog::search(&app.db, &json!({"category":entry["category"],"except":id}))
                .await?;
            "offer"
        }
        ["company", raw] => {
            let query = json!({"company":number(raw)?,"id":number(raw)?});
            entry = companies::public(&app, &query).await?;
            title = entry.text("name").into();
            description = entry["profile"].text("about").into();
            results = catalog::search(&app.db, &json!({"company":number(raw)?})).await?;
            "company"
        }
        ["page", slug] => {
            entry = scalar("SELECT to_jsonb(page) FROM pages page WHERE slug=$1")
                .bind(slug)
                .fetch_one(&app.db)
                .await?;
            indexed &= entry.flag("indexed");
            title = entry.text("title").into();
            description = entry.text("body").chars().take(160).collect();
            "page"
        }
        ["catalog"] => {
            title = "Каталог марок и моделей".into();
            "catalog"
        }
        [
            section @ ("account" | "sell" | "login" | "compare" | "favorites" | "messages"
            | "billing" | "office" | "admin" | "orders" | "map"),
        ] => {
            indexed = false;
            section
        }
        _ => return Err(absent()),
    };
    if matches!(mode, "home" | "catalog")
        && let Ok(cars) = category("cars")
    {
        selection = Some(landing::browse(&app.db, cars, &[]).await?);
    }
    let current = category(filters.text("category")).ok();
    let mut panels = Vec::new();
    if matches!(mode, "home" | "search") {
        panels.push(forms::panel(current.unwrap_or(&Data::Null), &filters));
    }
    if mode == "home" {
        for cat in &cats {
            if cat["parent_slug"].is_null() && cat["slug"] != filters["category"] {
                panels.push(forms::panel(cat, &json!({"category":cat["slug"]})));
            }
        }
    }
    let search_links = current.map(landing::category_links).unwrap_or_default();
    let branch_query = {
        let mut branch_query = url::form_urlencoded::Serializer::new(String::new());
        for key in [
            "fits",
            "fits_year",
            "fits_engine",
            "fits_axle",
            "city",
            "sort",
        ] {
            let value = filters.text(key);
            if !value.is_empty() {
                branch_query.append_pair(key, value);
            }
        }
        branch_query.finish()
    };
    let mut slides = Vec::new();
    if mode == "home"
        && let Some(items) = results["items"].as_array()
    {
        slides.extend(
            items
                .iter()
                .filter(|item| !item["demo_photo"].is_null() || !item["media"][0].is_null()),
        );
        if app.demo {
            slides.sort_by_key(|item| match item.number("demo_photo") {
                Some(23) => 0,
                Some(7) => 1,
                Some(11) => 2,
                _ => 3,
            });
        }
        slides.truncate(3);
    }
    let payload = json!({"mode":mode,"filters":filters,"entry":entry,"results":results})
        .to_string()
        .replace('<', "\\u003c");
    let cfg: Data = scalar::<_, Option<Data>>("SELECT jsonb_object_agg(key,value) FROM settings")
        .fetch_one(&app.db)
        .await?
        .unwrap_or_else(|| json!({}));
    let site_name = match cfg.text("site_name") {
        "" => "ТАКТ",
        name => name,
    };
    let metrika = cfg.text("yandex_metrika_id");
    let render = app
        .templates
        .get_template("site.html")
        .unwrap()
        .render(context! {
            mode, entry, results, title, description, indexed, canonical, cats, menu, payload, slides,
            selection, offer_links, pager, site_name, metrika, current, panels, compatibility, filters, search_links, branch_query,
            demo => app.demo, filtered => uri.query().is_some(),
            schema => (!schema.is_null()).then(|| schema.to_string().replace('<', "\\u003c")),
        });
    render.map(Html).map_err(|error| {
        eprintln!("{error:#}");
        bad("Ошибка оформления страницы")
    })
}
/// Keep noncanonical filter permutations and private workspaces out of search engines.
pub(super) async fn robots(State(app): State<Shared>) -> String {
    if app.demo {
        "User-agent: *\nDisallow: /".into()
    } else {
        format!(
            "User-agent: *\nDisallow: /api/\nDisallow: /admin\nDisallow: /account\nDisallow: /search?\nSitemap: {}/sitemap.xml",
            app.origin
        )
    }
}
/// Emit only published canonical resources.
pub(super) async fn sitemap(State(app): State<Shared>) -> Result<Response> {
    let mut paths: Vec<String> = scalar(
        "SELECT '/' UNION ALL SELECT '/catalog'
         UNION ALL SELECT '/category/'||slug FROM category_paths WHERE enabled
         UNION ALL SELECT '/page/'||slug FROM pages WHERE indexed
         UNION ALL SELECT '/company/'||id FROM companies WHERE enabled
         UNION ALL SELECT '/offer/'||id FROM public_offers LIMIT 50000",
    )
    .fetch_all(&app.db)
    .await?;
    let remaining = 50000 - paths.len() as i64;
    if remaining > 0 {
        paths.extend(landing::sitemap(&app.db, remaining).await?);
    }
    let origin = app.origin.trim_end_matches('/');
    let body = paths
        .into_iter()
        .map(|path| {
            let location = format!("{origin}{path}");
            format!(
                "<url><loc>{}</loc></url>",
                quick_xml::escape::escape(&location)
            )
        })
        .collect::<String>();
    Ok((
        [("content-type", "application/xml")],
        format!("<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">{body}</urlset>"),
    )
        .into_response())
}

/// Count a click on an active scheduled ad and redirect to its verified HTTPS destination.
pub(super) async fn ad_click(State(app): State<Shared>, Path(id): Path<i32>) -> Result<Response> {
    let url: Option<String> = scalar(
        "UPDATE ads SET clicks=clicks+1
         WHERE id=$1 AND active AND (starts_at IS NULL OR starts_at<=now()) AND (expires_at IS NULL OR expires_at>now())
         RETURNING url",
    )
    .bind(id)
    .fetch_optional(&app.db)
    .await?;
    let target = url
        .filter(|u| u.starts_with("https://"))
        .ok_or_else(absent)?;
    Ok((StatusCode::FOUND, [("location", target)]).into_response())
}

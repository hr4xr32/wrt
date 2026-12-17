//! Public inventory navigation for site HTML and sitemap. Scope holds search
//! keys, while Selection supplies display names and filters from public offers.
use super::*;
use std::collections::BTreeMap;

const INVENTORY: &str = "
    SELECT offer.category, offer.make, offer.model, offer.city, offer.price,
           keys.make_key, keys.model_key, lower(offer.city) AS city_key
    FROM public_offers offer JOIN listings keys USING (id)
    WHERE keys.status='published'";

#[derive(Clone, Default, sqlx::FromRow)]
struct Scope {
    category: String,
    make: String,
    model: String,
    city: String,
}

impl Scope {
    fn parse(category: &str, mut tail: &[&str]) -> Result<Self> {
        let mut scope = Self {
            category: category.into(),
            ..Self::default()
        };
        if let ["city", raw, rest @ ..] = tail {
            let (city, _) = url::form_urlencoded::parse(raw.as_bytes())
                .next()
                .ok_or_else(absent)?;
            scope.city = city.into_owned();
            tail = rest;
        }
        match tail {
            [] => (),
            ["make", make] | ["make", make, _] => {
                scope.make = make.replace('-', " ");
                if let [_, _, model] = tail {
                    scope.model = model.replace('-', " ");
                }
            }
            _ => return Err(absent()),
        }
        if matches!(scope.city.as_str(), "." | "..") || scope.city.contains('\0') {
            return Err(absent());
        }
        Ok(scope)
    }

    fn path(&self) -> String {
        let mut path = format!("/category/{}", self.category);
        if !self.city.is_empty() {
            path.push_str("/city/");
            let encoded: String =
                url::form_urlencoded::byte_serialize(self.city.as_bytes()).collect();
            path.push_str(&encoded.replace('+', "%20").replace("%7E", "~"));
        }
        if !self.make.is_empty() {
            path.push_str("/make/");
            path.push_str(&self.make.replace(' ', "-"));
            if !self.model.is_empty() {
                path.push('/');
                path.push_str(&self.model.replace(' ', "-"));
            }
        }
        path
    }

    async fn inventory(&self, db: &PgPool) -> Result<Data> {
        let sql = format!(
            "WITH stock AS ({INVENTORY}
                AND offer.category IN (SELECT category_tree($1)) AND ($2='' OR keys.make_key=$2)
                AND ($3='' OR keys.model_key=$3) AND ($4='' OR lower(offer.city)=$4))
             SELECT to_jsonb(summary) FROM (
                SELECT min(make) AS make, min(model) AS model, min(city) AS city,
                       min(price) AS low, max(price) AS high, count(*) AS total,
                (SELECT jsonb_agg(facet) FROM (
                    SELECT make_key AS key, min(make) AS name, count(*) AS total
                    FROM stock WHERE $2='' AND make_key<>'' GROUP BY make_key
                    ORDER BY total DESC, make_key LIMIT 12) facet) AS makes,
                (SELECT jsonb_agg(facet) FROM (
                    SELECT model_key AS key, min(model) AS name, count(*) AS total
                    FROM stock WHERE $2<>'' AND $3='' AND model_key<>'' GROUP BY model_key
                    ORDER BY total DESC, model_key LIMIT 12) facet) AS models,
                (SELECT jsonb_agg(facet) FROM (
                    SELECT city_key AS key, min(city) AS name, count(*) AS total
                    FROM stock WHERE $4='' AND city_key NOT IN ('','.','..') GROUP BY city_key
                    ORDER BY total DESC, city_key LIMIT 12) facet) AS cities
                FROM stock) summary"
        );
        Ok(scalar(&sql)
            .bind(&self.category)
            .bind(&self.make)
            .bind(&self.model)
            .bind(&self.city)
            .fetch_one(db)
            .await?)
    }
}

/// A category or inventory branch and its links, ready for the site template.
#[derive(serde::Serialize)]
pub(super) struct Selection {
    /// Only this spelling identifies the branch.
    pub(super) path: String,
    /// Display title shared by HTML and structured data.
    pub(super) heading: String,
    /// Path constraints that take precedence over query parameters.
    pub(super) filters: BTreeMap<&'static str, String>,
    crumbs: Vec<Data>,
    groups: Vec<Data>,
    country: String,
    low: Data,
    high: Data,
}

pub(super) fn category_links(cat: &Data) -> Vec<Data> {
    cat["path"].as_array().into_iter().flatten().enumerate().map(|(index, code)| {
        json!({"name":cat["titles"][index],"path":format!("/category/{}",code.as_str().unwrap_or_default())})
    }).collect()
}

/// Build navigation for a category or a nonempty branch beneath it.
pub(super) async fn browse(db: &PgPool, cat: &Data, tail: &[&str]) -> Result<Selection> {
    let slug = cat.text("slug");
    let scope = Scope::parse(slug, tail)?;
    let stock = scope.inventory(db).await?;
    if !tail.is_empty() && stock["total"] == 0 {
        return Err(absent());
    }
    let mut filters = BTreeMap::from([("category", slug.to_owned())]);
    let mut heading = cat.text("title").to_owned();
    let mut crumbs = vec![json!({"name":"Главная","path":"/"})];
    let mut parent = Scope {
        category: slug.into(),
        ..Scope::default()
    };
    crumbs.extend(category_links(cat));
    for (key, value) in [
        ("city", &scope.city),
        ("make", &scope.make),
        ("model", &scope.model),
    ] {
        if value.is_empty() {
            continue;
        }
        match key {
            "city" => parent.city.clone_from(value),
            "make" => parent.make.clone_from(value),
            _ => parent.model.clone_from(value),
        }
        filters.insert(key, stock.text(key).to_owned());
        crumbs.push(json!({"name":stock[key],"path":parent.path()}));
        if key != "city" {
            heading.push(' ');
            heading.push_str(stock.text(key));
        }
    }
    if !scope.city.is_empty() {
        heading.push_str(" — ");
        heading.push_str(stock.text("city"));
    }
    let mut groups = Vec::new();
    for (field, title) in [
        ("makes", "Марки"),
        ("models", "Модели"),
        ("cities", "Города"),
    ] {
        let Some(rows) = stock[field].as_array() else {
            continue;
        };
        let mut links = Vec::new();
        for row in rows {
            let mut child = scope.clone();
            let key = row.text("key").to_owned();
            match field {
                "makes" => child.make = key,
                "models" => child.model = key,
                _ => child.city = key,
            }
            links.push(json!({"name":row["name"],"total":row["total"],"path":child.path()}));
        }
        groups.push(json!({"title":title,"links":links}));
    }
    Ok(Selection {
        path: scope.path(),
        heading,
        filters,
        crumbs,
        groups,
        country: Scope {
            city: String::new(),
            ..scope
        }
        .path(),
        low: stock["low"].clone(),
        high: stock["high"].clone(),
    })
}

/// Describe the visible breadcrumbs and ranked offer links, including on later pages.
pub(super) fn structured(origin: &str, selection: &Selection, results: &Data, offset: i32) -> Data {
    let mut crumbs = Vec::new();
    for crumb in &selection.crumbs {
        crumbs.push(json!({
            "@type":"ListItem", "position":crumbs.len()+1, "name":crumb["name"],
            "item":format!("{origin}{}", crumb.text("path"))
        }));
    }
    let mut items = Vec::new();
    for item in results["items"].as_array().unwrap() {
        items.push(json!({
            "@type":"ListItem", "position":offset as usize + items.len()+1,
            "url":format!("{origin}/offer/{}", item["id"]), "name":item["title"]
        }));
    }
    json!({"@context":"https://schema.org", "@graph":[
        {"@type":"BreadcrumbList", "itemListElement":crumbs},
        {"@type":"ItemList", "name":selection.heading, "numberOfItems":results["count"], "itemListElement":items}
    ]})
}

/// Direct links from an offer to its category's national and local selections.
pub(super) fn offer_links(entry: &Data, city_key: String) -> Vec<Data> {
    let mut scope = Scope {
        category: entry.text("category").into(),
        make: catalog::normalize(entry.text("make")),
        ..Scope::default()
    };
    let mut links = Vec::new();
    if !scope.make.is_empty() {
        links.push(json!({"path":scope.path(),"name":entry["make"]}));
        scope.model = catalog::normalize(entry.text("model"));
        if !scope.model.is_empty() {
            links.push(json!({"path":scope.path(),"name":entry["model"]}));
        }
    }
    if !matches!(city_key.as_str(), "" | "." | "..") {
        scope.city = city_key;
        scope.make.clear();
        links.push(json!({"path":scope.path(),"name":entry["city"]}));
    }
    links
}

/// Enumerate real, distinct branches of the same public inventory, never a cross product.
pub(super) async fn sitemap(db: &PgPool, limit: i64) -> Result<Vec<String>> {
    let sql = format!(
        "SELECT category, coalesce(make_key,'') AS make, coalesce(model_key,'') AS model,
                coalesce(city_key,'') AS city FROM ({INVENTORY}) stock
         GROUP BY category, GROUPING SETS ((make_key), (make_key,model_key), (city_key),
                                          (city_key,make_key), (city_key,make_key,model_key))
         HAVING (grouping(make_key)=1 OR make_key<>'')
            AND (grouping(model_key)=1 OR model_key<>'')
            AND (grouping(city_key)=1 OR city_key NOT IN ('','.','..'))
         ORDER BY count(*) DESC, category, make, model, city LIMIT $1"
    );
    let scopes: Vec<Scope> = sqlx::query_as(&sql).bind(limit).fetch_all(db).await?;
    Ok(scopes.iter().map(Scope::path).collect())
}

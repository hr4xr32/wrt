//! Server-side address resolution used by the listing editor, including a local demo adapter.
use super::*;

/// Resolve a city or address into a coordinate pair, without exposing the configured API key.
pub(super) async fn locate(app: &App, data: &Data) -> Result<Data> {
    let address = data.required("address", 250)?;
    if app.demo {
        let city = address.split(',').next().unwrap_or_default().trim();
        return scalar("SELECT jsonb_build_object('lat',round(avg(lat)::numeric,3),'lon',round(avg(lon)::numeric,3)) FROM public_offers WHERE lower(city)=lower($1) AND lat IS NOT NULL AND lon IS NOT NULL HAVING count(*)>0").bind(city).fetch_optional(&app.db).await?.ok_or_else(||bad("Демо: в городе нет примеров точек. Введите координаты вручную."));
    }
    let offline = || bad("Геокодер недоступен. Укажите координаты вручную.");
    let key = env::var("GEO_KEY")
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(offline)?;
    let provider = env::var("GEO_PROVIDER").unwrap_or_default();
    let request = match provider.as_str() {
        "yandex" => app.http.get("https://geocode-maps.yandex.ru/v1").query(&[
            ("apikey", key.as_str()),
            ("geocode", address),
            ("lang", "ru_RU"),
            ("format", "json"),
            ("results", "1"),
        ]),
        "2gis" => app
            .http
            .get("https://catalog.api.2gis.com/3.0/items/geocode")
            .query(&[
                ("key", key.as_str()),
                ("q", address),
                ("fields", "items.point,items.geometry.centroid"),
            ]),
        _ => return Err(offline()),
    };
    let response: Data = request
        .send()
        .await
        .map_err(|_| offline())?
        .error_for_status()
        .map_err(|_| offline())?
        .json()
        .await
        .map_err(|_| offline())?;
    let missing = || bad("Адрес не найден");
    let (lon, lat) = if provider == "yandex" {
        let pair =
            response["response"]["GeoObjectCollection"]["featureMember"][0]["GeoObject"]["Point"]
                .text("pos")
                .split_once(' ')
                .ok_or_else(missing)?;
        (
            pair.0.parse::<f64>().map_err(|_| missing())?,
            pair.1.parse::<f64>().map_err(|_| missing())?,
        )
    } else {
        let point = &response["result"]["items"][0]["point"];
        (
            point["lon"].as_f64().ok_or_else(missing)?,
            point["lat"].as_f64().ok_or_else(missing)?,
        )
    };
    Ok(json!({"lat":lat,"lon":lon}))
}

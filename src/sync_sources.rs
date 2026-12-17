//! Resolve the inventory worker's company-scoped Source IDs to operator URLs or local demo feeds.
use super::*;
use std::{collections::HashSet, net::IpAddr, sync::OnceLock};
use url::Url;

const MAX_BYTES: usize = 1_900_000;
const DEALER: &str = "external,category,title,city,price,stock,make,model,year,km\n\
    demo-auto,cars,Skoda Rapid,Тула,1200000,1,Skoda,Rapid,2019,63000";
const SHOP: &str = "external,category,title,city,price,stock\n\
    demo-part,parts,Фильтр салона,Казань,850,12";
const INVALID: &str = "external,category,title,city,price,stock\n\
    demo-rollback,parts,Фильтр масла,Казань,750,2\n\
    demo-invalid,parts,Свечи,Казань,900,-1";

#[derive(Clone)]
enum Location {
    Demo(&'static str),
    Remote(Url),
}

/// A fixed source; only the ID and parser format may be sent to the browser.
#[derive(Clone)]
pub(super) struct Source {
    /// Opaque ID unique within the company.
    pub(super) id: String,
    /// Format for the shared catalog parser.
    pub(super) format: String,
    location: Location,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    company: i32,
    id: String,
    format: String,
    url: String,
}

fn configured(raw: &str) -> Option<Vec<(i32, Source)>> {
    let entries: Vec<Entry> = serde_json::from_str(raw).ok()?;
    let mut seen = HashSet::new();
    let mut sources = Vec::new();
    for entry in entries {
        let url = Url::parse(&entry.url).ok()?;
        if entry.company <= 0
            || entry.id.is_empty()
            || entry.id.len() > 40
            || !entry
                .id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
            || !seen.insert((entry.company, entry.id.clone()))
            || !matches!(entry.format.as_str(), "csv" | "xml" | "json")
            || url.scheme() != "https"
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || url.domain().is_none_or(|host| {
                !host.contains('.') || host.ends_with('.') || host.ends_with(".localhost")
            })
        {
            return None;
        }
        sources.push((
            entry.company,
            Source {
                id: entry.id,
                format: entry.format,
                location: Location::Remote(url),
            },
        ));
    }
    Some(sources)
}

/// List only the sources selectable by this company's owner, never mixing demo and live modes.
pub(super) fn available(demo: bool, company: i32, kind: &str) -> Vec<Source> {
    if demo {
        let example = if kind == "dealer" {
            ("demo-dealer", DEALER)
        } else {
            ("demo-shop", SHOP)
        };
        return [example, ("demo-error", INVALID)]
            .into_iter()
            .map(|(id, body)| Source {
                id: id.into(),
                format: "csv".into(),
                location: Location::Demo(body),
            })
            .collect();
    }
    static SOURCES: OnceLock<Vec<(i32, Source)>> = OnceLock::new();
    SOURCES
        .get_or_init(|| {
            let raw = env::var("INVENTORY_SYNC_SOURCES").unwrap_or_else(|_| "[]".into());
            configured(&raw).unwrap_or_else(|| {
                eprintln!("Invalid INVENTORY_SYNC_SOURCES; inventory sources disabled");
                vec![]
            })
        })
        .iter()
        .filter(|(owner, _)| *owner == company)
        .map(|(_, source)| source.clone())
        .collect()
}

fn public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => !matches!(
            ip.octets(),
            [0 | 10 | 127 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 0, 0 | 2, _]
                | [192, 88, 99, _]
                | [192, 168, ..]
                | [198, 18..=19, ..]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
        ),
        IpAddr::V6(ip) => {
            let [first, second, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&first)
                && !matches!(
                    (first, second),
                    (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff)
                )
        }
    }
}

async fn download(url: &Url) -> Result<String> {
    let unavailable = || bad("Источник недоступен или вернул неполный ответ");
    let host = url.domain().ok_or_else(unavailable)?;
    let addresses: Vec<_> = tokio::net::lookup_host((host, 443))
        .await
        .map_err(|_| unavailable())?
        .collect();
    if addresses.is_empty() || addresses.iter().any(|addr| !public(addr.ip())) {
        return Err(unavailable());
    }
    let client = reqwest::Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(host, &addresses)
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| unavailable())?;
    let mut response = client
        .get(url.clone())
        .send()
        .await
        .map_err(|_| unavailable())?;
    if response.status() != StatusCode::OK || response.headers().contains_key("content-range") {
        return Err(unavailable());
    }
    let too_large = || bad("Размер фида превышает 1 900 000 байт");
    if response
        .content_length()
        .is_some_and(|size| size > MAX_BYTES as u64)
    {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
        if chunk.len() > MAX_BYTES - bytes.len() {
            return Err(too_large());
        }
        bytes.extend_from_slice(&chunk);
    }
    let body = String::from_utf8(bytes).map_err(|_| bad("Нужен фид в кодировке UTF-8"))?;
    if body.contains('\0') || body.trim().is_empty() {
        return Err(bad("Пустой или повреждённый фид"));
    }
    Ok(body)
}

impl Source {
    /// Fetch the complete bounded payload without exposing the remote address in errors.
    pub(super) async fn load(&self) -> Result<String> {
        match &self.location {
            Location::Demo(body) => Ok((*body).into()),
            Location::Remote(url) => tokio::time::timeout(Duration::from_secs(20), download(url))
                .await
                .map_err(|_| bad("Истекло время ожидания фида"))?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operator_list_is_strict() {
        let entry =
            r#"{"company":1,"id":"main","format":"json","url":"https://stock.example.org/feed"}"#;
        assert!(configured(&format!("[{entry}]")).is_some());
        assert!(configured(&format!("[{entry},{entry}]")).is_none());
        for invalid in [
            "http://stock.example.org",
            "https://127.0.0.1",
            "https://example.org:444",
            "https://a@example.org",
            "https://example.org/#bad",
        ] {
            assert!(
                configured(&format!("[{entry}]").replace("https://stock.example.org", invalid))
                    .is_none()
            );
        }
    }

    #[test]
    fn addresses_are_public_unicast_only() {
        for address in [
            "127.0.0.1",
            "10.1.1.1",
            "100.64.0.1",
            "169.254.1.1",
            "192.168.1.1",
            "::1",
            "::ffff:192.168.1.1",
            "fd00::1",
            "fe80::1",
            "2001:db8::1",
        ] {
            assert!(!public(address.parse().unwrap()));
        }
        assert!(public("1.1.1.1".parse().unwrap()));
        assert!(public("2606:4700::1".parse().unwrap()));
    }
}

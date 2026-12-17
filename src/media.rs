//! Private image processing pipeline for offers, profiles and message attachments.
use super::*;
use image::{DynamicImage, ImageReader, Rgb};
use std::io::{Cursor, Write};
use std::process::{Command, Stdio};

type BoxPx = [u32; 4];
struct Processed {
    large: Vec<u8>,
    small: Vec<u8>,
    regions: Vec<BoxPx>,
}
fn encode(image: &DynamicImage) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
        .encode_image(image)
        .map_err(|_| bad("Не удалось сжать фото"))?;
    Ok(out)
}
fn detect(image: &DynamicImage) -> Result<Vec<BoxPx>> {
    let unavailable = || bad("Модуль распознавания недоступен. Загрузка остановлена.");
    let mut child = Command::new("python3")
        .arg("tools/detect.py")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| unavailable())?;
    child
        .stdin
        .take()
        .ok_or_else(unavailable)?
        .write_all(&encode(image)?)
        .map_err(|_| unavailable())?;
    let result = child.wait_with_output().map_err(|_| unavailable())?;
    if !result.status.success() {
        return Err(unavailable());
    }
    serde_json::from_slice(&result.stdout).map_err(|_| unavailable())
}
fn process(bytes: &[u8], manual: Vec<[f64; 4]>) -> Result<Processed> {
    let invalid = || bad("Используйте JPEG, PNG или WebP до 10 МБ и 24 Мп");
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| invalid())?;
    let (width, height) = reader.into_dimensions().map_err(|_| invalid())?;
    if width.saturating_mul(height) > 24_000_000
        || width.max(height) > 10000
        || width.min(height) < 32
    {
        return Err(invalid());
    }
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| invalid())?
        .into_decoder()
        .map_err(|_| invalid())?;
    let orientation = image::ImageDecoder::orientation(&mut decoder).map_err(|_| invalid())?;
    let mut photo = DynamicImage::from_decoder(decoder).map_err(|_| invalid())?;
    photo.apply_orientation(orientation);
    if photo.width().max(photo.height()) > 1800 {
        photo = photo.thumbnail(1800, 1800)
    }
    let mut regions = detect(&photo)?;
    let mut image = photo.into_rgb8();
    let (width, height) = image.dimensions();
    for [left, top, wide, high] in manual {
        if left < 0.
            || top < 0.
            || wide <= 0.
            || high <= 0.
            || left + wide > 1.001
            || top + high > 1.001
        {
            return Err(bad("Неверные границы маски"));
        }
        regions.push([
            (left * f64::from(width)) as u32,
            (top * f64::from(height)) as u32,
            (wide * f64::from(width)).ceil() as u32,
            (high * f64::from(height)).ceil() as u32,
        ]);
    }
    for &[left, top, wide, high] in &regions {
        for row in top.saturating_sub(high / 8)..height.min(top + high + high / 8) {
            for col in left.saturating_sub(wide / 16)..width.min(left + wide + wide / 16) {
                image.put_pixel(col, row, Rgb([31, 36, 40]));
            }
        }
    }
    let image = DynamicImage::ImageRgb8(image);
    Ok(Processed {
        large: encode(&image)?,
        small: encode(&image.thumbnail(640, 480))?,
        regions,
    })
}
/// Accept raw image bytes and optional normalized manual masks. Never store originals.
pub(super) async fn upload(
    State(app): State<Shared>,
    headers: HeaderMap,
    bytes: axum::body::Bytes,
) -> Result<Json<Data>> {
    auth::origin(&app, &headers)?;
    let user = auth::user(&app, &headers).await?.ok_or_else(denied)?;
    let manual: Vec<[f64; 4]> = serde_json::from_str(
        headers
            .get("x-masks")
            .and_then(|val| val.to_str().ok())
            .unwrap_or("[]"),
    )
    .map_err(|_| bad("Неверная маска"))?;
    if manual.len() > 30 {
        return Err(bad("Максимум 30 областей"));
    }
    let _permit = app
        .workers
        .try_acquire()
        .map_err(|_| bad("Обработчик занят. Повторите загрузку."))?;
    let photo = tokio::task::spawn_blocking(move || process(&bytes, manual))
        .await
        .map_err(|_| bad("Ошибка обработки"))??;
    let id = Uuid::new_v4();
    query("INSERT INTO images(id,uid,small,large,regions) VALUES($1,$2,$3,$4,$5)")
        .bind(id)
        .bind(user.id)
        .bind(photo.small)
        .bind(photo.large)
        .bind(json!(photo.regions))
        .execute(&app.db)
        .await?;
    Ok(Json(json!({"id":id,"regions":photo.regions})))
}
/// Serve only published variants or variants attached to an authorized workspace or dialog.
pub(super) async fn serve(
    State(app): State<Shared>,
    Path((id, size)): Path<(Uuid, String)>,
    headers: HeaderMap,
) -> Result<Response> {
    let uid = auth::user(&app, &headers).await?.map_or(0, |user| user.id);
    let bytes:Vec<u8>=scalar("SELECT CASE WHEN $2 THEN small ELSE large END FROM images img WHERE img.id=$1 AND (
 img.uid=$3 OR EXISTS(SELECT FROM public_offers WHERE $1=ANY(media)) OR EXISTS(SELECT FROM companies WHERE enabled AND (profile->>'logo'=$1::text OR profile->>'cover'=$1::text))
 OR EXISTS(SELECT FROM listings item WHERE $1=ANY(media) AND (EXISTS(SELECT FROM accounts WHERE id=$3 AND role IN ('moderator','admin')) OR EXISTS(SELECT FROM members m WHERE m.uid=$3 AND m.company=item.company)))
 OR EXISTS(SELECT FROM messages msg JOIN dialogs dialog ON dialog.id=msg.dialog JOIN listings item ON item.id=dialog.listing WHERE msg.photo=$1 AND (dialog.buyer=$3 OR (item.company IS NULL AND item.uid=$3) OR EXISTS(SELECT FROM members m WHERE m.uid=$3 AND m.company=item.company))))").bind(id).bind(size=="small").bind(uid).fetch_one(&app.db).await?;
    Ok((
        [
            ("content-type", "image/jpeg"),
            ("cache-control", "private, no-store"),
        ],
        bytes,
    )
        .into_response())
}

fn is_public_host(host: &str) -> bool {
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                !v4.is_private()
                    && !v4.is_loopback()
                    && !v4.is_link_local()
                    && !v4.is_unspecified()
                    && !v4.is_broadcast()
                    && !v4.is_multicast()
            }
            std::net::IpAddr::V6(v6) => {
                !v6.is_loopback() && !v6.is_unspecified() && !v6.is_multicast()
            }
        };
    }
    let lower = host.to_ascii_lowercase();
    !lower.is_empty() && lower != "localhost" && !lower.ends_with(".local")
}

/// Download a photo from a feed URL (or local demo asset in demo mode), run redaction & EXIF strip, and persist.
pub(super) async fn import_from_url(app: &App, uid: i32, raw_url: &str) -> Result<Uuid> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return Err(bad("Неверная ссылка на фото"));
    }
    let bytes: Vec<u8> =
        if app.demo && trimmed.starts_with("/assets/cars/") && trimmed.ends_with(".webp") {
            let name = trimmed.trim_start_matches("/assets/cars/");
            if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.') {
                return Err(bad("Неверное имя локального фото"));
            }
            std::fs::read(format!("frontend/cars/{name}"))
                .map_err(|_| bad("Локальное фото не найдено"))?
        } else {
            let parsed = url::Url::parse(trimmed).map_err(|_| bad("Некорректный URL фото"))?;
            if parsed.scheme() != "https" {
                return Err(bad("Поддерживаются только HTTPS-ссылки на фото"));
            }
            let host = parsed
                .host_str()
                .ok_or_else(|| bad("Нет хоста в URL фото"))?;
            if !is_public_host(host) {
                return Err(bad("Запрещённый адрес фото (SSRF защита)"));
            }
            let resp = app
                .http
                .get(parsed)
                .send()
                .await
                .map_err(|_| bad("Не удалось скачать фото из фида"))?
                .error_for_status()
                .map_err(|_| bad("Сервер фото вернул ошибку"))?;
            let data = resp.bytes().await.map_err(|_| bad("Ошибка чтения фото"))?;
            if data.len() > 10 * 1024 * 1024 {
                return Err(bad("Фото превышает 10 МБ"));
            }
            data.to_vec()
        };
    let photo = tokio::task::spawn_blocking(move || process(&bytes, vec![]))
        .await
        .map_err(|_| bad("Ошибка обработки фото"))??;
    let id = Uuid::new_v4();
    query("INSERT INTO images(id,uid,small,large,regions) VALUES($1,$2,$3,$4,$5)")
        .bind(id)
        .bind(uid)
        .bind(photo.small)
        .bind(photo.large)
        .bind(json!(photo.regions))
        .execute(&app.db)
        .await?;
    Ok(id)
}

//! Buyer/seller conversations, reservations, and private change notifications.
use super::*;
use axum::extract::ws::{Message, WebSocketUpgrade};

/// Send invalidations only; loading any message requires a fresh membership check.
pub(super) async fn events(
    State(app): State<Shared>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response> {
    auth::origin(&app, &headers)?;
    let user = auth::user(&app, &headers).await?.ok_or_else(denied)?;
    let mut events = app.events.subscribe();
    Ok(ws.on_upgrade(move|mut socket|async move{loop{tokio::select!{
  event=events.recv()=>match event{Ok(uid) if uid==user.id=>{if socket.send(Message::Text("messages".into())).await.is_err(){break}},Err(tokio::sync::broadcast::error::RecvError::Closed)=>break,_=>{}},
  message=socket.recv()=>if matches!(message,None|Some(Err(_)|Ok(Message::Close(_)))){break}
 }}}))
}

async fn conversation(conn: &mut PgConnection, uid: i32, id: i32) -> Result<Data> {
    scalar("SELECT jsonb_build_object('buyer',buyer,'seller',item.uid,'company',company,'title',title,'id',dialog.id) FROM dialogs dialog JOIN listings item ON item.id=listing WHERE dialog.id=$1 AND (buyer=$2 OR (company IS NULL AND item.uid=$2) OR EXISTS(SELECT FROM members m WHERE m.company=item.company AND m.uid=$2))").bind(id).bind(uid).fetch_optional(conn).await?.ok_or_else(denied)
}
async fn send(conn: &mut PgConnection, user: &User, data: &Data) -> Result<(Data, Vec<i32>)> {
    let uid = user.id;
    let id = if let Some(id) = data.number("dialog") {
        id
    } else {
        scalar("INSERT INTO dialogs(listing,buyer) SELECT item.id,$2 FROM listings item WHERE item.id=$1 AND uid<>$2 AND item.id IN (SELECT id FROM public_offers) AND NOT EXISTS(SELECT FROM members m WHERE m.company=item.company AND m.uid=$2) ON CONFLICT(listing,buyer) DO UPDATE SET buyer=$2 RETURNING id").bind(data.int("listing")?).bind(uid).fetch_optional(&mut *conn).await?.ok_or_else(||bad("Нельзя начать диалог по этому объявлению"))?
    };
    let info = conversation(conn, uid, id).await?;
    let buyer = info.int("buyer")?;
    let seller = info.int("seller")?;
    let other = if uid == buyer { seller } else { buyer };
    let restricted:bool=scalar("SELECT EXISTS(SELECT FROM blocked WHERE (uid=$1 AND other=$2) OR (uid=$2 AND other=$1)) OR (SELECT count(*) FROM messages WHERE sender=$1 AND sent>now()-interval '1 minute')>=20").bind(uid).bind(other).fetch_one(&mut *conn).await?;
    if restricted {
        return Err(bad("Отправка ограничена"));
    }
    let body = data.text("body");
    guard::check_message(body)?;
    let photo = if !data.text("photo").is_empty() {
        Some(
            scalar::<_, Uuid>("SELECT id FROM images WHERE id::text=$1 AND uid=$2")
                .bind(data.text("photo"))
                .bind(uid)
                .fetch_one(&mut *conn)
                .await?,
        )
    } else {
        None
    };
    if body.is_empty() && photo.is_none() {
        return Err(bad("Введите сообщение"));
    }
    query("INSERT INTO messages(dialog,sender,buyer_side,body,photo) VALUES($1,$2,$3,$4,$5)")
        .bind(id)
        .bind(uid)
        .bind(uid == buyer)
        .bind(body)
        .bind(photo)
        .execute(&mut *conn)
        .await?;
    let targets = if uid != buyer {
        vec![buyer]
    } else if let Some(company) = info.number("company") {
        scalar("SELECT uid FROM members WHERE company=$1")
            .bind(company)
            .fetch_all(&mut *conn)
            .await?
    } else {
        vec![seller]
    };
    for target in &targets {
        notify(
            conn,
            *target,
            &format!("Сообщение: {}", info.text("title")),
            &format!("/messages?dialog={id}"),
        )
        .await?;
    }
    Ok((json!({"dialog":id}), targets))
}

/// Return pickup points (ПВЗ) for CDEK, Russian Post and Boxberry by city.
pub(super) fn pvz_points(data: &Data) -> Data {
    let city_raw = data.text("city");
    let city = if city_raw.is_empty() {
        "Москва"
    } else {
        city_raw
    };
    let provider = data.text("provider");
    let all = vec![
        json!({"code": format!("CDEK-{}-01", deunicode::deunicode(city).chars().take(3).collect::<String>().to_uppercase()), "provider": "cdek", "provider_title": "СДЭК", "city": city, "address": format!("{city}, ул. Центральная, 14 (ПВЗ СДЭК)"), "hours": "09:00–21:00", "cost": 350, "eta": "2–3 дня"}),
        json!({"code": format!("CDEK-{}-02", deunicode::deunicode(city).chars().take(3).collect::<String>().to_uppercase()), "provider": "cdek", "provider_title": "СДЭК", "city": city, "address": format!("{city}, пр-т Автомобилистов, 48 (ПВЗ СДЭК)"), "hours": "10:00–20:00", "cost": 350, "eta": "2–4 дня"}),
        json!({"code": format!("POST-{}-01", deunicode::deunicode(city).chars().take(3).collect::<String>().to_uppercase()), "provider": "russian_post", "provider_title": "Почта России", "city": city, "address": format!("{city}, Отделение связи №101000"), "hours": "08:00–20:00", "cost": 290, "eta": "3–6 дней"}),
        json!({"code": format!("BOX-{}-01", deunicode::deunicode(city).chars().take(3).collect::<String>().to_uppercase()), "provider": "boxberry", "provider_title": "Boxberry", "city": city, "address": format!("{city}, ТЦ Автомолл, пав. 12 (Boxberry)"), "hours": "10:00–21:00", "cost": 320, "eta": "2–4 дня"}),
    ];
    let filtered: Vec<Data> = all
        .into_iter()
        .filter(|p| provider.is_empty() || p.text("provider") == provider)
        .collect();
    json!(filtered)
}

/// Execute a participant-scoped message, review, report or order operation.
pub(super) async fn command(app: &App, user: &User, action: &str, data: &Data) -> Result<Data> {
    let uid = user.id;
    let mut tx = app.db.begin().await?;
    let conn = &mut *tx;
    let mut targets = Vec::new();
    let mut result = json!({"ok":true});
    match action {
        "send" => {
            (result, targets) = send(conn, user, data).await?;
        }
        "dialogs" => {
            let rows:Vec<Data>=scalar("SELECT jsonb_build_object('id',dialog.id,'title',item.title,'listing',listing,'unread',(SELECT count(*) FROM messages WHERE messages.dialog=dialog.id AND NOT seen AND buyer_side<>(buyer=$1)),'last',(SELECT body FROM messages WHERE messages.dialog=dialog.id ORDER BY id DESC LIMIT 1)) FROM dialogs dialog JOIN listings item ON item.id=listing WHERE buyer=$1 OR (company IS NULL AND item.uid=$1) OR EXISTS(SELECT FROM members m WHERE m.company=item.company AND m.uid=$1) ORDER BY (SELECT max(id) FROM messages WHERE messages.dialog=dialog.id) DESC LIMIT 100").bind(uid).fetch_all(conn).await?;
            result = json!(rows);
        }
        "read" | "block" => {
            let id = data.int("dialog")?;
            let info = conversation(conn, uid, id).await?;
            let buyer = info.int("buyer")? == uid;
            if action == "block" {
                let other = info.int(if buyer { "seller" } else { "buyer" })?;
                query(if data.flag("remove") {
                    "DELETE FROM blocked WHERE uid=$1 AND other=$2"
                } else {
                    "INSERT INTO blocked VALUES($1,$2) ON CONFLICT DO NOTHING"
                })
                .bind(uid)
                .bind(other)
                .execute(conn)
                .await?;
            } else {
                query("UPDATE messages SET seen=true WHERE dialog=$1 AND buyer_side<>$2")
                    .bind(id)
                    .bind(buyer)
                    .execute(&mut *conn)
                    .await?;
                let rows:Vec<Data>=scalar("SELECT (to_jsonb(msg)-'sender')||jsonb_build_object('mine',buyer_side=$2,'name',name) FROM messages msg JOIN accounts a ON a.id=sender WHERE dialog=$1 ORDER BY msg.id DESC LIMIT 200").bind(id).bind(buyer).fetch_all(conn).await?;
                result = json!(rows);
            }
        }
        "report" => {
            let listing = if let Some(message) = data.number("message") {
                let dialog = scalar("SELECT dialog FROM messages WHERE id=$1")
                    .bind(message)
                    .fetch_one(&mut *conn)
                    .await?;
                conversation(conn, uid, dialog).await?;
                None
            } else {
                Some(data.int("listing")?)
            };
            query("INSERT INTO complaints(uid,listing,message,body) VALUES($1,$2,$3,$4)")
                .bind(uid)
                .bind(listing)
                .bind(data.number("message"))
                .bind(data.required("body", 1000)?)
                .execute(conn)
                .await?;
        }
        "review" => {
            let count=query("INSERT INTO reviews(company,uid,rating,body) SELECT $1,$2,$3,$4 WHERE NOT EXISTS(SELECT FROM members WHERE uid=$2 AND company=$1) ON CONFLICT(company,uid) DO UPDATE SET rating=$3,body=$4,approved=false").bind(data.int("company")?).bind(uid).bind(data.int("rating")?).bind(data.required("body",1200)?).execute(conn).await?;
            if count.rows_affected() == 0 {
                return Err(denied());
            }
        }
        "order" => {
            let quantity = data.int("quantity")?;
            if quantity < 1 {
                return Err(bad("Укажите количество"));
            }
            let provider = match data.text("delivery_provider") {
                "" => "pickup",
                v @ ("pickup" | "cdek" | "russian_post" | "boxberry") => v,
                _ => return Err(bad("Доставка: pickup, cdek, russian_post или boxberry")),
            };
            let pvz_code = data.text("pvz_code");
            let pvz_address = data.text("pvz_address");
            if pvz_code.len() > 64 || pvz_address.chars().count() > 240 {
                return Err(bad("Проверьте код и адрес ПВЗ"));
            }
            let delivery_cost: i32 = match provider {
                "cdek" => 350,
                "russian_post" => 290,
                "boxberry" => 320,
                _ => 0,
            };
            let pct_raw: Option<String> =
                scalar("SELECT value FROM settings WHERE key='order_commission_pct'")
                    .fetch_optional(&mut *conn)
                    .await?;
            let commission_pct: i64 = pct_raw
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(3)
                .clamp(0, 30);
            let id = data.int("listing")?;
            let row = query(
                "UPDATE listings item SET stock=stock-$3 WHERE id=$1 AND stock>=$3 AND uid<>$2
                 AND category IN (SELECT slug FROM category_paths WHERE enabled AND root_slug IN ('parts','tires'))
                 AND NOT EXISTS(SELECT FROM members m WHERE m.uid=$2 AND m.company=item.company)
                 AND id IN (SELECT id FROM public_offers) RETURNING uid,price",
            )
            .bind(id).bind(uid).bind(quantity).fetch_optional(&mut *conn).await?
            .ok_or_else(||bad("Товар недоступен"))?;
            let price = row.get::<i64, _>("price");
            let commission_amount = ((price.saturating_mul(i64::from(quantity))) * commission_pct
                / 100)
                .clamp(0, i64::from(i32::MAX)) as i32;
            let order_id: i32 = scalar(
                "INSERT INTO orders(buyer,listing,price,quantity,delivery_provider,pvz_code,pvz_address,delivery_cost,commission_amount)
                 VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING id",
            )
            .bind(uid)
            .bind(id)
            .bind(price)
            .bind(quantity)
            .bind(provider)
            .bind(pvz_code)
            .bind(pvz_address)
            .bind(delivery_cost)
            .bind(commission_amount)
            .fetch_one(&mut *conn)
            .await?;
            notify(conn, row.get("uid"), "Поступил новый заказ", "/orders").await?;
            result = json!({
                "ok": true,
                "id": order_id,
                "delivery_provider": provider,
                "delivery_cost": delivery_cost,
                "commission_amount": commission_amount
            });
        }
        "orders" => {
            let rows:Vec<Data>=scalar("SELECT (to_jsonb(ord)-'buyer')||jsonb_build_object('mine',buyer=$1,'title',title,'name',person.name) FROM orders ord JOIN listings item ON listing=item.id JOIN accounts person ON person.id=buyer WHERE buyer=$1 OR (item.company IS NULL AND item.uid=$1) OR EXISTS(SELECT FROM members m WHERE m.company=item.company AND m.uid=$1 AND access<>'support') ORDER BY ord.id DESC LIMIT 100").bind(uid).fetch_all(conn).await?;
            result = json!(rows);
        }
        _ => {
            let tracking = data.text("tracking_number");
            if tracking.len() > 64 {
                return Err(bad("Трек-номер до 64 символов"));
            }
            if data.flag("update_tracking") {
                let row = query("SELECT listing,buyer FROM orders WHERE id=$1 AND status<>'cancelled' FOR UPDATE")
                    .bind(data.int("id")?)
                    .fetch_one(&mut *conn)
                    .await?;
                listings::owned(conn, uid, row.get("listing")).await?;
                query("UPDATE orders SET tracking_number=$1 WHERE id=$2")
                    .bind(tracking)
                    .bind(data.int("id")?)
                    .execute(&mut *conn)
                    .await?;
                if !tracking.is_empty() {
                    notify(
                        conn,
                        row.get("buyer"),
                        &format!("Добавлен трек-номер заказа: {tracking}"),
                        "/orders",
                    )
                    .await?;
                }
            } else {
                let row = query(
                    "SELECT listing,buyer,quantity FROM orders WHERE id=$1 AND status='new' FOR UPDATE",
                )
                .bind(data.int("id")?)
                .fetch_one(&mut *conn)
                .await?;
                let listing: i32 = row.get("listing");
                let cancel = data.flag("cancel");
                if !cancel || uid != row.get::<i32, _>("buyer") {
                    listings::owned(conn, uid, listing).await?;
                }
                if cancel {
                    query("UPDATE listings SET stock=stock+$1 WHERE id=$2")
                        .bind(row.get::<i32, _>("quantity"))
                        .bind(listing)
                        .execute(&mut *conn)
                        .await?;
                }
                query("UPDATE orders SET status=$1, tracking_number=CASE WHEN $3<>'' THEN $3 ELSE tracking_number END WHERE id=$2")
                    .bind(if cancel { "cancelled" } else { "done" })
                    .bind(data.int("id")?)
                    .bind(tracking)
                    .execute(conn)
                    .await?;
            }
        }
    }
    tx.commit().await?;
    for target in targets {
        let _ = app.events.send(target);
    }
    Ok(result)
}

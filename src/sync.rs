//! Owner controls and leased inventory Jobs for the company API and background worker.
use super::*;

#[path = "sync_sources.rs"]
mod sources;

fn owner(firm: &Data, uid: i32) -> Result<()> {
    if firm.text("access") != "owner"
        || firm.number("owner") != Some(uid)
        || !matches!(firm.text("kind"), "dealer" | "shop")
    {
        return Err(denied());
    }
    Ok(())
}

fn unavailable() -> Error {
    bad("Источник не настроен для этой компании")
}

/// Apply an owner command under the existing company lock and return a safe panel view.
pub(super) async fn command(
    conn: &mut PgConnection,
    demo: bool,
    user: &User,
    firm: &Data,
    action: &str,
    data: &Data,
) -> Result<Data> {
    owner(firm, user.id)?;
    let company = firm.int("id")?;
    let sources = sources::available(demo, company, firm.text("kind"));
    for key in data.as_object().ok_or_else(denied)?.keys() {
        if key != "company"
            && !(action == "sync_save" && matches!(key.as_str(), "source" | "minutes" | "sync"))
        {
            return Err(bad("Неизвестный параметр синхронизации"));
        }
    }
    match action {
        "sync_save" => {
            check_plan(firm)?;
            let source = data.required("source", 40)?;
            if !sources.iter().any(|item| item.id == source) {
                return Err(unavailable());
            }
            let minutes = data.int("minutes")?;
            if !(5..=1440).contains(&minutes) {
                return Err(bad("Период от 5 до 1440 минут"));
            }
            if !data["sync"].is_null() && !data["sync"].is_boolean() {
                return Err(bad("Укажите режим снимка: true или false"));
            }
            query(
                "INSERT INTO inventory_sync(company,uid,source,minutes,sync,next_run)
                VALUES($1,$2,$3,$4,$5,now()+make_interval(mins=>$4))
                ON CONFLICT(company) DO UPDATE SET uid=excluded.uid,source=excluded.source,
                minutes=excluded.minutes,sync=excluded.sync,next_run=excluded.next_run,
                enabled=true,manual=false,ticket=NULL,lease_until=NULL",
            )
            .bind(company)
            .bind(user.id)
            .bind(source)
            .bind(minutes)
            .bind(data.flag("sync"))
            .execute(&mut *conn)
            .await?;
        }
        "sync_stop" => {
            query(
                "UPDATE inventory_sync SET enabled=false,manual=false,next_run=NULL,
                   ticket=NULL,lease_until=NULL WHERE company=$1",
            )
            .bind(company)
            .execute(&mut *conn)
            .await?;
        }
        "sync_run" => {
            check_plan(firm)?;
            let ids: Vec<_> = sources.iter().map(|item| &item.id).collect();
            let result = query(
                "UPDATE inventory_sync SET manual=true,next_run=now(),last_request=now()
                WHERE company=$1 AND uid=$2 AND source=ANY($3) AND NOT manual AND ticket IS NULL
                AND ($4 OR last_request IS NULL OR last_request<=now()-interval '1 minute')",
            )
            .bind(company)
            .bind(user.id)
            .bind(ids)
            .bind(demo)
            .execute(&mut *conn)
            .await?;
            if result.rows_affected() == 0 {
                return Err(bad(
                    "Сохраните доступный источник или повторите запуск через минуту",
                ));
            }
        }
        "sync_status" => (),
        _ => return Err(denied()),
    }
    let schedule: Option<Data> = scalar("SELECT jsonb_build_object('source',source,'minutes',minutes,
        'sync',sync,'enabled',enabled,'next_run',next_run,'manual',manual,'running',ticket IS NOT NULL)
        FROM inventory_sync WHERE company=$1").bind(company).fetch_optional(&mut *conn).await?;
    let reports: Vec<Data> = scalar("SELECT jsonb_build_object('id',id,'at',at,'source',source,
        'sync',sync,'report',report) FROM imports WHERE company=$1 AND source IS NOT NULL ORDER BY id DESC LIMIT 10")
        .bind(company).fetch_all(conn).await?;
    let options: Vec<_> = sources
        .iter()
        .map(|item| json!({"id":item.id,"format":item.format}))
        .collect();
    Ok(
        json!({"allowed":check_plan(firm).is_ok(),"demo":demo,"sources":options,"schedule":schedule,"reports":reports}),
    )
}

struct Job {
    company: i32,
    uid: i32,
    source: String,
    ticket: Uuid,
}

impl Job {
    async fn claim(db: &PgPool) -> Result<Option<Self>> {
        let ticket = Uuid::new_v4();
        let row = query(
            "WITH due AS (
            SELECT company FROM inventory_sync WHERE next_run<=now()
                AND (lease_until IS NULL OR lease_until<=now())
            ORDER BY next_run,company FOR UPDATE SKIP LOCKED LIMIT 1
        ) UPDATE inventory_sync job SET ticket=$1, lease_until=now()+interval '2 minutes'
            FROM due WHERE job.company=due.company RETURNING job.company,job.uid,job.source",
        )
        .bind(ticket)
        .fetch_optional(db)
        .await?;
        Ok(row.map(|item| Self {
            company: item.get("company"),
            uid: item.get("uid"),
            source: item.get("source"),
            ticket,
        }))
    }

    async fn authorize(
        &self,
        conn: &mut PgConnection,
        demo: bool,
    ) -> Result<(User, sources::Source)> {
        let firm = membership(conn, self.uid, self.company, true).await?;
        owner(&firm, self.uid)?;
        check_plan(&firm)?;
        let role: String = scalar(
            "SELECT role FROM accounts JOIN members ON uid=accounts.id JOIN plans ON code=$3
            WHERE accounts.id=$1 AND company=$2 AND access='owner' AND feed AND NOT deleted
            AND (blocked_until IS NULL OR blocked_until<=now()) FOR SHARE",
        )
        .bind(self.uid)
        .bind(self.company)
        .bind(firm.text("plan"))
        .fetch_optional(conn)
        .await?
        .ok_or_else(denied)?;
        let source = sources::available(demo, self.company, firm.text("kind"))
            .into_iter()
            .find(|item| item.id == self.source)
            .ok_or_else(unavailable)?;
        Ok((
            User {
                id: self.uid,
                role,
                perms: vec![],
            },
            source,
        ))
    }

    async fn execute(&self, app: &App) -> Result<()> {
        let permission = {
            let mut tx = app.db.begin().await?;
            let permission = self.authorize(&mut tx, app.demo).await;
            if !scalar::<_, bool>(
                "SELECT EXISTS(SELECT FROM inventory_sync
                WHERE company=$1 AND ticket=$2 AND lease_until>clock_timestamp())",
            )
            .bind(self.company)
            .bind(self.ticket)
            .fetch_one(&mut *tx)
            .await?
            {
                return Ok(());
            }
            permission
        };
        let payload = match permission {
            Ok((_, source)) => source.load().await,
            Err(error) => Err(error),
        };

        let mut tx = app.db.begin().await?;
        let permission = self.authorize(&mut tx, app.demo).await;
        let Some(job) = query(
            "SELECT sync,manual FROM inventory_sync
            WHERE company=$1 AND ticket=$2 AND lease_until>clock_timestamp() FOR UPDATE",
        )
        .bind(self.company)
        .bind(self.ticket)
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(());
        };
        let sync = job.get("sync");
        let pause = permission.is_err();
        let mut format = String::new();
        let mut report = match (permission, payload) {
            (Ok((user, source)), Ok(body)) => {
                format = source.format;
                import(
                    app,
                    &mut tx,
                    &user,
                    self.company,
                    Batch {
                        format: &format,
                        payload: &body,
                        sync,
                        automatic: true,
                    },
                )
                .await?
            }
            (Err(error), _) | (_, Err(error)) => json!({"count":0,"error":error.1}),
        };
        report["manual"] = json!(job.get::<bool, _>("manual"));
        query(
            "INSERT INTO imports(company,uid,source,format,sync,payload,report,at)
            VALUES($1,$2,$3,$4,$5,'',$6,clock_timestamp())",
        )
        .bind(self.company)
        .bind(self.uid)
        .bind(&self.source)
        .bind(format)
        .bind(sync)
        .bind(report)
        .execute(&mut *tx)
        .await?;
        query("UPDATE inventory_sync SET ticket=NULL,lease_until=NULL,manual=false,enabled=enabled AND NOT $2,
            next_run=CASE WHEN enabled AND NOT $2 THEN clock_timestamp()+make_interval(mins=>minutes) END
            WHERE company=$1").bind(self.company).bind(pause).execute(&mut *tx).await?;
        log(&mut tx, self.uid, "sync_import", self.company).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Process one due company at a time; abandoned tickets become claimable after their lease.
pub(super) async fn run(app: Shared) {
    loop {
        match Job::claim(&app.db).await {
            Ok(Some(job)) => {
                if job.execute(&app).await.is_err() {
                    eprintln!("Inventory sync deferred: company {}", job.company);
                }
            }
            Ok(None) => tokio::time::sleep(Duration::from_secs(1)).await,
            Err(_) => tokio::time::sleep(Duration::from_secs(5)).await,
        }
    }
}

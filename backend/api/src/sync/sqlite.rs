use super::{
    device::{DeviceClient, SyncRequest},
    worker::OutboxRow,
};
use sqlx::{Row, SqlitePool};
use uuid::Uuid;

static LOCAL_CHANGE: tokio::sync::Notify = tokio::sync::Notify::const_new();

pub(crate) fn table_committed() {
    LOCAL_CHANGE.notify_one();
}

pub async fn run(pool: SqlitePool, client: DeviceClient) {
    let mut last = None;
    let mut cursor = None;
    let mut feedback_due = tokio::time::Instant::now();
    loop {
        if let Err(error) = cycle(&pool, &client, &mut last).await {
            tracing::warn!("SQLite device sync pending: {error}");
        }
        if tokio::time::Instant::now() >= feedback_due {
            if let Err(error) = import_rewards(&pool, &client).await {
                tracing::warn!("Points reward sync pending: {error}");
            }
            let interval = match import_feedback(&pool, &client).await {
                Ok(100) => 1,
                Ok(_) => 60,
                Err(error) => {
                    tracing::warn!("Customer feedback sync pending: {error}");
                    60
                }
            };
            feedback_due = tokio::time::Instant::now() + std::time::Duration::from_secs(interval);
        }
        match import_reservations(&pool, &client).await {
            Ok(100) => continue,
            Err(error) => tracing::warn!("Reservation sync pending: {error}"),
            _ => {}
        }
        let wait = SyncRequest::WaitForGuest { cursor };
        tokio::select! {
            _ = LOCAL_CHANGE.notified() => {},
            _ = tokio::time::sleep(std::time::Duration::from_secs(15)) => {},
            response = client.post::<Uuid>(&wait) => {
                match response {
                    Ok(value) => cursor = Some(value),
                    Err(_) => tokio::select! {
                        _ = LOCAL_CHANGE.notified() => {},
                        _ = tokio::time::sleep(std::time::Duration::from_secs(10)) => {},
                    },
                }
            }
        }
    }
}

async fn import_rewards(pool: &SqlitePool, client: &DeviceClient) -> SyncResult<()> {
    let rid: String = sqlx::query_scalar("SELECT id FROM restaurants LIMIT 1")
        .fetch_one(pool)
        .await?;
    let restaurant_id = Uuid::parse_str(&rid)?;
    let claims: Vec<serde_json::Value> = client
        .post(&SyncRequest::RewardClaims { restaurant_id })
        .await?;
    for claim in claims {
        let request_id = Uuid::parse_str(claim["request"].as_str().ok_or("Invalid reward ID")?)?;
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        let account:Option<(String,String)>=sqlx::query_as("SELECT u.id,c.id FROM customer_phone_lookup u JOIN coupons c ON c.restaurant_id=u.restaurant_id AND upper(c.code)=upper(?) WHERE u.restaurant_id=? AND substr(u.digits,-10)=substr(?,-10) LIMIT 1").bind(claim["code"].as_str()).bind(&rid).bind(claim["phone"].as_str()).fetch_optional(&mut *tx).await?;
        let Some((customer, coupon)) = account else {
            continue;
        };
        if sqlx::query(
            "INSERT INTO imported_point_rewards VALUES(?,?,?) ON CONFLICT(request_id) DO NOTHING",
        )
        .bind(request_id.to_string())
        .bind(&customer)
        .bind(&coupon)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1
        {
            sqlx::query(
                "UPDATE customers SET loyalty_points=max(0,loyalty_points-1000) WHERE id=?",
            )
            .bind(&customer)
            .execute(&mut *tx)
            .await?;
            sqlx::query("INSERT INTO reward_wallet(id,restaurant_id,coupon_id,customer_id,max_redemptions,assigned_by) VALUES(?,?,?,?,1,'Points reward') ON CONFLICT(coupon_id,customer_id) DO UPDATE SET max_redemptions=max_redemptions+1,status='ACTIVE'").bind(Uuid::new_v4().to_string()).bind(&rid).bind(coupon).bind(customer).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        client
            .post::<()>(&SyncRequest::RewardDelivered {
                restaurant_id,
                request_id,
            })
            .await?;
    }
    Ok(())
}

async fn import_reservations(pool: &SqlitePool, client: &DeviceClient) -> SyncResult<usize> {
    let rid: String = sqlx::query_scalar("SELECT id FROM restaurants LIMIT 1")
        .fetch_one(pool)
        .await?;
    let (after_time, after_id) = sqlx::query_as::<_, (String, String)>(
        "SELECT created_at,id FROM reservation_checkpoint WHERE restaurant_id=?",
    )
    .bind(&rid)
    .fetch_optional(pool)
    .await?
    .unwrap_or_else(|| ("1970-01-01T00:00:00Z".into(), Uuid::nil().to_string()));
    let bookings: Vec<crate::models::customer::Reservation> = client
        .post(&SyncRequest::ReservationPage {
            restaurant_id: Uuid::parse_str(&rid)?,
            after_time,
            after_id: Uuid::parse_str(&after_id)?,
        })
        .await?;
    if bookings.is_empty() {
        return Ok(0);
    }
    let mut tx = pool.begin().await?;
    let mut inserted = Vec::new();
    for row in &bookings {
        if row.restaurant_id.to_string() != rid {
            return Err("Unexpected booking restaurant".into());
        }
        let result = sqlx::query("INSERT INTO reservations(id,restaurant_id,table_id,customer_id,customer_name,customer_phone,guest_count,reservation_time,status,special_requests,created_at,updated_at)
            VALUES(?,?,(SELECT id FROM tables WHERE id=?),(SELECT id FROM customers WHERE id=?),?,?,?,?,?,?,?,?) ON CONFLICT(id) DO NOTHING")
            .bind(row.id.to_string()).bind(&rid).bind(row.table_id.map(|id|id.to_string())).bind(row.customer_id.map(|id|id.to_string()))
            .bind(&row.customer_name).bind(&row.customer_phone).bind(row.guest_count).bind(row.reservation_time.to_rfc3339())
            .bind(row.status.to_ascii_lowercase()).bind(&row.special_requests).bind(row.created_at.to_rfc3339()).bind(row.updated_at.to_rfc3339())
            .execute(&mut *tx).await?;
        if result.rows_affected() == 1 {
            inserted.push(row);
        }
    }
    let last = &bookings[bookings.len() - 1];
    sqlx::query("INSERT INTO reservation_checkpoint VALUES(?,?,?) ON CONFLICT(restaurant_id) DO UPDATE SET created_at=excluded.created_at,id=excluded.id").bind(rid).bind(last.created_at.to_rfc3339()).bind(last.id.to_string()).execute(&mut *tx).await?;
    tx.commit().await?;
    for booking in inserted {
        crate::ws::broadcast_new_reservation(booking);
    }
    Ok(bookings.len())
}

async fn import_feedback(pool: &SqlitePool, client: &DeviceClient) -> SyncResult<usize> {
    let rid: String = sqlx::query_scalar("SELECT id FROM restaurants LIMIT 1")
        .fetch_one(pool)
        .await?;
    let (after_time, after_id) = sqlx::query_as::<_, (String, String)>(
        "SELECT created_at,id FROM feedback_checkpoint WHERE restaurant_id=?",
    )
    .bind(&rid)
    .fetch_optional(pool)
    .await?
    .unwrap_or_else(|| ("1970-01-01T00:00:00Z".into(), Uuid::nil().to_string()));
    let reviews: Vec<crate::models::feedback::CustomerFeedback> = client
        .post(&SyncRequest::FeedbackPage {
            restaurant_id: Uuid::parse_str(&rid)?,
            after_time,
            after_id: Uuid::parse_str(&after_id)?,
        })
        .await?;
    if reviews.is_empty() {
        return Ok(0);
    }
    let mut tx = pool.begin().await?;
    for row in &reviews {
        if row.restaurant_id.to_string() != rid {
            return Err("Unexpected feedback restaurant".into());
        }
        sqlx::query("INSERT INTO feedback(id,restaurant_id,order_id,customer_name,customer_phone,rating,comments,resolution_note,is_resolved,is_public,created_at,updated_at) VALUES(?,?,(SELECT id FROM orders WHERE id=?),?,?,?,?,?,?,?,?,?) ON CONFLICT(id) DO NOTHING")
        .bind(row.id.to_string()).bind(&rid).bind(row.order_id.map(|id|id.to_string())).bind(&row.customer_name).bind(&row.customer_phone).bind(row.rating).bind(&row.comments).bind(&row.resolution_note).bind(row.is_resolved).bind(row.is_public).bind(row.created_at.to_rfc3339()).bind(row.updated_at.to_rfc3339()).execute(&mut *tx).await?;
    }
    let last = &reviews[reviews.len() - 1];
    sqlx::query("INSERT INTO feedback_checkpoint VALUES(?,?,?) ON CONFLICT(restaurant_id) DO UPDATE SET created_at=excluded.created_at,id=excluded.id").bind(rid).bind(last.created_at.to_rfc3339()).bind(last.id.to_string()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(reviews.len())
}

async fn flush(
    pool: &SqlitePool,
    client: &DeviceClient,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let rows = sqlx::query(
        "SELECT event_id,aggregate_id,event_type,idempotency_key,payload,retry_count \
         FROM sync_outbox \
         WHERE status='PENDING' AND (next_retry_at IS NULL OR next_retry_at <= datetime('now')) \
         ORDER BY rowid LIMIT 50",
    )
    .fetch_all(pool)
    .await?;
    // Preserve per-aggregate FIFO ordering without letting one failing aggregate starve others.
    let mut failed_aggregates = std::collections::HashSet::<String>::new();
    let mut first_err: Option<Box<dyn std::error::Error + Send + Sync>> = None;
    for row in rows {
        let id: String = row.try_get("event_id")?;
        let agg_raw: String = row.try_get("aggregate_id")?;
        if failed_aggregates.contains(&agg_raw) {
            continue;
        }
        let retry_count: i64 = row.try_get("retry_count")?;
        let event = OutboxRow {
            event_id: Uuid::parse_str(&id)?,
            aggregate_id: Uuid::parse_str(&agg_raw)?,
            event_type: row.try_get("event_type")?,
            idempotency_key: row.try_get("idempotency_key")?,
            payload: serde_json::from_str(row.try_get("payload")?)?,
        };
        if let Err(error) = client.post::<()>(&SyncRequest::Event { event }).await {
            let next_retry = retry_count + 1;
            if next_retry >= super::MAX_OUTBOX_RETRIES {
                sqlx::query(
                    "UPDATE sync_outbox SET status='FAILED',retry_count=?,next_retry_at=NULL,last_error=? WHERE event_id=?",
                )
                .bind(next_retry)
                .bind(error.to_string())
                .bind(&id)
                .execute(pool)
                .await?;
            } else {
                let delay = super::backoff_seconds(next_retry);
                sqlx::query(
                    "UPDATE sync_outbox SET retry_count=?,next_retry_at=datetime('now','+' || ? || ' seconds'),last_error=? WHERE event_id=?",
                )
                .bind(next_retry)
                .bind(delay)
                .bind(error.to_string())
                .bind(&id)
                .execute(pool)
                .await?;
            }
            failed_aggregates.insert(agg_raw);
            if first_err.is_none() {
                first_err = Some(error.into());
            }
            continue;
        }
        sqlx::query(
            "UPDATE sync_outbox SET status='SYNCED',synced_at=datetime('now'),next_retry_at=NULL,last_error=NULL WHERE event_id=?",
        )
        .bind(id)
        .execute(pool)
        .await?;
    }
    if let Some(err) = first_err {
        return Err(err);
    }
    Ok(())
}
type SyncResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
async fn rows(db: &mut sqlx::SqliteConnection, sql: &str) -> SyncResult<Vec<serde_json::Value>> {
    Ok(sqlx::query(sql)
        .fetch_all(db)
        .await?
        .into_iter()
        .map(crate::sqlite_sale::record)
        .collect::<Result<Vec<_>, _>>()?)
}
async fn cycle(
    pool: &SqlitePool,
    client: &DeviceClient,
    _last: &mut Option<serde_json::Value>,
) -> SyncResult<()> {
    let mut tx = pool.begin().await?;
    let Some(restaurant) = rows(&mut tx, "SELECT * FROM restaurants ORDER BY id LIMIT 1")
        .await?
        .pop()
    else {
        return Ok(());
    };
    let id = Uuid::parse_str(restaurant["id"].as_str().ok_or("Missing restaurant ID")?)?;
    let categories = rows(&mut tx, "SELECT * FROM menu_categories ORDER BY id").await?;
    let items = rows(&mut tx, "SELECT * FROM menu_items ORDER BY id").await?;
    let tables = rows(&mut tx, "SELECT * FROM tables ORDER BY id").await?;
    tx.commit().await?;
    let catalog_hash = super::fnv1a64(&serde_json::to_vec(&serde_json::json!([
        &restaurant,
        &categories,
        &items
    ]))?);
    let prev_catalog: Option<String> =
        sqlx::query_scalar("SELECT details FROM sync_checkpoints WHERE id='catalog_hash'")
            .fetch_optional(pool)
            .await?
            .flatten();
    if prev_catalog.as_deref() != Some(catalog_hash.as_str()) {
        client
            .post::<()>(&SyncRequest::Catalog {
                id,
                restaurant: restaurant.clone(),
                categories: categories.clone().into(),
                items: items.clone().into(),
            })
            .await?;
        sqlx::query(
            "INSERT INTO sync_checkpoints(id,last_synced_timestamp,status,details) \
             VALUES('catalog_hash',datetime('now'),'IDLE',?) \
             ON CONFLICT(id) DO UPDATE SET last_synced_timestamp=excluded.last_synced_timestamp,details=excluded.details",
        )
        .bind(&catalog_hash)
        .execute(pool)
        .await?;
    }
    let prev_tables_raw: Option<String> =
        sqlx::query_scalar("SELECT details FROM sync_checkpoints WHERE id='tables_hash'")
            .fetch_optional(pool)
            .await?
            .flatten();
    let prev_tables: std::collections::HashMap<String, String> = prev_tables_raw
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let mut next_tables = std::collections::HashMap::with_capacity(tables.len());
    for table in &tables {
        let tid = table["id"].as_str().ok_or("Invalid table ID")?;
        let thash = super::fnv1a64(&serde_json::to_vec(table)?);
        if prev_tables.get(tid) != Some(&thash) {
            client
                .post::<()>(&SyncRequest::Table {
                    id: Uuid::parse_str(tid)?,
                    table: Some(table.clone()),
                })
                .await?;
        }
        next_tables.insert(tid.to_string(), thash);
    }
    if next_tables != prev_tables {
        sqlx::query(
            "INSERT INTO sync_checkpoints(id,last_synced_timestamp,status,details) \
             VALUES('tables_hash',datetime('now'),'IDLE',?) \
             ON CONFLICT(id) DO UPDATE SET last_synced_timestamp=excluded.last_synced_timestamp,details=excluded.details",
        )
        .bind(serde_json::to_string(&next_tables)?)
        .execute(pool)
        .await?;
    }
    drop((restaurant, categories, items, tables));
    let flush_res = flush(pool, client).await;
    let tickets: Vec<crate::models::order::OrderWithItems> =
        client.post(&SyncRequest::Pending).await?;
    for ticket in tickets {
        let o = ticket.order;
        if o.restaurant_id != id || ticket.items.is_empty() {
            return Err("Invalid incoming ticket".into());
        }
        let order = o.id.to_string();
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        let known: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sync_inbox WHERE inbox_id=?)")
                .bind(&order)
                .fetch_one(&mut *tx)
                .await?;
        if !known {
            sqlx::query("INSERT INTO orders(id,restaurant_id,order_number,order_type,status,payment_status,table_id,customer_name,customer_phone_e164,subtotal_paise,discount_paise,tax_paise,total_amount_paise,notes,seating_session_id,service_charge_paise,round_off_paise,created_at) VALUES(?,?,?,?,?,'UNPAID',?,?,?,?,?,?,?,?,?,?,?,?)")
                .bind(&order).bind(id.to_string()).bind(o.order_number).bind(o.order_type).bind(o.status.to_uppercase()).bind(o.table_id.map(|v|v.to_string())).bind(o.customer_name).bind(o.customer_phone_e164).bind(o.subtotal_paise).bind(o.discount_paise).bind(o.tax_paise).bind(o.total_amount_paise).bind(o.notes).bind(o.seating_session_id.map(|v|v.to_string())).bind(o.service_charge_paise).bind(o.round_off_paise).bind(o.created_at.to_rfc3339()).execute(&mut *tx).await?;
            for line in ticket.items {
                sqlx::query("INSERT INTO order_items(id,order_id,menu_item_id,name,quantity,unit_price_paise,subtotal_paise,tax_paise,discount_paise,total_paise,item_total_paise,notes,status) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)").bind(line.id.to_string()).bind(&order).bind(line.menu_item_id.map(|v|v.to_string())).bind(line.item_name).bind(line.quantity).bind(line.unit_price_paise).bind(line.subtotal_paise).bind(line.tax_paise).bind(line.discount_paise).bind(line.total_paise).bind(line.total_paise).bind(line.notes).bind(line.status).execute(&mut *tx).await?;
            }
            sqlx::query("INSERT INTO sync_inbox(inbox_id,event_type,aggregate_id,payload,idempotency_key,status) VALUES(?,'ORDER_CREATED',?,'{}',?,'PROCESSED')").bind(&order).bind(&order).bind(&order).execute(&mut *tx).await?;
        }
        let notification = if known {
            None
        } else {
            Some(crate::sqlite_sale::snapshot(&mut tx, &id.to_string(), &order).await?)
        };
        tx.commit().await?;
        if let Some(order) = notification {
            crate::ws::broadcast_new_order(&order);
        }
        client
            .post::<()>(&SyncRequest::Acknowledge { id: o.id })
            .await?;
    }
    client
        .post::<()>(&SyncRequest::Heartbeat { restaurant_id: id })
        .await?;
    sqlx::query("INSERT INTO sync_checkpoints(id,last_synced_timestamp) VALUES('device_gateway',datetime('now')) ON CONFLICT(id) DO UPDATE SET last_synced_timestamp=excluded.last_synced_timestamp").execute(pool).await?;
    flush_res?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Json, Router};
    use serde_json::{json, Value};

    #[tokio::test]
    async fn booking_backfill_preserves_local_check_in_on_replay() -> SyncResult<()> {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await?;
        sqlx::migrate!("./migrations_sqlite").run(&pool).await?;
        let id = Uuid::new_v4();
        let now = chrono::Utc::now();
        let booking = json!({"id":id,"restaurant_id":Uuid::from_u128(1),"customer_name":"Test guest","customer_phone":"0000000000","guest_count":3,"reservation_time":now,"status":"CONFIRMED","created_at":now,"updated_at":now});
        let gateway = Router::new().route(
            "/device/sync",
            post(move |Json(req): Json<Value>| {
                assert_eq!(req["action"], "reservation_page");
                let response = json!([booking]);
                async move { Json(response) }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let client = DeviceClient::new(
            &format!("http://{}", listener.local_addr()?),
            "x".repeat(32),
        )?;
        let task = tokio::spawn(async move { axum::serve(listener, gateway).await.unwrap() });
        import_reservations(&pool, &client).await?;
        let changed =
            sqlx::query("UPDATE reservations SET status='seated' WHERE id=? AND guest_count=3")
                .bind(id.to_string())
                .execute(&pool)
                .await?;
        assert_eq!(changed.rows_affected(), 1);
        import_reservations(&pool, &client).await?;
        let statuses: Vec<String> =
            sqlx::query_scalar("SELECT status FROM reservations WHERE id=?")
                .bind(id.to_string())
                .fetch_all(&pool)
                .await?;
        assert_eq!(statuses, ["seated"]);
        task.abort();
        Ok(())
    }

    #[tokio::test]
    async fn gateway_replays_guest_ticket_without_duplicating_lines() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let id = Uuid::new_v4();
        let line = Uuid::new_v4();
        let now = chrono::Utc::now();
        let ticket = json!({"id":id,"restaurant_id":Uuid::from_u128(1),"order_number":"GUEST-1","order_type":"dine_in","status":"confirmed","payment_status":"pending","subtotal_paise":28000,"discount_paise":0,"tax_paise":1400,"service_charge_paise":0,"round_off_paise":0,"total_amount_paise":29400,"created_at":now,"updated_at":now,"legacy_unknown_timestamp":false,
        "items":[{"id":line,"order_id":id,"menu_item_id":"33333333-0000-0000-0000-000000000001","item_name":"Paneer Tikka","quantity":1,"unit_price_paise":28000,"subtotal_paise":28000,"tax_paise":0,"discount_paise":0,"total_paise":28000,"status":"confirmed","created_at":now}]});
        let gateway = Router::new().route(
            "/device/sync",
            post(move |Json(req): Json<Value>| {
                let ticket = ticket.clone();
                async move {
                    Json(if req["action"] == "pending" {
                        json!([ticket])
                    } else {
                        Value::Null
                    })
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, gateway).await.unwrap() });
        let client = DeviceClient::new(&url, "x".repeat(32)).unwrap();
        let mut last = None;
        for _ in 0..2 {
            cycle(&pool, &client, &mut last).await.unwrap();
        }
        let counts:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM orders),(SELECT count(*) FROM order_items),(SELECT count(*) FROM sync_inbox)").fetch_one(&pool).await.unwrap();
        assert_eq!(counts, (1, 1, 1));
        let entries: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM activity_history WHERE action='ORDER_CREATED' AND entity_id=?",
        )
        .bind(id.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(entries, 1);
        task.abort();
    }

    #[tokio::test]
    async fn outbox_backoff_and_failed_transition() -> SyncResult<()> {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await?;
        sqlx::migrate!("./migrations_sqlite").run(&pool).await?;
        let event_id = Uuid::new_v4().to_string();
        let agg_id = Uuid::new_v4().to_string();
        sqlx::query(
            "INSERT INTO sync_outbox(event_id,aggregate_type,aggregate_id,event_type,payload,idempotency_key) \
             VALUES(?,'order',?,'ORDER_CREATED','{}',?)",
        )
        .bind(&event_id)
        .bind(&agg_id)
        .bind(&event_id)
        .execute(&pool)
        .await?;

        let gateway = Router::new().route(
            "/device/sync",
            post(|| async { axum::http::StatusCode::INTERNAL_SERVER_ERROR }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let client = DeviceClient::new(
            &format!("http://{}", listener.local_addr()?),
            "x".repeat(32),
        )?;
        let task = tokio::spawn(async move { axum::serve(listener, gateway).await.unwrap() });

        // First failure sets retry_count=1 and next_retry_at in the future.
        assert!(flush(&pool, &client).await.is_err());
        let (status, retries, next_retry): (String, i64, Option<String>) = sqlx::query_as(
            "SELECT status,retry_count,next_retry_at FROM sync_outbox WHERE event_id=?",
        )
        .bind(&event_id)
        .fetch_one(&pool)
        .await?;
        assert_eq!(status, "PENDING");
        assert_eq!(retries, 1);
        assert!(next_retry.is_some());

        // Immediate second flush skips the event because next_retry_at has not elapsed.
        flush(&pool, &client).await?;
        let retries_after: i64 =
            sqlx::query_scalar("SELECT retry_count FROM sync_outbox WHERE event_id=?")
                .bind(&event_id)
                .fetch_one(&pool)
                .await?;
        assert_eq!(retries_after, 1);

        // At max retries (8), a failure transitions the event to terminal FAILED.
        sqlx::query(
            "UPDATE sync_outbox SET retry_count=?,next_retry_at=datetime('now','-1 second') WHERE event_id=?",
        )
        .bind(super::super::MAX_OUTBOX_RETRIES - 1)
        .bind(&event_id)
        .execute(&pool)
        .await?;
        assert!(flush(&pool, &client).await.is_err());
        let (status, retries, next_retry): (String, i64, Option<String>) = sqlx::query_as(
            "SELECT status,retry_count,next_retry_at FROM sync_outbox WHERE event_id=?",
        )
        .bind(&event_id)
        .fetch_one(&pool)
        .await?;
        assert_eq!(status, "FAILED");
        assert_eq!(retries, super::super::MAX_OUTBOX_RETRIES);
        assert!(next_retry.is_none());

        task.abort();
        Ok(())
    }

    #[tokio::test]
    async fn catalog_and_tables_checkpoint_skips_unchanged_across_restart() -> SyncResult<()> {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };

        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await?;
        sqlx::migrate!("./migrations_sqlite").run(&pool).await?;

        let catalog_hits = Arc::new(AtomicUsize::new(0));
        let table_hits = Arc::new(AtomicUsize::new(0));
        let ch = catalog_hits.clone();
        let th = table_hits.clone();
        let gateway = Router::new().route(
            "/device/sync",
            post(move |Json(req): Json<Value>| {
                let ch = ch.clone();
                let th = th.clone();
                async move {
                    match req["action"].as_str() {
                        Some("catalog") => {
                            ch.fetch_add(1, Ordering::SeqCst);
                            Json(Value::Null)
                        }
                        Some("table") => {
                            th.fetch_add(1, Ordering::SeqCst);
                            Json(Value::Null)
                        }
                        Some("pending") => Json(json!([])),
                        _ => Json(Value::Null),
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let client = DeviceClient::new(
            &format!("http://{}", listener.local_addr()?),
            "x".repeat(32),
        )?;
        let task = tokio::spawn(async move { axum::serve(listener, gateway).await.unwrap() });

        let mut last = None;
        cycle(&pool, &client, &mut last).await?;
        let first_catalog = catalog_hits.load(Ordering::SeqCst);
        let first_tables = table_hits.load(Ordering::SeqCst);
        assert_eq!(first_catalog, 1);
        assert!(first_tables >= 1);

        // Simulate restart (last = None): unchanged catalog & tables must not be re-uploaded.
        let mut restarted_last = None;
        cycle(&pool, &client, &mut restarted_last).await?;
        assert_eq!(catalog_hits.load(Ordering::SeqCst), first_catalog);
        assert_eq!(table_hits.load(Ordering::SeqCst), first_tables);

        // Modify a single table and verify only that table is uploaded on next cycle.
        sqlx::query("UPDATE tables SET capacity=capacity+1 WHERE id=(SELECT id FROM tables ORDER BY id LIMIT 1)")
            .execute(&pool)
            .await?;
        let mut third_last = None;
        cycle(&pool, &client, &mut third_last).await?;
        assert_eq!(catalog_hits.load(Ordering::SeqCst), first_catalog);
        assert_eq!(table_hits.load(Ordering::SeqCst), first_tables + 1);

        task.abort();
        Ok(())
    }
}
#[cfg(test)]
mod cloud_acceptance {
    use super::*;
    use serde_json::{json, Value};

    #[tokio::test]
    #[ignore = "requires POS_SQLITE_TEST_CLOUD_URL for a dedicated disposable Supabase-schema database"]
    async fn sqlite_shift_reconciles_on_postgres() -> SyncResult<()> {
        let cloud = sqlx::PgPool::connect(&std::env::var("POS_SQLITE_TEST_CLOUD_URL")?).await?;
        crate::migrations::migrate_cloud(&cloud).await?;
        let local = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await?;
        sqlx::migrate!("./migrations_sqlite").run(&local).await?;
        let secret = Uuid::new_v4().to_string();
        let gateway = super::super::device::router(cloud.clone(), secret.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let client = DeviceClient::new(&format!("http://{}", listener.local_addr()?), secret)?;
        let gateway_task =
            tokio::spawn(async move { axum::serve(listener, gateway).await.unwrap() });
        let till = crate::sqlite_staff::routes(local.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let api = format!("http://{}/api/v1", listener.local_addr()?);
        let till_task = tokio::spawn(async move { axum::serve(listener, till).await.unwrap() });
        let http = reqwest::Client::new();
        let auth: Value = http
            .post(format!("{api}/auth/setup"))
            .json(&json!({"login_id":"admin","password":"sqlite-qa-password"}))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let token = auth["data"]["token"].as_str().ok_or("no staff token")?;
        let order = Uuid::new_v4();
        let post = |path: String, body: Value| {
            http.post(format!("{api}/{path}"))
                .bearer_auth(token)
                .json(&body)
                .send()
        };
        let o:Value=post("orders".into(),json!({"id":order,"order_type":"takeaway","items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":1}]})).await?.error_for_status()?.json().await?;
        let full = o["data"]["total_amount_paise"].as_i64().ok_or("no total")?;
        let mut last = None;
        cycle(&local, &client, &mut last).await?;
        let splits: Value = post(format!("orders/{order}/split"), json!({"ways":2}))
            .await?
            .error_for_status()?
            .json()
            .await?;
        for (index, split) in splits["data"]
            .as_array()
            .ok_or("no split bills")?
            .iter()
            .enumerate()
        {
            post("payments".into(),json!({"order_id":order,"payment_method":"cash","amount_paise":split["amount_paise"],"split_bill_id":split["id"]})).await?.error_for_status()?;
            cycle(&local, &client, &mut last).await?;
            let status: String =
                sqlx::query_scalar("SELECT payment_status FROM orders WHERE id=$1")
                    .bind(order)
                    .fetch_one(&cloud)
                    .await?;
            assert_eq!(status, if index == 0 { "partial" } else { "paid" });
        }
        let r:Value=post(format!("orders/{order}/refund"),json!({"refund_amount_paise":full,"reason":"QA return","idempotency_key":Uuid::new_v4()})).await?.error_for_status()?.json().await?;
        http.put(format!(
            "{api}/refunds/{}/status",
            r["data"]["id"].as_str().unwrap()
        ))
        .bearer_auth(token)
        .json(&json!({"status":"completed"}))
        .send()
        .await?
        .error_for_status()?;
        cycle(&local, &client, &mut last).await?;
        let amounts:(i64,i64,String)=sqlx::query_as("SELECT (SELECT sum(amount_paise)::bigint FROM payments WHERE order_id=o.id),(SELECT sum(refund_amount_paise)::bigint FROM refunds WHERE order_id=o.id AND status='completed'),payment_status FROM orders o WHERE id=$1").bind(order).fetch_one(&cloud).await?;
        assert_eq!(amounts, (full, full, "refunded".into()));
        let pending: i64 =
            sqlx::query_scalar("SELECT count(*) FROM sync_outbox WHERE status='PENDING'")
                .fetch_one(&local)
                .await?;
        assert_eq!(pending, 0);
        till_task.abort();
        gateway_task.abort();
        Ok(())
    }
}

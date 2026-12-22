#[path = "sqlite_accounting.rs"]
mod accounting;
#[path = "sqlite_billing.rs"]
mod billing;
#[path = "sqlite_catalog.rs"]
mod catalog_admin;
#[path = "sqlite_coupons.rs"]
mod coupons;
#[path = "sqlite_floor.rs"]
mod floor;
#[path = "sqlite_guest_records.rs"]
mod guest_records;
#[path = "sqlite_inventory.rs"]
mod inventory;
#[path = "sqlite_reports.rs"]
mod reports;
#[path = "sqlite_team.rs"]
mod team;
use crate::{
    error::AppError,
    models::{billing::SettleOrderRequest, common::PaginatedResponse, order::CreateOrderRequest},
    services::order_service::OrderService,
    sqlite_staff::{authorize, identity, log_activity, StaffState},
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use sqlx::{sqlite::SqliteRow, Column, Row, SqliteConnection, TypeInfo, ValueRef};
use std::collections::HashMap;
use uuid::Uuid;

type Response = Result<Json<Value>, AppError>;
fn ok(data: Value) -> Response {
    Ok(Json(json!({"success":true,"data":data})))
}
fn bad(msg: &str) -> AppError {
    AppError::BadRequest(msg.into())
}
fn missing() -> AppError {
    AppError::NotFound("Order unavailable".into())
}
pub(crate) fn record(row: SqliteRow) -> Result<Value, AppError> {
    let mut obj = serde_json::Map::new();
    for (i, c) in row.columns().iter().enumerate() {
        let v = row.try_get_raw(i)?;
        let val = if v.is_null() {
            Value::Null
        } else {
            match v.type_info().name() {
                "INTEGER" if c.name().starts_with("is_") || c.name() == "ordering_enabled" => {
                    json!(row.try_get::<bool, _>(i)?)
                }
                "INTEGER" => json!(row.try_get::<i64, _>(i)?),
                "REAL" => json!(row.try_get::<f64, _>(i)?),
                _ => json!(row.try_get::<String, _>(i)?),
            }
        };
        obj.insert(c.name().into(), val);
    }
    Ok(Value::Object(obj))
}
pub(super) fn routes() -> Router<StaffState> {
    Router::new()
        .merge(guest_records::routes())
        .merge(team::routes())
        .route("/api/v1/activity-history", get(activity_history))
        .merge(floor::routes())
        .merge(inventory::routes())
        .merge(accounting::routes())
        .merge(coupons::routes())
        .route("/api/v1/dashboard/summary", get(reports::dashboard))
        .route("/api/v1/reports/period", get(reports::report))
        .route("/api/v1/reports/daily-closing", get(reports::daily_closing))
        .route("/api/v1/reports/pnl", get(reports::pnl))
        .route(
            "/api/v1/reports/staff-performance",
            get(reports::staff_performance),
        )
        .route(
            "/api/v1/menu/categories/:id",
            axum::routing::put(catalog_admin::edit_category).delete(catalog_admin::remove_category),
        )
        .route(
            "/api/v1/menu/items/:id",
            axum::routing::put(catalog_admin::edit_item).delete(catalog_admin::remove_item),
        )
        .route(
            "/api/v1/menu/items/:id/availability",
            axum::routing::put(catalog_admin::availability),
        )
        .route("/api/v1/orders", post(create).get(list))
        .route("/api/v1/orders/:id", get(detail))
        .route("/api/v1/orders/:id/items", axum::routing::put(edit_lines))
        .route(
            "/api/v1/orders/:id/status",
            axum::routing::put(order_status),
        )
        .route("/api/v1/orders/:id/settle", post(settle))
        .route(
            "/api/v1/orders/:id/split",
            post(billing::split).get(billing::order_splits),
        )
        .route("/api/v1/session-settle", post(settle_session))
        .route("/api/v1/session-split", post(billing::session_split))
        .route("/api/v1/split-bills", get(billing::splits))
        .route("/api/v1/payments", post(pay))
        .route("/api/v1/refunds", get(billing::list_refunds))
        .route("/api/v1/orders/:id/refund", post(billing::refund))
        .route(
            "/api/v1/refunds/:id/status",
            axum::routing::put(billing::decide),
        )
        .route("/api/v1/orders/:id/receipt", get(receipt))
        .route("/api/v1/restaurants", get(restaurant).put(team::settings))
        .route("/api/v1/menu/items", get(menu).post(catalog_admin::item))
        .route(
            "/api/v1/menu/categories",
            get(categories).post(catalog_admin::category),
        )
        .route("/api/v1/tables", get(tables).post(catalog_admin::table))
        .route(
            "/api/v1/tables/:id/status",
            axum::routing::put(table_status),
        )
        .route("/api/v1/sync/status", get(sync_status))
        .route("/api/v1/sync/retry", post(sync_retry))
        .route("/api/v1/backups", get(backup_list).post(backup_create))
        .route("/api/v1/backups/config", post(backup_config))
        .route("/api/v1/backups/verify", post(backup_verify))
        .route("/api/v1/backups/:name/download", get(backup_download))
        .route("/api/v1/backups/restore", post(backup_restore))
        .route("/api/v1/whatsapp/outbox", get(whatsapp_outbox_list))
        .route("/api/v1/whatsapp/outbox/retry", post(whatsapp_outbox_retry))
        .route("/api/v1/printers", get(printers_list))
        .route(
            "/api/v1/printers/config",
            get(printers_config_get).post(printers_config_set),
        )
        .route("/api/v1/printers/test", post(printers_test))
        .route("/api/v1/printers/queue", get(printers_queue_list))
        .route("/api/v1/printers/queue/retry", post(printers_queue_retry))
}
pub(crate) async fn restaurant_tax_rates(
    db: &mut SqliteConnection,
    rid: &str,
) -> Result<(f64, f64, f64, f64), sqlx::Error> {
    let (gst_rate, cgst_opt, sgst_opt, service): (f64, Option<f64>, Option<f64>, f64) =
        sqlx::query_as(
            "SELECT gst_rate, cgst_rate, sgst_rate, service_charge_rate FROM restaurants WHERE id=?",
        )
        .bind(rid)
        .fetch_one(db)
        .await?;
    let cgst = cgst_opt.unwrap_or(gst_rate / 2.0);
    let sgst = sgst_opt.unwrap_or(gst_rate / 2.0);
    let effective_gst = if cgst_opt.is_some() || sgst_opt.is_some() {
        cgst + sgst
    } else {
        gst_rate
    };
    Ok((effective_gst, cgst, sgst, service))
}

pub(crate) async fn snapshot(
    db: &mut SqliteConnection,
    rid: &str,
    id: &str,
) -> Result<Value, AppError> {
    let order = sqlx::query("SELECT * FROM orders WHERE restaurant_id=? AND id=?")
        .bind(rid)
        .bind(id)
        .fetch_optional(&mut *db)
        .await?
        .ok_or_else(missing)?;
    let (_, cgst_rate, sgst_rate, _) = restaurant_tax_rates(&mut *db, rid).await?;
    let items =
        sqlx::query("SELECT *,name AS item_name FROM order_items WHERE order_id=? ORDER BY rowid")
            .bind(id)
            .fetch_all(&mut *db)
            .await?
            .into_iter()
            .map(record)
            .collect::<Result<Vec<_>, _>>()?;
    let mut value = record(order)?;
    let tax_paise = value["tax_paise"].as_i64().unwrap_or(0);
    let rate_sum = cgst_rate + sgst_rate;
    let cgst_paise = if rate_sum > 0.0 {
        ((tax_paise as f64) * (cgst_rate / rate_sum)).round() as i64
    } else {
        tax_paise / 2
    };
    value["cgst_rate"] = json!(cgst_rate);
    value["sgst_rate"] = json!(sgst_rate);
    value["cgst_paise"] = json!(cgst_paise);
    value["sgst_paise"] = json!(tax_paise - cgst_paise);
    value["items"] = json!(items);
    Ok(value)
}
async fn detail(State(s): State<StaffState>, h: HeaderMap, Path(id): Path<String>) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let mut tx = s.pool.begin().await?;
    ok(snapshot(&mut tx, &rid, &id).await?)
}
async fn list(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(100)
        .clamp(1, 500);
    let page = q
        .get("page")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(1)
        .max(1);
    let status = q.get("status");
    let days = q.get("days").and_then(|v| v.parse::<i32>().ok());
    let mut tx = s.pool.begin().await?;
    let filter=" FROM orders WHERE restaurant_id=? AND (? IS NULL OR upper(status)=upper(?)) AND (? IS NULL OR julianday(created_at)>=julianday('now')-?)";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*){filter}"))
        .bind(&rid)
        .bind(status)
        .bind(status)
        .bind(days)
        .bind(days)
        .fetch_one(&mut *tx)
        .await?;
    let mut orders = sqlx::query(&format!(
        "SELECT *{filter} ORDER BY created_at DESC,rowid DESC LIMIT ? OFFSET ?"
    ))
    .bind(&rid)
    .bind(status)
    .bind(status)
    .bind(days)
    .bind(days)
    .bind(limit)
    .bind((page - 1).saturating_mul(limit))
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(record)
    .collect::<Result<Vec<_>, _>>()?;

    if orders.is_empty() {
        return ok(json!(PaginatedResponse::new(orders, total, page, limit)));
    }

    let (_, cgst_rate, sgst_rate, _) = restaurant_tax_rates(&mut *tx, &rid).await?;
    let placeholders = vec!["?"; orders.len()].join(",");
    let items_sql = format!(
        "SELECT *,name AS item_name FROM order_items WHERE order_id IN ({placeholders}) ORDER BY rowid"
    );
    let mut items_query = sqlx::query(&items_sql);
    for order in &orders {
        items_query = items_query.bind(order["id"].as_str().unwrap_or_default());
    }
    let mut items_by_order: HashMap<String, Vec<Value>> = HashMap::new();
    for row in items_query.fetch_all(&mut *tx).await? {
        let item = record(row)?;
        if let Some(oid) = item["order_id"].as_str() {
            items_by_order
                .entry(oid.to_string())
                .or_default()
                .push(item);
        }
    }

    let rate_sum = cgst_rate + sgst_rate;
    for value in &mut orders {
        let tax_paise = value["tax_paise"].as_i64().unwrap_or(0);
        let cgst_paise = if rate_sum > 0.0 {
            ((tax_paise as f64) * (cgst_rate / rate_sum)).round() as i64
        } else {
            tax_paise / 2
        };
        let oid = value["id"].as_str().unwrap_or_default().to_string();
        value["cgst_rate"] = json!(cgst_rate);
        value["sgst_rate"] = json!(sgst_rate);
        value["cgst_paise"] = json!(cgst_paise);
        value["sgst_paise"] = json!(tax_paise - cgst_paise);
        value["items"] = json!(items_by_order.remove(&oid).unwrap_or_default());
    }

    ok(json!(PaginatedResponse::new(orders, total, page, limit)))
}
async fn create(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<CreateOrderRequest>,
) -> Response {
    let (staff, _, _, rid) = identity(&s, &h).await?;
    let id = req.id.unwrap_or_else(Uuid::new_v4).to_string();
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM orders WHERE id=? AND restaurant_id=?)",
    )
    .bind(&id)
    .bind(&rid)
    .fetch_one(&mut *tx)
    .await?
    {
        return ok(snapshot(&mut tx, &rid, &id).await?);
    }
    let (subtotal, lines) = price_lines(&mut tx, &rid, req.items).await?;
    let (tax, _, _, service) = restaurant_tax_rates(&mut tx, &rid).await?;
    let phone = req.customer_phone.clone();
    let coupon = if let Some(code) = req.applied_coupon_code.as_deref() {
        Some(coupons::quote(&mut tx, &rid, code, subtotal, phone.as_deref(), Some(&id)).await?)
    } else {
        None
    };
    let discount = coupon
        .as_ref()
        .map(|(_, amount)| *amount)
        .unwrap_or(req.discount_paise.unwrap_or(0));
    if discount < 0 || discount > subtotal {
        return Err(bad("Invalid discount"));
    }
    let b = OrderService::calculate_bill(subtotal, discount, tax, service, true);
    let table = req.table_id.map(|u| u.to_string());
    // The persisted table owns the visit. A client may still have the previous
    // seating ID cached after the final tender closes the table.
    let session = if let Some(t) = &table {
        Some(sqlx::query_scalar::<_, String>(
            "UPDATE tables SET status='OCCUPIED',current_seating_session_id=COALESCE(CASE WHEN status='OCCUPIED' THEN current_seating_session_id END,?),active_order_id=? WHERE id=? AND restaurant_id=? RETURNING current_seating_session_id",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(&id)
        .bind(t)
        .bind(&rid)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| bad("Unknown table"))?)
    } else if let Some(sid) = req.seating_session_id.map(|u| u.to_string()) {
        let closed: bool = sqlx::query_scalar(
            "SELECT (EXISTS(SELECT 1 FROM session_settlements WHERE restaurant_id=?1 AND session_id=?2)
             OR EXISTS(SELECT 1 FROM orders WHERE restaurant_id=?1 AND seating_session_id=?2 AND payment_status IN ('PAID','REFUNDED')))
             AND NOT EXISTS(SELECT 1 FROM orders WHERE restaurant_id=?1 AND seating_session_id=?2 AND payment_status IN ('UNPAID','PARTIAL') AND status!='CANCELLED')",
        )
        .bind(&rid)
        .bind(&sid)
        .fetch_one(&mut *tx)
        .await?;
        if closed {
            return Err(bad("Session is already closed"));
        }
        Some(sid)
    } else {
        None
    };
    sqlx::query("INSERT INTO orders(id,restaurant_id,table_id,order_type,order_number,pickup_reference,customer_name,customer_phone_e164,status,subtotal_paise,tax_paise,service_charge_paise,round_off_paise,total_amount_paise,server_staff_id,seating_session_id,notes) VALUES(?,?,?,?,?,?,?,?,'ACCEPTED',?,?,?,?,?,?,?,?)").bind(&id).bind(&rid).bind(table).bind(req.order_type.to_uppercase()).bind(format!("ORD-{id}")).bind(req.pickup_reference).bind(req.customer_name).bind(req.customer_phone).bind(subtotal).bind(b.tax_paise).bind(b.service_charge_paise).bind(b.round_off_paise).bind(b.final_amount_paise).bind(staff).bind(session).bind(req.notes).execute(&mut *tx).await?;
    sqlx::query("UPDATE orders SET discount_paise=?,applied_coupon_code=? WHERE id=?")
        .bind(discount)
        .bind(req.applied_coupon_code.as_deref())
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    if let Some((c, d)) = coupon {
        coupons::save(&mut tx, &c, &id, phone.as_deref(), d).await?;
    }
    insert_lines(&mut tx, &id, lines).await?;
    let data = snapshot(&mut tx, &rid, &id).await?;
    let mut event = data.clone();
    event["items"] = data["items"].clone();
    event["order_type"] = json!(req.order_type.to_lowercase());
    event["status"] = json!("confirmed");
    event["payment_status"] = json!("pending");
    queue(&mut tx, "order", &id, "ORDER_CREATED", &event).await?;
    tx.commit().await?;
    crate::ws::broadcast_new_order(&data);
    ok(data)
}
async fn settle(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<SettleOrderRequest>,
) -> Response {
    settle_payment(s, h, id, req, None).await
}
async fn pay(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<crate::models::billing::CreatePaymentRequest>,
) -> Response {
    let order = req.order_id.to_string();
    let split = req.split_bill_id.map(|u| u.to_string());
    settle_payment(
        s,
        h,
        order,
        SettleOrderRequest {
            payment_method: req.payment_method,
            amount_paise: req.amount_paise,
            upi_transaction_ref: req.upi_transaction_ref,
            idempotency_key: req.idempotency_key,
            notes: req.notes,
            discount_paise: None,
            applied_coupon_code: None,
        },
        split,
    )
    .await
}
async fn settle_payment(
    s: StaffState,
    h: HeaderMap,
    id: String,
    req: SettleOrderRequest,
    split: Option<String>,
) -> Response {
    let (_, _, _, rid) = authorize(
        &s,
        &h,
        &["ADMIN", "MANAGER", "CASHIER"],
        Some("pos:bills:settle"),
    )
    .await?;
    if req.discount_paise.unwrap_or(0) > 0 {
        authorize(&s, &h, &["ADMIN", "MANAGER"], Some("pos:discounts:apply")).await?;
    }
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    let payment = record_payment(&mut tx, &rid, id, req, split, false).await?;
    tx.commit().await?;
    crate::sync::sqlite::table_committed();
    ok(payment)
}

#[derive(serde::Deserialize, serde::Serialize)]
struct SessionPayment {
    session_id: Uuid,
    payment_method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    coupon_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    discount_paise: Option<i64>,
    rounds: Vec<RoundPayment>,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct RoundPayment {
    order_id: Uuid,
    original_paise: i64,
    amount_paise: i64,
    discount_paise: Option<i64>,
}

async fn settle_session(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(mut req): Json<SessionPayment>,
) -> Response {
    let (_, _, _, rid) = authorize(
        &s,
        &h,
        &["ADMIN", "MANAGER", "CASHIER"],
        Some("pos:bills:settle"),
    )
    .await?;
    if req.discount_paise.unwrap_or(0) > 0
        || req.rounds.iter().any(|r| r.discount_paise.unwrap_or(0) > 0)
    {
        authorize(&s, &h, &["ADMIN", "MANAGER"], Some("pos:discounts:apply")).await?;
    }
    if !(2..=200).contains(&req.rounds.len()) {
        return Err(bad("Invalid session size"));
    }
    req.rounds.sort_by_key(|r| r.order_id);
    let session = req.session_id.to_string();
    let request = json!(req).to_string();
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    let previous: Option<(String, String)> = sqlx::query_as(
        "SELECT request,receipt FROM session_settlements WHERE restaurant_id=? AND session_id=?",
    )
    .bind(&rid)
    .bind(&session)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((original, receipt)) = previous {
        if original != request {
            return Err(bad("This session was already settled with different terms"));
        }
        return ok(serde_json::from_str(&receipt).map_err(|e| AppError::Internal(e.to_string()))?);
    }
    let active: Vec<(String, i64)> = sqlx::query_as(
        "SELECT id,total_amount_paise FROM orders WHERE restaurant_id=? AND seating_session_id=?
         AND payment_status IN ('UNPAID','PARTIAL') AND status <> 'CANCELLED' ORDER BY id",
    )
    .bind(&rid)
    .bind(&session)
    .fetch_all(&mut *tx)
    .await?;
    if active.len() != req.rounds.len()
        || active
            .iter()
            .zip(&req.rounds)
            .any(|((id, total), r)| *id != r.order_id.to_string() || *total != r.original_paise)
    {
        return Err(bad(
            "The session balance or rounds changed. Reopen the bill.",
        ));
    }
    let session_terms = req.coupon_code.is_some() || req.discount_paise.is_some();
    if session_terms {
        let mut rows = Vec::new();
        for round in &req.rounds {
            if round.discount_paise.is_some() {
                return Err(bad("Choose one session discount"));
            }
            let id = round.order_id.to_string();
            let row = snapshot(&mut tx, &rid, &id).await?;
            rows.push((id, row));
        }
        rows.sort_by_key(|(id, row)| {
            (
                row["created_at"].as_str().unwrap_or_default().to_owned(),
                id.clone(),
            )
        });
        billing::apply_session_terms(
            &mut tx,
            &rid,
            &rows,
            req.discount_paise,
            req.coupon_code.as_deref(),
        )
        .await?;
    }
    let mut orders = Vec::new();
    let mut total = 0i64;
    for round in req.rounds {
        let id = round.order_id.to_string();
        let terms = SettleOrderRequest {
            payment_method: req.payment_method.clone(),
            amount_paise: round.amount_paise,
            discount_paise: round.discount_paise,
            applied_coupon_code: None,
            notes: None,
            upi_transaction_ref: None,
            idempotency_key: None,
        };
        let payment = record_payment(&mut tx, &rid, id.clone(), terms, None, true).await?;
        total = total
            .checked_add(
                payment["amount_paise"]
                    .as_i64()
                    .ok_or_else(|| bad("Invalid payment"))?,
            )
            .ok_or_else(|| bad("Invalid total"))?;
        orders.push(snapshot(&mut tx, &rid, &id).await?);
    }
    let receipt = json!({"orders":orders,"total_paise":total});
    sqlx::query(
        "INSERT INTO session_settlements(restaurant_id,session_id,request,receipt) VALUES(?,?,?,?)",
    )
    .bind(&rid)
    .bind(session)
    .bind(request)
    .bind(receipt.to_string())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    crate::sync::sqlite::table_committed();
    ok(receipt)
}

async fn record_payment(
    db: &mut SqliteConnection,
    rid: &str,
    id: String,
    req: SettleOrderRequest,
    split: Option<String>,
    grouped: bool,
) -> Result<Value, AppError> {
    let method = req.payment_method.to_uppercase();
    if !matches!(method.as_str(), "CASH" | "UPI" | "CARD") || req.discount_paise.unwrap_or(0) < 0 {
        return Err(bad("Unsupported settlement terms"));
    }
    let key = req
        .idempotency_key
        .unwrap_or_else(|| format!("settle-{}", split.as_ref().unwrap_or(&id)));

    if let Some(row) =
        sqlx::query("SELECT * FROM payments WHERE restaurant_id=? AND idempotency_key=?")
            .bind(rid)
            .bind(&key)
            .fetch_optional(&mut *db)
            .await?
    {
        let data = record(row)?;
        if data["split_bill_id"] != json!(split)
            || data["order_id"] != id
            || data["amount_paise"] != req.amount_paise
            || data["payment_method"] != method
        {
            return Err(bad("Payment request already used"));
        }
        return Ok(data);
    }
    if req.discount_paise.is_some() || req.applied_coupon_code.is_some() {
        let (subtotal, already_split): (i64, bool) = sqlx::query_as(
            "SELECT subtotal_paise,is_split FROM orders WHERE id=? AND restaurant_id=? AND payment_status='UNPAID'",
        )
        .bind(&id)
        .bind(rid)
        .fetch_optional(&mut *db)
        .await?
        .ok_or_else(missing)?;
        let (tax, _, _, service) = restaurant_tax_rates(db, rid).await?;
        let customer_phone: Option<String> =
            sqlx::query_scalar("SELECT customer_phone_e164 FROM orders WHERE id=?")
                .bind(&id)
                .fetch_one(&mut *db)
                .await?;
        let discount = if let Some(code) = req.applied_coupon_code.as_deref() {
            let (c, d) = coupons::quote(
                db,
                rid,
                code,
                subtotal,
                customer_phone.as_deref(),
                Some(&id),
            )
            .await?;
            coupons::save(db, &c, &id, customer_phone.as_deref(), d).await?;
            d
        } else {
            sqlx::query("DELETE FROM coupon_redemptions WHERE order_id=?")
                .bind(&id)
                .execute(&mut *db)
                .await?;
            req.discount_paise.unwrap_or(0)
        };
        sqlx::query("UPDATE orders SET applied_coupon_code=? WHERE id=?")
            .bind(req.applied_coupon_code.as_deref())
            .bind(&id)
            .execute(&mut *db)
            .await?;
        if discount > subtotal || already_split {
            return Err(bad("Invalid discount"));
        }
        let bill = OrderService::calculate_bill(subtotal, discount, tax, service, true);
        sqlx::query("UPDATE orders SET discount_paise=?,tax_paise=?,round_off_paise=?,service_charge_paise=?,total_amount_paise=? WHERE id=?").bind(discount).bind(bill.tax_paise).bind(bill.round_off_paise).bind(bill.service_charge_paise).bind(bill.final_amount_paise).bind(&id).execute(&mut *db).await?;
    }
    let data = snapshot(db, rid, &id).await?;
    let o = &data;
    if o["status"] == "CANCELLED"
        || !(o["payment_status"] == "UNPAID" || o["payment_status"] == "PARTIAL")
    {
        return Err(bad("Order is closed"));
    }
    if grouped
        && (o["payment_status"] != "UNPAID"
            || !matches!(
                o["status"].as_str(),
                Some("PREPARING" | "IN_PREPARATION" | "READY" | "DISPATCHED" | "SERVED")
            ))
    {
        return Err(bad(
            "Send all unpaid rounds to the kitchen before settlement",
        ));
    }
    if !grouped && split.is_none() {
        let another: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM orders WHERE restaurant_id=? AND seating_session_id=? AND id<>? AND status<>'CANCELLED' AND payment_status IN ('UNPAID','PARTIAL'))")
            .bind(rid).bind(o["seating_session_id"].as_str()).bind(&id).fetch_one(&mut *db).await?;
        if another {
            return Err(bad(
                "Open the full session in Live Orders to settle all rounds",
            ));
        }
    }
    let expected = if let Some(sid) = &split {
        sqlx::query_scalar::<_,i64>("SELECT amount_paise FROM split_bills WHERE id=? AND order_id=? AND payment_status='unpaid'").bind(sid).bind(&id).fetch_optional(&mut *db).await?.ok_or_else(||bad("Split is unavailable"))?
    } else {
        if o["is_split"] == true || o["is_split"] == 1 {
            return Err(bad("Select a split to pay"));
        }
        o["total_amount_paise"]
            .as_i64()
            .ok_or_else(|| bad("Missing total"))?
    };
    if expected != req.amount_paise || expected <= 0 {
        return Err(bad("Order balance changed"));
    }
    let pay = Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO payments(id,restaurant_id,order_id,amount_paise,payment_method,idempotency_key,upi_transaction_ref) VALUES(?,?,?,?,?,?,?)").bind(&pay).bind(rid).bind(&id).bind(req.amount_paise).bind(&method).bind(key).bind(req.upi_transaction_ref).execute(&mut *db).await?;
    let now = chrono::Utc::now().to_rfc3339();
    if let Some(sid) = &split {
        sqlx::query("UPDATE payments SET split_bill_id=? WHERE id=?")
            .bind(sid)
            .bind(&pay)
            .execute(&mut *db)
            .await?;
        sqlx::query("UPDATE split_bills SET payment_status='paid',payment_method=?,payment_id=?,settled_at=?,updated_at=? WHERE id=?").bind(&method).bind(&pay).bind(&now).bind(&now).bind(sid).execute(&mut *db).await?;
    }
    let remaining: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM split_bills WHERE order_id=? AND payment_status='unpaid')",
    )
    .bind(&id)
    .fetch_one(&mut *db)
    .await?;
    let payment = record(
        sqlx::query("SELECT * FROM payments WHERE id=?")
            .bind(&pay)
            .fetch_one(&mut *db)
            .await?,
    )?;
    let mut event = payment.clone();
    event["settled_at"] = json!(now);
    event["status"] = json!("completed");
    event["partial"] = json!(remaining);
    event["bill"] = json!({"discount_paise":o["discount_paise"],"tax_paise":o["tax_paise"],"total_amount_paise":o["total_amount_paise"],"service_charge_paise":o["service_charge_paise"],"round_off_paise":o["round_off_paise"],"applied_coupon_code":o["applied_coupon_code"]});
    if remaining {
        queue(db, "payment", &pay, "PAYMENT_SETTLED", &event).await?;
        sqlx::query("UPDATE orders SET payment_status='PARTIAL',updated_at=? WHERE id=?")
            .bind(&now)
            .bind(&id)
            .execute(&mut *db)
            .await?;

        return Ok(payment);
    }
    let method = if split.is_some() {
        "SPLIT".to_string()
    } else {
        method
    };
    sqlx::query("UPDATE orders SET status='COMPLETED',payment_status='PAID',payment_method=?,settled_at=?,updated_at=? WHERE id=?").bind(&method).bind(&now).bind(&now).bind(&id).execute(&mut *db).await?;
    let restaurant = record(
        sqlx::query("SELECT name,gstin,fssai_license,address FROM restaurants WHERE id=?")
            .bind(rid)
            .fetch_one(&mut *db)
            .await?,
    )?;
    let table = o["table_id"].as_str();
    let number: Option<String> = sqlx::query_scalar("SELECT number FROM tables WHERE id=?")
        .bind(table)
        .fetch_optional(&mut *db)
        .await?;
    let receipt = json!({"restaurant_name":restaurant["name"],"gstin":restaurant["gstin"],"fssai_license":restaurant["fssai_license"],"address":restaurant["address"],"order_number":o["order_number"],"order_type":o["order_type"],"table_number":number,"customer_name":o["customer_name"],"customer_phone":o["customer_phone_e164"],"date":now,"items":data["items"],"subtotal_paise":o["subtotal_paise"],"discount_paise":o["discount_paise"],"tax_paise":o["tax_paise"],"service_charge_paise":o["service_charge_paise"],"round_off_paise":o["round_off_paise"],"final_amount_paise":o["total_amount_paise"],"payment_status":"PAID","payment_method":method});
    sqlx::query("INSERT INTO invoices(id,restaurant_id,order_id,invoice_number,subtotal_paise,tax_paise,discount_paise,round_off_paise,total_paise,receipt_json) SELECT ?,restaurant_id,id,order_number,subtotal_paise,tax_paise,discount_paise,round_off_paise,total_amount_paise,? FROM orders WHERE id=?").bind(Uuid::new_v4().to_string()).bind(receipt.to_string()).bind(&id).execute(&mut *db).await?;
    // Only the transaction releasing this visit may tell the cloud to close it.
    let released = sqlx::query(
        "UPDATE tables SET active_order_id=NULL,current_seating_session_id=NULL,
        assigned_staff_id=NULL,status='AVAILABLE'
        WHERE id=?1 AND current_seating_session_id IS ?2 AND restaurant_id=?3
        AND NOT EXISTS(SELECT 1 FROM orders WHERE table_id=?1 AND seating_session_id IS ?2
        AND payment_status IN ('UNPAID','PARTIAL') AND status!='CANCELLED')",
    )
    .bind(table)
    .bind(o["seating_session_id"].as_str())
    .bind(rid)
    .execute(&mut *db)
    .await?;
    if released.rows_affected() == 1 {
        event["closed_session_id"] = o["seating_session_id"].clone();
    }
    queue(db, "payment", &pay, "PAYMENT_SETTLED", &event).await?;

    Ok(payment)
}
async fn receipt(State(s): State<StaffState>, h: HeaderMap, Path(id): Path<String>) -> Response {
    let (actor_id, actor_label, actor_role, rid) = authorize(
        &s,
        &h,
        &["ADMIN", "MANAGER", "CASHIER"],
        Some("pos:bills:settle"),
    )
    .await?;
    let data:String=sqlx::query_scalar("SELECT receipt_json FROM invoices WHERE restaurant_id=? AND order_id=? AND receipt_json IS NOT NULL").bind(&rid).bind(&id).fetch_optional(&s.pool).await?.ok_or_else(missing)?;
    log_activity(
        &s.pool,
        &rid,
        "INVOICE_REPRINTED",
        "INVOICE",
        &id,
        &format!("Invoice receipt accessed/reprinted for order {id}"),
        Some(&actor_id),
        &actor_role,
        Some(&actor_label),
    )
    .await;
    ok(serde_json::from_str(&data).map_err(|e| AppError::Internal(e.to_string()))?)
}
async fn restaurant(State(s): State<StaffState>, h: HeaderMap) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    ok(record(
        sqlx::query("SELECT * FROM restaurants WHERE id=?")
            .bind(rid)
            .fetch_one(&s.pool)
            .await?,
    )?)
}
async fn catalog(s: StaffState, h: HeaderMap, sql: &str) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    ok(json!(sqlx::query(sql)
        .bind(rid)
        .fetch_all(&s.pool)
        .await?
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?))
}
async fn menu(State(s): State<StaffState>, h: HeaderMap) -> Response {
    catalog(
        s,
        h,
        "SELECT * FROM menu_items WHERE restaurant_id=? ORDER BY display_order,name",
    )
    .await
}
async fn categories(State(s): State<StaffState>, h: HeaderMap) -> Response {
    catalog(
        s,
        h,
        "SELECT * FROM menu_categories WHERE restaurant_id=? ORDER BY sort_order,name",
    )
    .await
}
async fn tables(State(s): State<StaffState>, h: HeaderMap) -> Response {
    catalog(
        s,
        h,
        "SELECT * FROM tables WHERE restaurant_id=? ORDER BY number",
    )
    .await
}

async fn queue(
    db: &mut SqliteConnection,
    aggregate: &str,
    id: &str,
    kind: &str,
    data: &Value,
) -> Result<(), AppError> {
    sqlx::query("INSERT INTO sync_outbox(event_id,aggregate_type,aggregate_id,event_type,payload,idempotency_key) VALUES(?,?,?,?,?,?)")
        .bind(Uuid::new_v4().to_string()).bind(aggregate).bind(id).bind(kind).bind(data.to_string()).bind(format!("{kind}-{id}")).execute(db).await?;
    Ok(())
}
async fn table_status(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<crate::models::table::UpdateTableStatusRequest>,
) -> Response {
    let (actor, label, role, rid) = identity(&s, &h).await?;
    let status = req.status.map(|v| v.to_uppercase());
    if status
        .as_ref()
        .is_some_and(|v| !matches!(v.as_str(), "AVAILABLE" | "OCCUPIED" | "DIRTY" | "RESERVED"))
    {
        return Err(bad("Invalid table status"));
    }
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    let before: (String, bool) =
        sqlx::query_as("SELECT status,ordering_enabled FROM tables WHERE id=? AND restaurant_id=?")
            .bind(&id)
            .bind(&rid)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| bad("Unknown table"))?;
    let row=sqlx::query("UPDATE tables SET status=COALESCE(?1,status),ordering_enabled=COALESCE(?2,ordering_enabled),current_seating_session_id=CASE WHEN ?1='OCCUPIED' THEN COALESCE(CASE WHEN status='OCCUPIED' THEN current_seating_session_id END,?3) WHEN ?1='AVAILABLE' THEN NULL ELSE current_seating_session_id END,active_order_id=CASE WHEN ?1='AVAILABLE' THEN NULL ELSE COALESCE(?4,active_order_id) END WHERE id=?5 AND restaurant_id=?6 RETURNING *")
        .bind(status).bind(req.ordering_enabled).bind(Uuid::new_v4().to_string()).bind(req.active_order_id.map(|v|v.to_string())).bind(&id).bind(&rid).fetch_optional(&mut *tx).await?.ok_or_else(||bad("Unknown table"))?;
    let updated = record(row)?;
    let after = updated["status"].as_str().unwrap_or_default();
    let enabled = updated["ordering_enabled"].as_bool().unwrap_or_default();
    if before.0 != after || before.1 != enabled {
        let notes = format!(
            "Table {}: {} to {}; ordering enabled {} to {}",
            updated["number"], before.0, after, before.1, enabled
        );
        sqlx::query("INSERT INTO activity_history(restaurant_id,action,entity_type,entity_id,notes,actor_id,actor_role,actor_label) VALUES(?,'TABLE_UPDATED','TABLE',?,?,?,?,?)")
            .bind(&rid).bind(&id).bind(notes).bind(actor).bind(role).bind(label).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    crate::sync::sqlite::table_committed();
    ok(updated)
}
async fn activity_history(State(s): State<StaffState>, h: HeaderMap) -> Response {
    let (_, _, role, rid) = identity(&s, &h).await?;
    if !matches!(role.to_uppercase().as_str(), "ADMIN" | "MANAGER") {
        return Err(AppError::Forbidden("Manager access required".into()));
    }
    let rows = sqlx::query("SELECT 'sqlite-' || id AS id, restaurant_id AS restaurantId, action,entity_type AS entityType,entity_id AS entityId,notes,actor_id AS actorId,actor_role AS actorRole,actor_label AS actorLabel,timestamp FROM activity_history WHERE restaurant_id=? ORDER BY id DESC LIMIT 200")
        .bind(rid).fetch_all(&s.pool).await?;
    ok(json!(rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?))
}
async fn sync_status(State(s): State<StaffState>, h: HeaderMap) -> Response {
    identity(&s, &h).await?;
    let row = sqlx::query(
        "SELECT \
         (SELECT last_synced_timestamp FROM sync_checkpoints WHERE id='device_gateway') AS last_success, \
         (SELECT count(*) FROM sync_outbox WHERE status='PENDING') AS pending, \
         (SELECT count(*) FROM sync_outbox WHERE status='FAILED') AS failed, \
         (SELECT min(created_at) FROM sync_outbox WHERE status='PENDING') AS oldest_pending, \
         EXISTS(SELECT 1 FROM sync_checkpoints WHERE id='device_gateway' AND last_synced_timestamp>=datetime('now','-35 seconds')) AS connected",
    )
    .fetch_one(&s.pool)
    .await?;
    let mut status = record(row)?;
    let connected = status["connected"] == 1;
    let pending = status["pending"].as_i64().unwrap_or(0);
    status["connected"] = json!(connected);
    status["online"] = json!(connected);
    status["syncing"] = json!(connected && pending > 0);
    Ok(Json(json!({
        "configured": std::env::var("DEVICE_SYNC_URL").is_ok() && std::env::var("DEVICE_SYNC_TOKEN").is_ok(),
        "sync": status
    })))
}

async fn sync_retry(State(s): State<StaffState>, h: HeaderMap) -> Response {
    let (_, _, role, _) = identity(&s, &h).await?;
    if !matches!(role.to_uppercase().as_str(), "ADMIN" | "MANAGER") {
        return Err(AppError::Forbidden("Manager access required".into()));
    }
    let res = sqlx::query(
        "UPDATE sync_outbox \
         SET status='PENDING', retry_count=0, next_retry_at=NULL, last_error=NULL \
         WHERE status='FAILED'",
    )
    .execute(&s.pool)
    .await?;
    crate::sync::sqlite::table_committed();
    ok(json!({ "reset": res.rows_affected() }))
}

async fn whatsapp_outbox_list(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let (_, _, _, rid) = authorize(&s, &h, &["ADMIN", "MANAGER"], None).await?;
    let status_filter = q
        .get("status")
        .map(|v| v.trim().to_uppercase())
        .filter(|v| !v.is_empty());
    let limit = q
        .get("limit")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(100)
        .clamp(1, 500);

    let items = if let Some(ref st) = status_filter {
        sqlx::query(
            "SELECT * FROM whatsapp_outbox WHERE restaurant_id = ? AND status = ? ORDER BY created_at DESC LIMIT ?",
        )
        .bind(&rid)
        .bind(st)
        .bind(limit)
        .fetch_all(&s.pool)
        .await?
    } else {
        sqlx::query(
            "SELECT * FROM whatsapp_outbox WHERE restaurant_id = ? ORDER BY created_at DESC LIMIT ?",
        )
        .bind(&rid)
        .bind(limit)
        .fetch_all(&s.pool)
        .await?
    }
    .into_iter()
    .map(record)
    .collect::<Result<Vec<_>, _>>()?;

    let summary_row = sqlx::query(
        "SELECT \
         coalesce(sum(CASE WHEN status='PENDING' THEN 1 ELSE 0 END), 0) AS pending, \
         coalesce(sum(CASE WHEN status='SENT' THEN 1 ELSE 0 END), 0) AS sent, \
         coalesce(sum(CASE WHEN status='FAILED' THEN 1 ELSE 0 END), 0) AS failed, \
         coalesce(sum(CASE WHEN status='SKIPPED' THEN 1 ELSE 0 END), 0) AS skipped \
         FROM whatsapp_outbox WHERE restaurant_id = ?",
    )
    .bind(&rid)
    .fetch_one(&s.pool)
    .await?;

    ok(json!({
        "items": items,
        "summary": record(summary_row)?
    }))
}

async fn whatsapp_outbox_retry(
    State(s): State<StaffState>,
    h: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let (_, _, _, rid) = authorize(&s, &h, &["ADMIN", "MANAGER"], None).await?;
    let target_id = if body.is_empty() {
        None
    } else {
        serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|v| v.get("id").and_then(|id| id.as_str()).map(str::to_string))
    };

    let res = if let Some(id) = target_id {
        sqlx::query(
            "UPDATE whatsapp_outbox \
             SET status='PENDING', retry_count=0, next_retry_at=NULL, last_error=NULL, \
                 updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') \
             WHERE restaurant_id=? AND id=? AND status='FAILED'",
        )
        .bind(&rid)
        .bind(id)
        .execute(&s.pool)
        .await?
    } else {
        sqlx::query(
            "UPDATE whatsapp_outbox \
             SET status='PENDING', retry_count=0, next_retry_at=NULL, last_error=NULL, \
                 updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') \
             WHERE restaurant_id=? AND status='FAILED'",
        )
        .bind(&rid)
        .execute(&s.pool)
        .await?
    };

    crate::services::WhatsAppService::wake_outbox_worker();
    ok(json!({ "reset": res.rows_affected() }))
}

async fn load_printer_config(pool: &sqlx::SqlitePool, rid: &str) -> Result<Value, AppError> {
    let row = sqlx::query(
        "SELECT restaurant_id, target, printer_name, network_address, paper_width_mm, \
                auto_print_kot, auto_print_invoice, updated_at \
         FROM printer_configs WHERE restaurant_id = ?",
    )
    .bind(rid)
    .fetch_optional(pool)
    .await?;
    if let Some(r) = row {
        let mut obj = record(r)?;
        obj["auto_print_kot"] = json!(obj["auto_print_kot"].as_i64().unwrap_or(0) != 0);
        obj["auto_print_invoice"] = json!(obj["auto_print_invoice"].as_i64().unwrap_or(0) != 0);
        Ok(obj)
    } else {
        Ok(json!({
            "restaurant_id": rid,
            "target": "WINDOWS",
            "printer_name": Value::Null,
            "network_address": Value::Null,
            "paper_width_mm": 80,
            "auto_print_kot": false,
            "auto_print_invoice": false,
            "updated_at": Value::Null,
        }))
    }
}

async fn printers_list(State(s): State<StaffState>, h: HeaderMap) -> Response {
    identity(&s, &h).await?;
    let printers = crate::printer::list_system_printers().await;
    ok(json!({ "printers": printers }))
}

async fn printers_config_get(State(s): State<StaffState>, h: HeaderMap) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    ok(load_printer_config(&s.pool, &rid).await?)
}

async fn printers_config_set(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let (actor_id, actor_label, actor_role, rid) =
        authorize(&s, &h, &["ADMIN", "MANAGER"], None).await?;
    let target = body
        .get("target")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_uppercase())
        .unwrap_or_else(|| "WINDOWS".to_string());
    if !matches!(target.as_str(), "WINDOWS" | "NETWORK") {
        return Err(bad("target must be WINDOWS or NETWORK"));
    }
    let paper_width_mm = body
        .get("paper_width_mm")
        .and_then(|v| v.as_i64())
        .unwrap_or(80);
    if !matches!(paper_width_mm, 58 | 80) {
        return Err(bad("paper_width_mm must be 58 or 80"));
    }
    let printer_name = body
        .get("printer_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let network_address = body
        .get("network_address")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let auto_print_kot = i64::from(
        body.get("auto_print_kot")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    );
    let auto_print_invoice = i64::from(
        body.get("auto_print_invoice")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    );

    sqlx::query(
        "INSERT INTO printer_configs \
         (restaurant_id, target, printer_name, network_address, paper_width_mm, auto_print_kot, auto_print_invoice, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, strftime('%Y-%m-%dT%H:%M:%fZ','now')) \
         ON CONFLICT(restaurant_id) DO UPDATE SET \
           target=excluded.target, \
           printer_name=excluded.printer_name, \
           network_address=excluded.network_address, \
           paper_width_mm=excluded.paper_width_mm, \
           auto_print_kot=excluded.auto_print_kot, \
           auto_print_invoice=excluded.auto_print_invoice, \
           updated_at=excluded.updated_at",
    )
    .bind(&rid)
    .bind(&target)
    .bind(&printer_name)
    .bind(&network_address)
    .bind(paper_width_mm)
    .bind(auto_print_kot)
    .bind(auto_print_invoice)
    .execute(&s.pool)
    .await?;

    log_activity(
        &s.pool,
        &rid,
        "PRINTER_CONFIG_UPDATED",
        "PRINTER",
        &rid,
        &format!("Printer config updated ({target}, {paper_width_mm}mm)"),
        Some(&actor_id),
        &actor_role,
        Some(&actor_label),
    )
    .await;

    ok(load_printer_config(&s.pool, &rid).await?)
}

async fn printers_test(
    State(s): State<StaffState>,
    h: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let payload: Value = if body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&body).map_err(|_| bad("Invalid JSON payload"))?
    };
    let cfg = load_printer_config(&s.pool, &rid).await?;
    let target = payload
        .get("target")
        .and_then(|v| v.as_str())
        .or_else(|| cfg["target"].as_str())
        .unwrap_or("WINDOWS")
        .to_uppercase();
    let printer_name = payload
        .get("printer_name")
        .and_then(|v| v.as_str())
        .or_else(|| cfg["printer_name"].as_str())
        .map(str::to_string);
    let network_address = payload
        .get("network_address")
        .and_then(|v| v.as_str())
        .or_else(|| cfg["network_address"].as_str())
        .map(str::to_string);
    let paper_width_mm = payload
        .get("paper_width_mm")
        .and_then(|v| v.as_i64())
        .or_else(|| cfg["paper_width_mm"].as_i64())
        .unwrap_or(80);

    let restaurant_name: String = sqlx::query_scalar("SELECT name FROM restaurants WHERE id = ?")
        .bind(&rid)
        .fetch_optional(&s.pool)
        .await?
        .unwrap_or_else(|| "Restaurant POS".to_string());
    let label = if target == "NETWORK" {
        network_address
            .as_deref()
            .unwrap_or("127.0.0.1:9100")
            .to_string()
    } else {
        printer_name
            .as_deref()
            .unwrap_or("Default Printer")
            .to_string()
    };

    let bytes = crate::printer::format_test_receipt(
        crate::printer::PaperWidth::from_mm(paper_width_mm),
        &restaurant_name,
        &label,
    );
    let b64 = crate::printer::base64_encode_simple(&bytes);
    let job_id = Uuid::new_v4().to_string();

    match crate::printer::print_raw_bytes(
        &target,
        printer_name.as_deref(),
        network_address.as_deref(),
        &bytes,
    )
    .await
    {
        Ok(written) => {
            sqlx::query(
                "INSERT INTO print_jobs \
                 (id, restaurant_id, job_type, paper_width_mm, target, printer_name, network_address, payload_base64, status, printed_at) \
                 VALUES (?, ?, 'TEST', ?, ?, ?, ?, ?, 'PRINTED', strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
            )
            .bind(&job_id)
            .bind(&rid)
            .bind(paper_width_mm)
            .bind(&target)
            .bind(&printer_name)
            .bind(&network_address)
            .bind(&b64)
            .execute(&s.pool)
            .await?;

            ok(json!({
                "printed": true,
                "job_id": job_id,
                "bytes_written": written,
            }))
        }
        Err(err) => {
            sqlx::query(
                "INSERT INTO print_jobs \
                 (id, restaurant_id, job_type, paper_width_mm, target, printer_name, network_address, payload_base64, status, last_error) \
                 VALUES (?, ?, 'TEST', ?, ?, ?, ?, ?, 'FAILED', ?)",
            )
            .bind(&job_id)
            .bind(&rid)
            .bind(paper_width_mm)
            .bind(&target)
            .bind(&printer_name)
            .bind(&network_address)
            .bind(&b64)
            .bind(&err)
            .execute(&s.pool)
            .await?;

            ok(json!({
                "printed": false,
                "queued": true,
                "job_id": job_id,
                "error": err,
            }))
        }
    }
}

async fn printers_queue_list(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let status_filter = q
        .get("status")
        .map(|v| v.trim().to_uppercase())
        .filter(|v| !v.is_empty());

    let items = if let Some(ref st) = status_filter {
        sqlx::query(
            "SELECT id, restaurant_id, job_type, reference_id, paper_width_mm, target, printer_name, \
                    network_address, status, retry_count, last_error, printed_at, created_at, updated_at \
             FROM print_jobs WHERE restaurant_id = ? AND status = ? ORDER BY created_at DESC LIMIT 100",
        )
        .bind(&rid)
        .bind(st)
        .fetch_all(&s.pool)
        .await?
    } else {
        sqlx::query(
            "SELECT id, restaurant_id, job_type, reference_id, paper_width_mm, target, printer_name, \
                    network_address, status, retry_count, last_error, printed_at, created_at, updated_at \
             FROM print_jobs WHERE restaurant_id = ? ORDER BY created_at DESC LIMIT 100",
        )
        .bind(&rid)
        .fetch_all(&s.pool)
        .await?
    }
    .into_iter()
    .map(record)
    .collect::<Result<Vec<_>, _>>()?;

    let summary_row = sqlx::query(
        "SELECT \
         coalesce(sum(CASE WHEN status='PENDING' THEN 1 ELSE 0 END), 0) AS pending, \
         coalesce(sum(CASE WHEN status='FAILED' THEN 1 ELSE 0 END), 0) AS failed, \
         coalesce(sum(CASE WHEN status='PRINTED' THEN 1 ELSE 0 END), 0) AS printed \
         FROM print_jobs WHERE restaurant_id = ?",
    )
    .bind(&rid)
    .fetch_one(&s.pool)
    .await?;

    ok(json!({
        "items": items,
        "summary": record(summary_row)?
    }))
}

async fn printers_queue_retry(
    State(s): State<StaffState>,
    h: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let (_, _, _, rid) = authorize(&s, &h, &["ADMIN", "MANAGER", "CASHIER"], None).await?;
    let target_id = if body.is_empty() {
        None
    } else {
        serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|v| v.get("id").and_then(|id| id.as_str()).map(str::to_string))
    };

    let jobs = if let Some(ref id) = target_id {
        sqlx::query(
            "SELECT id, target, printer_name, network_address, payload_base64 \
             FROM print_jobs WHERE restaurant_id = ? AND id = ? AND status IN ('FAILED', 'PENDING')",
        )
        .bind(&rid)
        .bind(id)
        .fetch_all(&s.pool)
        .await?
    } else {
        sqlx::query(
            "SELECT id, target, printer_name, network_address, payload_base64 \
             FROM print_jobs WHERE restaurant_id = ? AND status IN ('FAILED', 'PENDING') \
             ORDER BY created_at ASC LIMIT 25",
        )
        .bind(&rid)
        .fetch_all(&s.pool)
        .await?
    };

    let mut printed = 0usize;
    let mut failed = 0usize;
    for job in &jobs {
        let id: String = job.try_get("id")?;
        let target: String = job.try_get("target")?;
        let printer_name: Option<String> = job.try_get("printer_name")?;
        let network_address: Option<String> = job.try_get("network_address")?;
        let b64: String = job.try_get("payload_base64")?;

        let decoded = match crate::printer::base64_decode_simple(&b64) {
            Ok(b) => b,
            Err(err) => {
                failed += 1;
                sqlx::query(
                    "UPDATE print_jobs SET status='FAILED', retry_count=retry_count+1, last_error=?, updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?",
                )
                .bind(&err)
                .bind(&id)
                .execute(&s.pool)
                .await?;
                continue;
            }
        };

        match crate::printer::print_raw_bytes(
            &target,
            printer_name.as_deref(),
            network_address.as_deref(),
            &decoded,
        )
        .await
        {
            Ok(_) => {
                printed += 1;
                sqlx::query(
                    "UPDATE print_jobs SET status='PRINTED', printed_at=strftime('%Y-%m-%dT%H:%M:%fZ','now'), last_error=NULL, updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?",
                )
                .bind(&id)
                .execute(&s.pool)
                .await?;
            }
            Err(err) => {
                failed += 1;
                sqlx::query(
                    "UPDATE print_jobs SET status='FAILED', retry_count=retry_count+1, last_error=?, updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?",
                )
                .bind(&err)
                .bind(&id)
                .execute(&s.pool)
                .await?;
            }
        }
    }

    ok(json!({
        "attempted": jobs.len(),
        "printed": printed,
        "failed": failed,
    }))
}

async fn admin_data_dir(
    s: &StaffState,
    h: &HeaderMap,
) -> Result<(String, String, String, String, std::path::PathBuf), AppError> {
    let (actor_id, actor_label, actor_role, rid) = authorize(s, h, &["ADMIN"], None).await?;
    let rows = sqlx::query("PRAGMA database_list")
        .fetch_all(&s.pool)
        .await?;
    for row in rows {
        let name: String = row.try_get("name")?;
        if name == "main" {
            let file: String = row.try_get("file")?;
            if !file.is_empty() {
                if let Some(parent) = std::path::Path::new(&file).parent() {
                    return Ok((actor_id, actor_label, actor_role, rid, parent.to_path_buf()));
                }
            }
        }
    }
    Err(bad(
        "Backup is only supported for file-backed SQLite databases",
    ))
}

fn map_backup_err(err: crate::local_database::BackupError) -> AppError {
    use crate::local_database::BackupError;
    match err {
        BackupError::InvalidInput(msg) => AppError::BadRequest(msg),
        BackupError::NotFound(msg) => AppError::NotFound(msg),
        BackupError::Database(e) => AppError::Database(e),
        BackupError::Io(e) => AppError::Internal(e.to_string()),
        BackupError::Json(e) => AppError::Internal(e.to_string()),
    }
}

fn backup_config_json(
    cfg: &crate::local_database::BackupConfig,
    resolved: &std::path::Path,
) -> Value {
    json!({
        "destination_dir": cfg.destination_dir,
        "resolved_destination_dir": resolved.to_string_lossy(),
        "retention_count": cfg.retention_count,
        "auto_backup_enabled": cfg.auto_backup_enabled,
        "last_backup_at": cfg.last_backup_at,
        "last_backup_size_bytes": cfg.last_backup_size_bytes,
        "last_backup_status": cfg.last_backup_status,
        "last_backup_error": cfg.last_backup_error,
    })
}

fn parse_backup_source(
    h: &HeaderMap,
    body: axum::body::Bytes,
) -> Result<(Option<String>, Option<Vec<u8>>), AppError> {
    let is_octet = h
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| {
            ct.to_ascii_lowercase()
                .starts_with("application/octet-stream")
        })
        .unwrap_or(false);
    if is_octet {
        if body.is_empty() {
            return Err(bad("Empty backup payload"));
        }
        return Ok((None, Some(body.to_vec())));
    }
    let payload: Value =
        serde_json::from_slice(&body).map_err(|_| bad("Invalid JSON backup payload"))?;
    if let Some(b64) = payload
        .get("data_base64")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let raw_b64 = b64
            .split_once("base64,")
            .map(|(_, rest)| rest)
            .unwrap_or(b64);
        let decoded = crate::printer::base64_decode_simple(raw_b64).map_err(|e| bad(&e))?;
        return Ok((None, Some(decoded)));
    }
    if let Some(name) = payload
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok((Some(name.to_string()), None));
    }
    Err(bad("Provide 'name' or 'data_base64'"))
}

async fn backup_list(State(s): State<StaffState>, h: HeaderMap) -> Response {
    let (_, _, _, _, dir) = admin_data_dir(&s, &h).await?;
    let (cfg, resolved, backups) =
        crate::local_database::list_backups(&dir).map_err(map_backup_err)?;
    ok(json!({
        "config": backup_config_json(&cfg, &resolved),
        "backups": backups,
    }))
}

async fn backup_create(
    State(s): State<StaffState>,
    h: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let (actor_id, actor_label, actor_role, rid, dir) = admin_data_dir(&s, &h).await?;
    let reason = if body.is_empty() {
        "manual".to_string()
    } else {
        serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|v| v.get("reason").and_then(|r| r.as_str()).map(str::to_string))
            .unwrap_or_else(|| "manual".to_string())
    };
    let created = crate::local_database::create_backup(&s.pool, &dir, &reason)
        .await
        .map_err(map_backup_err)?;
    log_activity(
        &s.pool,
        &rid,
        "BACKUP_CREATED",
        "BACKUP",
        &created.name,
        &format!(
            "Created backup '{}' (reason: {}, {} bytes)",
            created.name, reason, created.size_bytes
        ),
        Some(&actor_id),
        &actor_role,
        Some(&actor_label),
    )
    .await;
    ok(json!(created))
}

async fn backup_config(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let (_, _, _, _, dir) = admin_data_dir(&s, &h).await?;
    let mut cfg = crate::local_database::load_config(&dir);
    if let Some(dest_val) = body.get("destination_dir") {
        if dest_val.is_null() {
            cfg.destination_dir = None;
        } else if let Some(dest_str) = dest_val.as_str() {
            cfg.destination_dir =
                crate::local_database::validate_destination_dir(&dir, Some(dest_str))
                    .map_err(map_backup_err)?;
        } else {
            return Err(bad("destination_dir must be a string or null"));
        }
    }
    if let Some(n) = body.get("retention_count").and_then(|v| v.as_u64()) {
        cfg.retention_count = (n as usize).clamp(1, 365);
    }
    if let Some(enabled) = body.get("auto_backup_enabled").and_then(|v| v.as_bool()) {
        cfg.auto_backup_enabled = enabled;
    }
    crate::local_database::save_config(&dir, &cfg).map_err(map_backup_err)?;
    let resolved = crate::local_database::resolve_backup_dir(&dir, &cfg).map_err(map_backup_err)?;
    ok(backup_config_json(&cfg, &resolved))
}

async fn backup_verify(
    State(s): State<StaffState>,
    h: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let (_, _, _, _, dir) = admin_data_dir(&s, &h).await?;
    let (name, bytes) = parse_backup_source(&h, body)?;
    if let Some(name) = name {
        let path =
            crate::local_database::resolve_backup_file(&dir, &name).map_err(map_backup_err)?;
        crate::local_database::verify_backup(&path)
            .await
            .map_err(map_backup_err)?;
    } else if let Some(bytes) = bytes {
        let tmp = dir.join(format!("verify-{}.sqlite3.tmp", Uuid::new_v4().simple()));
        std::fs::write(&tmp, &bytes).map_err(|e| AppError::Internal(e.to_string()))?;
        let res = crate::local_database::verify_backup(&tmp).await;
        let _ = std::fs::remove_file(&tmp);
        res.map_err(map_backup_err)?;
    }
    ok(json!({
        "valid": true,
        "integrity_check": "ok",
        "tables_verified": ["users", "orders"]
    }))
}

async fn backup_download(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(name): Path<String>,
) -> Result<axum::response::Response, AppError> {
    let (_, _, _, _, dir) = admin_data_dir(&s, &h).await?;
    let path = crate::local_database::resolve_backup_file(&dir, &name).map_err(map_backup_err)?;
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?;
    axum::response::Response::builder()
        .status(axum::http::StatusCode::OK)
        .header(axum::http::header::CONTENT_TYPE, "application/octet-stream")
        .header(
            axum::http::header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{name}\""),
        )
        .body(axum::body::Body::from(bytes))
        .map_err(|e| AppError::Internal(e.to_string()))
}

async fn backup_restore(
    State(s): State<StaffState>,
    h: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let (actor_id, actor_label, actor_role, rid, dir) = admin_data_dir(&s, &h).await?;
    let (name, bytes) = parse_backup_source(&h, body)?;
    let result = if let Some(ref name) = name {
        crate::local_database::restore_backup(
            &dir,
            crate::local_database::RestoreSource::Name(name),
        )
        .await
    } else if let Some(ref bytes) = bytes {
        crate::local_database::restore_backup(
            &dir,
            crate::local_database::RestoreSource::Bytes(bytes),
        )
        .await
    } else {
        return Err(bad("Provide 'name' or 'data_base64'"));
    }
    .map_err(map_backup_err)?;
    log_activity(
        &s.pool,
        &rid,
        "BACKUP_RESTORED",
        "BACKUP",
        name.as_deref().unwrap_or("uploaded-snapshot"),
        &format!(
            "Staged backup restore (safety backup: {})",
            result.safety_backup.as_deref().unwrap_or("none")
        ),
        Some(&actor_id),
        &actor_role,
        Some(&actor_label),
    )
    .await;
    ok(json!(result))
}

async fn order_status(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<crate::models::order::UpdateOrderStatusRequest>,
) -> Response {
    let (staff, _, role, rid) = identity(&s, &h).await?;
    let status = req.status.to_uppercase();
    if !matches!(
        status.as_str(),
        "CONFIRMED"
            | "ACCEPTED"
            | "PREPARING"
            | "IN_PREPARATION"
            | "READY"
            | "DISPATCHED"
            | "SERVED"
            | "CANCELLED"
    ) {
        return Err(bad("Unsupported kitchen status"));
    }
    if status == "CANCELLED" && !matches!(role.as_str(), "ADMIN" | "MANAGER") {
        return Err(AppError::Forbidden(
            "Manager required to cancel an order".into(),
        ));
    }
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    let current: String =
        sqlx::query_scalar("SELECT status FROM orders WHERE id=? AND restaurant_id=?")
            .bind(&id)
            .bind(&rid)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(missing)?;
    if current.eq_ignore_ascii_case(&status) {
        return ok(snapshot(&mut tx, &rid, &id).await?);
    }
    OrderService::validate_status_transition(&current, &status)?;
    let changed=sqlx::query("UPDATE orders SET status=?,updated_at=datetime('now') WHERE restaurant_id=? AND id=? AND payment_status='UNPAID' AND status!='CANCELLED'")
        .bind(&status).bind(&rid).bind(&id).execute(&mut *tx).await?;
    if changed.rows_affected() != 1 {
        return Err(bad("Order cannot change status"));
    }
    if matches!(
        status.as_str(),
        "CONFIRMED" | "PREPARING" | "IN_PREPARATION" | "READY" | "DISPATCHED" | "SERVED"
    ) {
        inventory::deduct_order_recipes(&mut tx, &rid, &id).await?;
    } else if status == "CANCELLED" {
        let return_stock = match (req.return_stock, req.wastage) {
            (Some(r), _) => r,
            (None, Some(w)) => !w,
            (None, None) => !matches!(
                current.to_uppercase().as_str(),
                "PREPARING" | "IN_PREPARATION" | "READY" | "DISPATCHED" | "SERVED"
            ),
        };
        inventory::cancel_order_inventory(
            &mut tx,
            &rid,
            &id,
            &staff,
            return_stock,
            req.notes.as_deref(),
        )
        .await?;
    }
    let event = Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO sync_outbox(event_id,aggregate_type,aggregate_id,event_type,payload,idempotency_key) VALUES(?,'order',?,'ORDER_STATUS_UPDATED',?,?)").bind(&event).bind(&id).bind(json!({"to_status":status.to_lowercase()}).to_string()).bind(&event).execute(&mut *tx).await?;
    let order = snapshot(&mut tx, &rid, &id).await?;
    tx.commit().await?;
    ok(order)
}

type PricedLine = (String, String, i64, i32, i64, Option<String>);
async fn price_lines(
    db: &mut SqliteConnection,
    rid: &str,
    items: Vec<crate::models::order::CreateOrderItemInput>,
) -> Result<(i64, Vec<PricedLine>), AppError> {
    if items.is_empty() {
        return Err(bad("Order must contain at least one item"));
    }
    let mut subtotal = 0i64;
    let mut lines = Vec::new();
    for item in items {
        let mid = item
            .menu_item_id
            .ok_or_else(|| bad("Select a catalog item"))?
            .to_string();
        let (name,price):(String,i64)=sqlx::query_as("SELECT name,price_paise FROM menu_items WHERE id=? AND restaurant_id=? AND is_available=1").bind(&mid).bind(rid).fetch_optional(&mut *db).await?.ok_or_else(||bad("Item unavailable"))?;
        if item.quantity <= 0 || price < 0 {
            return Err(bad("Invalid quantity or price"));
        }
        let amount = price
            .checked_mul(item.quantity.into())
            .ok_or_else(|| bad("Amount overflow"))?;
        subtotal = subtotal
            .checked_add(amount)
            .filter(|n| *n <= 100_000_000_000)
            .ok_or_else(|| bad("Order too large"))?;
        lines.push((mid, name, price, item.quantity, amount, item.notes));
    }
    Ok((subtotal, lines))
}
async fn insert_lines(
    db: &mut SqliteConnection,
    id: &str,
    lines: Vec<PricedLine>,
) -> Result<(), AppError> {
    for (mid, name, price, qty, amount, notes) in lines {
        sqlx::query("INSERT INTO order_items(id,order_id,menu_item_id,name,unit_price_paise,quantity,item_total_paise,subtotal_paise,total_paise,notes) VALUES(?,?,?,?,?,?,?,?,?,?)").bind(Uuid::new_v4().to_string()).bind(id).bind(mid).bind(name).bind(price).bind(qty).bind(amount).bind(amount).bind(amount).bind(notes).execute(&mut *db).await?;
    }
    Ok(())
}

async fn edit_lines(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<crate::models::order::UpdateOrderItemsRequest>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    let old = snapshot(&mut tx, &rid, &id).await?;
    if old["is_split"] == true || old["payment_status"] != "UNPAID" || old["status"] == "CANCELLED"
    {
        return Err(bad("Order is closed or split"));
    }
    if req
        .table_id
        .as_ref()
        .is_some_and(|t| old["table_id"] != t.to_string())
    {
        return Err(bad("Use the table transfer action to move an open ticket"));
    }
    let (subtotal, lines) = price_lines(&mut tx, &rid, req.items).await?;
    let phone = req
        .customer_phone
        .as_deref()
        .or(old["customer_phone_e164"].as_str());
    let discount = if let Some(code) = old["applied_coupon_code"].as_str() {
        let (c, d) = coupons::quote(&mut tx, &rid, code, subtotal, phone, Some(&id)).await?;
        coupons::save(&mut tx, &c, &id, phone, d).await?;
        d
    } else {
        old["discount_paise"].as_i64().unwrap_or(0).min(subtotal)
    };
    let (tax, _, _, service) = restaurant_tax_rates(&mut tx, &rid).await?;
    let b = OrderService::calculate_bill(subtotal, discount, tax, service, true);
    sqlx::query("UPDATE orders SET subtotal_paise=?,discount_paise=?,tax_paise=?,round_off_paise=?,service_charge_paise=?,total_amount_paise=?,notes=coalesce(?,notes),customer_name=coalesce(?,customer_name),customer_phone_e164=coalesce(?,customer_phone_e164),updated_at=CURRENT_TIMESTAMP WHERE id=?").bind(subtotal).bind(discount).bind(b.tax_paise).bind(b.round_off_paise).bind(b.service_charge_paise).bind(b.final_amount_paise).bind(req.notes).bind(req.customer_name).bind(phone).bind(&id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM order_items WHERE order_id=?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    insert_lines(&mut tx, &id, lines).await?;
    inventory::reconcile_order_edit(&mut tx, &rid, &id).await?;
    let o = snapshot(&mut tx, &rid, &id).await?;
    let event = Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO sync_outbox(event_id,aggregate_type,aggregate_id,event_type,payload,idempotency_key) VALUES(?1,'order',?2,'ORDER_LINES_UPDATED',?3,?1)").bind(event).bind(&id).bind(o.to_string()).execute(&mut *tx).await?;
    tx.commit().await?;
    ok(o)
}

#[cfg(test)]
mod sale_tests {
    use super::*;
    use crate::sqlite_staff::routes;
    use axum::{
        body::{to_bytes, Body},
        http::Request,
    };
    use tower::ServiceExt;

    async fn call(
        app: &Router,
        method: &str,
        path: &str,
        body: Value,
        token: &str,
    ) -> (u16, Value) {
        let req = Request::builder()
            .method(method)
            .uri(format!("/api/v1/{path}"))
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status().as_u16();
        let bytes = to_bytes(res.into_body(), 1000000).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    #[tokio::test]
    async fn item_split_covers_every_unit_and_preserves_rounding() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let app = routes(pool);
        let (_, auth) = call(
            &app,
            "POST",
            "auth/setup",
            json!({"login_id":"admin","password":"test-password-only"}),
            "",
        )
        .await;
        let token = auth["data"]["token"].as_str().unwrap();
        let (status,o)=call(&app,"POST","orders",json!({"order_type":"takeaway","items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":3}]}),token).await;
        assert_eq!(status, 200, "{o}");
        let path = format!("orders/{}/split", o["data"]["id"].as_str().unwrap());
        let item = &o["data"]["items"][0]["id"];
        let allocations = |second| json!({"split_type":"item","ways":2,"item_allocations":[{"split_number":1,"order_item_id":item,"quantity":1},{"split_number":2,"order_item_id":item,"quantity":second}]});
        assert_eq!(
            call(&app, "POST", &path, allocations(1), token).await.0,
            400
        );
        let (status, split) = call(&app, "POST", &path, allocations(2), token).await;
        assert_eq!(status, 200, "{split}");
        let bills = split["data"].as_array().unwrap();
        assert_eq!(bills[0]["split_type"], "item");
        let total = o["data"]["total_amount_paise"].as_i64().unwrap();
        assert_eq!(bills[0]["amount_paise"], total / 3);
        assert_eq!(bills[1]["amount_paise"], total - total / 3);
        assert_eq!(
            call(&app, "POST", &path, allocations(2), token).await,
            (200, split)
        );
    }
    #[tokio::test]
    async fn admin_shift_records_are_visible_in_reports() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let app = routes(pool);
        let (_, auth) = call(
            &app,
            "POST",
            "auth/setup",
            json!({"login_id":"admin","password":"test-password-only"}),
            "",
        )
        .await;
        let token = auth["data"]["token"].as_str().unwrap();
        let (status,inventory)=call(&app,"POST","inventory/items",json!({"name":"Rice","category":"Dry","unit_of_measure":"kg","initial_stock":5.0,"cost_per_unit_paise":4000}),token).await;
        assert_eq!(status, 200, "{inventory}");
        let waste = json!({"inventory_item_id":inventory["data"]["id"],"quantity":1.0,"unit_of_measure":"kg","reason":"Spilled","idempotency_key":"shift-waste"});
        let (status, w) = call(&app, "POST", "inventory/wastage", waste.clone(), token).await;
        assert_eq!(status, 200, "{w}");
        assert_eq!(
            call(&app, "POST", "inventory/wastage", waste, token).await,
            (200, w)
        );
        let (status,employee)=call(&app,"POST","restaurants/staff",json!({"name":"Ravi","login_id":"ravi","role":"CASHIER","password":"cashier-password","monthly_salary_paise":3100000}),token).await;
        assert_eq!(status, 200, "{employee}");
        assert_eq!(call(&app,"POST","restaurants/staff/attendance",json!({"staff_id":employee["data"]["id"],"attendance_date":"2026-12-01","status":"PRESENT"}),token).await.0,200);
        let (status, payroll) = call(
            &app,
            "GET",
            "restaurants/staff/performance?month=2026-12",
            Value::Null,
            token,
        )
        .await;
        assert_eq!(status, 200, "{payroll}");
        assert!(payroll["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["staff_name"] == "Ravi" && row["calculated_salary_paise"] == 100000));
        let (status, c) = call(
            &app,
            "POST",
            "customers",
            json!({"name":"Guest","phone":"9876543210"}),
            token,
        )
        .await;
        assert_eq!(status, 200, "{c}");
        assert_eq!(call(&app,"POST","reservations",json!({"customer_id":c["data"]["id"],"customer_name":"Guest","customer_phone":"9876543210","guest_count":2,"reservation_time":"2026-12-01T12:00:00Z"}),token).await.0,200);
        assert_eq!(
            call(
                &app,
                "POST",
                "feedback",
                json!({"rating":5,"comments":"Tea was good"}),
                token
            )
            .await
            .0,
            200
        );
        assert_eq!(call(&app,"POST","coupons",json!({"code":"TEN","discount_value":10,"discount_type":"percentage","one_time_per_customer":true}),token).await.0,200);
        let order = json!({"order_type":"takeaway","customer_phone":"9876543210","applied_coupon_code":"TEN","items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":1}]});
        let (status, o) = call(&app, "POST", "orders", order.clone(), token).await;
        assert_eq!(status, 200, "{o}");
        assert_eq!(o["data"]["discount_paise"], 2800);
        assert_eq!(call(&app, "POST", "orders", order, token).await.0, 400);
        let (status, d) = call(&app, "GET", "dashboard/summary", Value::Null, token).await;
        assert_eq!(status, 200, "{d}");
        assert_eq!(d["data"]["today"]["sales"]["total_discount_paise"], 2800);
        assert_eq!(d["data"]["today"]["inventory"]["wastage_cost_paise"], 4000);
    }
    #[tokio::test]
    async fn split_payments_and_refunds_preserve_the_balance() {
        for mode in ["equal", "custom", "item"] {
            check_split(mode).await;
        }
    }

    async fn check_split(mode: &str) {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let app = routes(pool.clone());
        let (_, auth) = call(
            &app,
            "POST",
            "auth/setup",
            json!({"login_id":"admin","password":"test-password-only"}),
            "",
        )
        .await;
        let token = auth["data"]["token"].as_str().unwrap();
        let (status, c) = call(
            &app,
            "POST",
            "menu/categories",
            json!({"name":"Tea drinks"}),
            token,
        )
        .await;
        assert_eq!(status, 200, "{c}");
        let (status, item) = call(
            &app,
            "POST",
            "menu/items",
            json!({"category_id":c["data"]["id"],"name":"Tea","base_price_paise":10000}),
            token,
        )
        .await;
        assert_eq!(status, 200, "{item}");
        let table = "11111111-0000-0000-0000-000000000001";
        let mut ticket = json!({"order_type":"dine_in","table_id":table,"items":[{"menu_item_id":item["data"]["id"],"quantity":1}]});
        let (status, o) = call(&app, "POST", "orders", ticket.clone(), token).await;
        assert_eq!(status, 200, "{o}");
        let id = o["data"]["id"].as_str().unwrap();
        let path = format!("orders/{id}");
        let (status, shares) = call(
            &app,
            "POST",
            &format!("{path}/split"),
            json!({"ways":2}),
            token,
        )
        .await;
        assert_eq!(status, 200, "{shares}");
        for (i, share) in shares["data"].as_array().unwrap().iter().enumerate() {
            let payload = json!({"order_id":id,"split_bill_id":share["id"],"payment_method":"cash","amount_paise":share["amount_paise"]});
            let (status, p) = call(&app, "POST", "payments", payload.clone(), token).await;
            assert_eq!(status, 200, "{p}");
            assert_eq!(
                call(&app, "POST", "payments", payload, token).await,
                (200, p)
            );
            let (status, r) =
                call(&app, "GET", &format!("{path}/receipt"), Value::Null, token).await;
            if i == 0 {
                assert_eq!(status, 404);
            } else {
                assert_eq!(status, 200);
                assert_eq!(
                    r["data"]["final_amount_paise"],
                    o["data"]["total_amount_paise"]
                );
            }
        }
        let previous_session = o["data"]["seating_session_id"].as_str().unwrap();
        ticket["seating_session_id"] = json!(previous_session);
        let (status, next) = call(&app, "POST", "orders", ticket.clone(), token).await;
        assert_eq!(status, 200, "{next}");
        let next_session = next["data"]["seating_session_id"].as_str().unwrap();
        assert_ne!(next_session, previous_session);
        let (status, round) = call(&app, "POST", "orders", ticket, token).await;
        assert_eq!(status, 200, "{round}");
        assert_eq!(round["data"]["seating_session_id"], next_session);
        let round_ids = [next["data"]["id"].clone(), round["data"]["id"].clone()];
        let (status,c)=call(&app,"POST","coupons",json!({"code":"TEA10","title":"Tea discount","discount_type":"fixed","discount_value":10.01,"min_order_amount_paise":15000}),token).await;
        assert_eq!(status, 200, "{c}");
        let split_request =
            json!({"order_ids":round_ids,"ways":2,"discount_paise":1001,"coupon_code":"TEA10"});
        assert_ne!(
            call(&app, "POST", "session-split", split_request.clone(), token)
                .await
                .0,
            200
        );
        for round_id in &round_ids {
            let path = format!("orders/{}/status", round_id.as_str().unwrap());
            let (status, body) =
                call(&app, "PUT", &path, json!({"status":"PREPARING"}), token).await;
            assert_eq!(status, 200, "{body}");
        }
        let stale = json!({"order_ids":[round_ids[0]],"ways":2});
        assert_eq!(
            call(&app, "POST", "session-split", stale, token).await.0,
            400
        );
        let mut split_request = split_request;
        let mut invalid = split_request.clone();
        invalid["amounts_paise"] = json!([10000, 9899]);
        assert_eq!(
            call(&app, "POST", "session-split", invalid, token).await.0,
            400
        );
        if mode == "custom" {
            split_request["amounts_paise"] = json!([12345, 7555]);
        }
        if mode == "item" {
            for (idx, key) in round_ids.iter().enumerate() {
                let lines: Vec<(String, i64)> =
                    sqlx::query_as("SELECT id,quantity FROM order_items WHERE order_id=?")
                        .bind(key.as_str().unwrap())
                        .fetch_all(&pool)
                        .await
                        .unwrap();
                split_request["item_allocations"][key.as_str().unwrap()]=json!(lines.into_iter().map(|(id,count)|json!({"split_number":idx+1,"order_item_id":id,"quantity":count})).collect::<Vec<_>>());
            }
        }
        let (status, bill) =
            call(&app, "POST", "session-split", split_request.clone(), token).await;
        if status == 200 && mode == "custom" {
            assert_eq!(
                bill["data"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| r["shares"][0]["amount_paise"].as_i64().unwrap())
                    .sum::<i64>(),
                12345
            );
        }
        assert_eq!(status, 200, "{bill}");
        assert_eq!(
            call(&app, "POST", "session-split", split_request, token)
                .await
                .0,
            200
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM coupon_redemptions")
                .fetch_one(&pool)
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            bill["data"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|r| r["shares"].as_array().unwrap())
                .map(|share| share["amount_paise"].as_i64().unwrap())
                .sum::<i64>(),
            19900
        );
        assert_eq!(status, 200, "{bill}");
        let rounds = bill["data"].as_array().unwrap();
        assert_eq!(rounds.len(), 2);
        assert_eq!(
            rounds
                .iter()
                .map(|r| r["order"]["discount_paise"].as_i64().unwrap())
                .sum::<i64>(),
            1001
        );
        for (idx, round) in rounds.iter().enumerate() {
            for share in round["shares"].as_array().unwrap() {
                let (status,payment)=call(&app,"POST","payments",json!({"order_id":round["order"]["id"],"split_bill_id":share["id"],"payment_method":if share["split_number"]==1 {"cash"} else {"upi"},"amount_paise":share["amount_paise"]}),token).await;
                assert_eq!(status, 200, "{payment}");
            }
            let state: String = sqlx::query_scalar("SELECT status FROM tables WHERE id=?")
                .bind(table)
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(state, if idx == 0 { "OCCUPIED" } else { "AVAILABLE" });
            let closed:i64=sqlx::query_scalar("SELECT count(*) FROM sync_outbox WHERE event_type='PAYMENT_SETTLED' AND json_extract(payload,'$.closed_session_id')=?")
                .bind(next_session).fetch_one(&pool).await.unwrap();
            assert_eq!(closed, idx as i64);
        }
        let (_,fresh)=call(&app,"POST","orders",json!({"order_type":"dine_in","table_id":table,"items":[{"menu_item_id":item["data"]["id"],"quantity":1}]}),token).await;
        assert_ne!(fresh["data"]["seating_session_id"], next_session);
        assert_eq!(fresh["data"]["payment_status"], "UNPAID");
        let amount = o["data"]["total_amount_paise"].clone();
        let request =
            json!({"refund_amount_paise":amount,"reason":"Returned","idempotency_key":"refund-1"});
        let (status, r) = call(
            &app,
            "POST",
            &format!("{path}/refund"),
            request.clone(),
            token,
        )
        .await;
        assert_eq!(status, 200, "{r}");
        assert_eq!(
            call(&app, "POST", &format!("{path}/refund"), request, token).await,
            (200, r.clone())
        );
        assert_eq!(
            call(
                &app,
                "POST",
                &format!("{path}/refund"),
                json!({"refund_amount_paise":1,"reason":"duplicate"}),
                token
            )
            .await
            .0,
            400
        );
        let invoice: String =
            sqlx::query_scalar("SELECT receipt_json FROM invoices WHERE order_id=?")
                .bind(o["data"]["id"].as_str().unwrap())
                .fetch_one(&pool)
                .await
                .unwrap();
        let url = format!("refunds/{}/status", r["data"]["id"].as_str().unwrap());
        assert_eq!(
            call(&app, "PUT", &url, json!({"status":"completed"}), token)
                .await
                .0,
            200
        );
        assert_eq!(
            call(&app, "GET", &path, Value::Null, token).await.1["data"]["payment_status"],
            "REFUNDED"
        );
        let counts:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM payments),(SELECT count(*) FROM invoices),(SELECT count(*) FROM refunds)").fetch_one(&pool).await.unwrap();
        assert_eq!(
            call(&app, "PUT", &url, json!({"status":"completed"}), token)
                .await
                .0,
            200
        );
        let audits: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM activity_history WHERE action='REFUND_DECIDED'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(audits, 1);
        let original: String =
            sqlx::query_scalar("SELECT receipt_json FROM invoices WHERE order_id=?")
                .bind(o["data"]["id"].as_str().unwrap())
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(original, invoice);
        // Each guest owns a whole round in item mode, so there are no zero-value payments.
        assert_eq!(counts, (if mode == "item" { 4 } else { 6 }, 3, 1));
    }

    #[tokio::test]
    async fn atomic_session_rejects_stale_rolls_back_and_replays() {
        check_session(false).await;
        check_session(true).await;
    }
    async fn check_session(with_coupon: bool) {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let app = routes(pool.clone());
        let (_, auth) = call(
            &app,
            "POST",
            "auth/setup",
            json!({"login_id":"admin","password":"test-password-only"}),
            "",
        )
        .await;
        let token = auth["data"]["token"].as_str().unwrap();
        let mut rounds = Vec::new();
        let mut session = Value::Null;
        for n in 1..=3 {
            let id = Uuid::from_u128(n).to_string();
            let ticket = json!({"id":id,"customer_name":"Session Test","customer_phone":"9876543210","order_type":"dine_in","table_id":"11111111-0000-0000-0000-000000000001","items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":1}]});
            let (status, o) = call(&app, "POST", "orders", ticket, token).await;
            assert_eq!(status, 200, "{o}");
            session = o["data"]["seating_session_id"].clone();
            let amount = &o["data"]["total_amount_paise"];
            rounds.push(json!({"order_id":id,"original_paise":amount,"amount_paise":amount}));
            assert_eq!(
                call(
                    &app,
                    "PUT",
                    &format!("orders/{id}/status"),
                    json!({"status":"PREPARING"}),
                    token
                )
                .await
                .0,
                200
            );
        }
        let mut request = json!({"session_id":session,"payment_method":"cash","rounds":rounds});
        if with_coupon {
            let (status,c)=call(&app,"POST","coupons",json!({"code":"SESSION10","title":"Session","discount_type":"percentage","discount_value":10,"min_order_amount_paise":80000}),token).await;
            assert_eq!(status, 200, "{c}");
            request["coupon_code"] = json!("SESSION10");
            request["discount_paise"] = json!(8400);
            for r in request["rounds"].as_array_mut().unwrap() {
                r["amount_paise"] = json!(26466);
            }
            request["rounds"][1]["amount_paise"] = json!(26467);
            request["rounds"][2]["amount_paise"] = json!(26467);
        }
        let mut stale = request.clone();
        stale["rounds"].as_array_mut().unwrap().pop();
        assert_eq!(
            call(&app, "POST", "session-settle", stale, token).await.0,
            400
        );
        let mut invalid = request.clone();
        invalid["rounds"][2]["amount_paise"] = json!(1);
        assert_eq!(
            call(&app, "POST", "session-settle", invalid, token).await.0,
            400
        );
        let counts="SELECT (SELECT count(*) FROM payments),(SELECT count(*) FROM invoices),(SELECT count(*) FROM orders WHERE payment_status='PAID')";
        assert_eq!(
            sqlx::query_as::<_, (i64, i64, i64)>(counts)
                .fetch_one(&pool)
                .await
                .unwrap(),
            (0, 0, 0)
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM coupon_redemptions")
                .fetch_one(&pool)
                .await
                .unwrap(),
            0
        );
        if with_coupon {
            let mut tampered = request.clone();
            tampered["discount_paise"] = json!(8401);
            assert_eq!(
                call(&app, "POST", "session-settle", tampered, token)
                    .await
                    .0,
                400
            );
        }
        let result = call(&app, "POST", "session-settle", request.clone(), token).await;
        assert_eq!(result.0, 200, "{}", result.1);
        if with_coupon {
            assert_eq!(result.1["data"]["total_paise"], 79400);
            assert_eq!(
                sqlx::query_as::<_, (i64, i64)>(
                    "SELECT count(*),sum(discount_applied_paise) FROM coupon_redemptions"
                )
                .fetch_one(&pool)
                .await
                .unwrap(),
                (1, 8400)
            );
        }
        assert_eq!(
            call(&app, "POST", "session-settle", request, token).await,
            result
        );
        assert_eq!(
            sqlx::query_as::<_, (i64, i64, i64)>(counts)
                .fetch_one(&pool)
                .await
                .unwrap(),
            (3, 3, 3)
        );
        let total = result.1["data"]["total_paise"].as_i64().unwrap();
        let totals:(i64,i64,i64)=sqlx::query_as("SELECT visit_count,total_spend_paise,loyalty_points FROM customers WHERE phone LIKE '%9876543210'").fetch_one(&pool).await.unwrap();
        assert_eq!(totals, (1, total, total / 1000));
        let releases: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sync_outbox WHERE json_extract(payload,'$.closed_session_id')=?",
        )
        .bind(session.as_str().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(releases, 1);
    }

    #[tokio::test]
    async fn split_acceptance_survives_restart() {
        let dir = std::env::temp_dir().join(format!("acceptance-{}", Uuid::new_v4()));
        let pool = crate::local_database::open(&dir).await.unwrap();
        let app = routes(pool.clone());
        let credentials = json!({"login_id":"admin","password":"test-password-only"});
        let (_, auth) = call(&app, "POST", "auth/setup", credentials.clone(), "").await;
        let token = auth["data"]["token"].as_str().unwrap();
        let mut ids = Vec::new();
        for _ in 0..2 {
            let (status,o)=call(&app,"POST","orders",json!({"order_type":"dine_in","table_id":"11111111-0000-0000-0000-000000000001","items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":1}]}),token).await;
            assert_eq!(status, 200, "{o}");
            let id = o["data"]["id"].as_str().unwrap().to_string();
            let (status, body) = call(
                &app,
                "PUT",
                &format!("orders/{id}/status"),
                json!({"status":"PREPARING"}),
                token,
            )
            .await;
            assert_eq!(status, 200, "{body}");
            ids.push(id);
        }
        // Use two rounded totals whose independent division would give unequal remainders.
        for id in &ids {
            sqlx::query("UPDATE orders SET total_amount_paise=50000 WHERE id=?")
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
        }
        let (status, response) = call(
            &app,
            "POST",
            "session-split",
            json!({"order_ids":ids,"ways":3}),
            token,
        )
        .await;
        assert_eq!(status, 200, "{response}");
        let rows = response["data"].as_array().unwrap();
        let sums: Vec<i64> = (1..=3)
            .map(|n| {
                rows.iter()
                    .flat_map(|r| r["shares"].as_array().unwrap())
                    .filter(|s| s["split_number"] == n)
                    .map(|s| s["amount_paise"].as_i64().unwrap())
                    .sum()
            })
            .collect();
        assert_eq!(sums, vec![33334, 33333, 33333]);
        let mut retries = Vec::new();
        let mut last = Vec::new();
        for row in rows {
            for share in row["shares"].as_array().unwrap() {
                let payment = json!({"order_id":row["order"]["id"],"split_bill_id":share["id"],"amount_paise":share["amount_paise"],"payment_method":"cash","idempotency_key":format!("accept-{}",share["id"])});
                if share["split_number"] == 3 {
                    last.push(payment);
                    continue;
                }
                let result = call(&app, "POST", "payments", payment.clone(), token).await;
                assert_eq!(result.0, 200, "{}", result.1);
                retries.push((payment, result));
            }
        }
        let state: String = sqlx::query_scalar(
            "SELECT status FROM tables WHERE id='11111111-0000-0000-0000-000000000001'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(state, "OCCUPIED");
        drop(app);
        pool.close().await;
        let pool = crate::local_database::open(&dir).await.unwrap();
        let app = routes(pool.clone());
        let (_, auth) = call(&app, "POST", "auth/login", credentials, "").await;
        let token = auth["data"]["token"].as_str().unwrap();
        for (payment, result) in retries {
            assert_eq!(call(&app, "POST", "payments", payment, token).await, result);
        }
        let unpaid: i64 = sqlx::query_scalar(
            "SELECT sum(amount_paise) FROM split_bills WHERE payment_status='unpaid'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(unpaid, 33333);
        for payment in last {
            let r = call(&app, "POST", "payments", payment, token).await;
            assert_eq!(r.0, 200, "{}", r.1);
        }
        let state:(String,Option<String>)=sqlx::query_as("SELECT status,current_seating_session_id FROM tables WHERE id='11111111-0000-0000-0000-000000000001'").fetch_one(&pool).await.unwrap();
        assert_eq!(state, ("AVAILABLE".into(), None));
        let collected: i64 = sqlx::query_scalar("SELECT sum(amount_paise) FROM payments")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(collected, 100000);
        drop(app);
        pool.close().await;
        crate::local_database::remove_test_database(&dir).await;
    }

    #[tokio::test]
    async fn sale_and_retry_across_restart() {
        let dir = std::env::temp_dir().join(format!("sqlite-sale-{}", Uuid::new_v4()));
        let pool = crate::local_database::open(&dir).await.unwrap();
        let app = routes(pool.clone());
        let credentials = json!({"login_id":"admin","password":"test-password-only"});
        let (status, auth) = call(&app, "POST", "auth/setup", credentials.clone(), "").await;
        assert_eq!(status, 200, "{auth}");
        let token = auth["data"]["token"].as_str().unwrap();
        let id = Uuid::new_v4().to_string();
        let order = json!({"id":id,"order_type":"dine_in","table_id":"11111111-0000-0000-0000-000000000001","items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","item_name":"Dish","quantity":1,"unit_price_paise":1}]});
        let (status, o) = call(&app, "POST", "orders", order, token).await;
        assert_eq!(status, 200, "{o}");
        assert_eq!(o["data"]["subtotal_paise"], 28000);
        let total = &o["data"]["total_amount_paise"];
        let payment = json!({"amount_paise":total,"payment_method":"cash","idempotency_key":"one"});
        let path = format!("orders/{id}/settle");
        let (status, p) = call(&app, "POST", &path, payment.clone(), token).await;
        assert_eq!(status, 200, "{p}");
        drop(app);
        pool.close().await;
        let pool = crate::local_database::open(&dir).await.unwrap();
        let app = routes(pool.clone());
        let (_, auth) = call(&app, "POST", "auth/login", credentials, "").await;
        let token = auth["data"]["token"].as_str().unwrap();
        assert_eq!(call(&app, "POST", &path, payment, token).await, (200, p));
        let (status, r) = call(
            &app,
            "GET",
            &format!("orders/{id}/receipt"),
            Value::Null,
            token,
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(&r["data"]["final_amount_paise"], total);
        let counts:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM payments),(SELECT count(*) FROM invoices),(SELECT count(*) FROM sync_outbox)").fetch_one(&pool).await.unwrap();
        assert_eq!(counts, (1, 1, 2));
        drop(app);
        pool.close().await;
        crate::local_database::remove_test_database(&dir).await;
    }

    #[tokio::test]
    async fn closed_session_rejects_orders_and_full_refund_reconciles_reports() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let app = routes(pool.clone());
        let (_, auth) = call(
            &app,
            "POST",
            "auth/setup",
            json!({"login_id":"admin","password":"test-password-only"}),
            "",
        )
        .await;
        let token = auth["data"]["token"].as_str().unwrap();
        let (status, o) = call(
            &app,
            "POST",
            "orders",
            json!({"order_type":"dine_in","table_id":"11111111-0000-0000-0000-000000000001","customer_name":"Guest","customer_phone":"9876543210","items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":1}]}),
            token,
        )
        .await;
        assert_eq!(status, 200, "{o}");
        let id = o["data"]["id"].as_str().unwrap();
        let session = o["data"]["seating_session_id"].as_str().unwrap();
        let total = o["data"]["total_amount_paise"].as_i64().unwrap();
        assert_eq!(
            call(
                &app,
                "POST",
                &format!("orders/{id}/settle"),
                json!({"amount_paise":total,"payment_method":"cash"}),
                token,
            )
            .await
            .0,
            200
        );
        // Closed session without table_id must reject new orders.
        assert_eq!(
            call(
                &app,
                "POST",
                "orders",
                json!({"order_type":"dine_in","seating_session_id":session,"items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":1}]}),
                token,
            )
            .await
            .0,
            400
        );
        // Full refund reconciles order status, customer spend/points, and reports.
        let (status, r) = call(
            &app,
            "POST",
            &format!("orders/{id}/refund"),
            json!({"refund_amount_paise":total,"reason":"Full refund test","idempotency_key":"full-ref-1"}),
            token,
        )
        .await;
        assert_eq!(status, 200, "{r}");
        let rid = r["data"]["id"].as_str().unwrap();
        assert_eq!(
            call(
                &app,
                "PUT",
                &format!("refunds/{rid}/status"),
                json!({"status":"completed"}),
                token,
            )
            .await
            .0,
            200
        );
        let (status, summary) = call(&app, "GET", "dashboard/summary", Value::Null, token).await;
        assert_eq!(status, 200, "{summary}");
        assert_eq!(
            summary["data"]["today"]["refunds"]["total_refunds_paise"],
            total
        );
        assert_eq!(summary["data"]["today"]["net_collections_paise"], 0);
        assert_eq!(
            summary["data"]["today"]["receivables"]["total_receivables_paise"],
            0
        );
        let customer: (i64, i64) = sqlx::query_as(
            "SELECT total_spend_paise,loyalty_points FROM customers WHERE phone LIKE '%9876543210'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(customer, (0, 0));
    }

    #[tokio::test]
    async fn sync_status_and_manual_retry_reset() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let app = routes(pool.clone());
        let (_, auth) = call(
            &app,
            "POST",
            "auth/setup",
            json!({"login_id":"admin","password":"sync-test-password"}),
            "",
        )
        .await;
        let admin_token = auth["data"]["token"].as_str().unwrap();

        // Create a waiter to verify RBAC on POST /api/v1/sync/retry.
        let (status, created) = call(
            &app,
            "POST",
            "restaurants/staff",
            json!({"name":"Waiter One","role":"WAITER","login_id":"waiter1","password":"waiter-password"}),
            admin_token,
        )
        .await;
        assert_eq!(status, 200, "{created}");
        let (status, waiter_auth) = call(
            &app,
            "POST",
            "auth/login",
            json!({"login_id":"waiter1","password":"waiter-password"}),
            "",
        )
        .await;
        assert_eq!(status, 200, "{waiter_auth}");
        let waiter_token = waiter_auth["data"]["token"].as_str().unwrap();

        sqlx::query(
            "INSERT INTO sync_checkpoints(id,last_synced_timestamp,status) \
             VALUES('device_gateway',datetime('now'),'IDLE')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO sync_outbox(event_id,aggregate_type,aggregate_id,event_type,payload,idempotency_key,status,retry_count,next_retry_at,last_error) \
             VALUES('11111111-1111-1111-1111-111111111111','order','11111111-1111-1111-1111-111111111111','ORDER_CREATED','{}','k1','PENDING',1,datetime('now','+10 seconds'),'err1'), \
                   ('22222222-2222-2222-2222-222222222222','order','22222222-2222-2222-2222-222222222222','ORDER_CREATED','{}','k2','FAILED',8,NULL,'err2')",
        )
        .execute(&pool)
        .await
        .unwrap();

        let (status, res) = call(&app, "GET", "sync/status", Value::Null, admin_token).await;
        assert_eq!(status, 200, "{res}");
        assert_eq!(res["sync"]["pending"], 1);
        assert_eq!(res["sync"]["failed"], 1);
        assert_eq!(res["sync"]["connected"], true);
        assert_eq!(res["sync"]["syncing"], true);
        assert!(res["sync"]["last_success"].is_string());
        assert!(res["sync"]["oldest_pending"].is_string());

        // Non-manager cannot trigger manual retry.
        let (status, _) = call(&app, "POST", "sync/retry", Value::Null, waiter_token).await;
        assert_eq!(status, 403);

        // Manager/Admin resets FAILED rows back to PENDING with next_retry_at = NULL.
        let (status, retry_res) = call(&app, "POST", "sync/retry", Value::Null, admin_token).await;
        assert_eq!(status, 200, "{retry_res}");
        assert_eq!(retry_res["data"]["reset"], 1);

        let row: (String, i64, Option<String>, Option<String>) = sqlx::query_as(
            "SELECT status,retry_count,next_retry_at,last_error FROM sync_outbox WHERE event_id='22222222-2222-2222-2222-222222222222'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(row, ("PENDING".into(), 0, None, None));

        let (status, after) = call(&app, "GET", "sync/status", Value::Null, admin_token).await;
        assert_eq!(status, 200, "{after}");
        assert_eq!(after["sync"]["pending"], 2);
        assert_eq!(after["sync"]["failed"], 0);
    }

    #[tokio::test]
    async fn backup_routes_enforce_admin_and_round_trip() {
        let dir = std::env::temp_dir().join(format!("backup-routes-{}", Uuid::new_v4()));
        let pool = crate::local_database::open(&dir).await.unwrap();
        let app = routes(pool.clone());

        let (_, auth) = call(
            &app,
            "POST",
            "auth/setup",
            json!({"login_id":"admin","password":"test-password-only"}),
            "",
        )
        .await;
        let admin_token = auth["data"]["token"].as_str().unwrap();

        let (status, staff) = call(
            &app,
            "POST",
            "restaurants/staff",
            json!({"name":"Cashier","role":"CASHIER","login_id":"cashier1","password":"test-password-only"}),
            admin_token,
        )
        .await;
        assert_eq!(status, 200, "{staff}");
        let (_, cashier_auth) = call(
            &app,
            "POST",
            "auth/login",
            json!({"login_id":"cashier1","password":"test-password-only"}),
            "",
        )
        .await;
        let cashier_token = cashier_auth["data"]["token"].as_str().unwrap();

        // Non-ADMIN gets 403 on all backup endpoints
        for (method, path, body) in [
            ("GET", "backups", Value::Null),
            ("POST", "backups", json!({"reason":"manual"})),
            ("POST", "backups/config", json!({"retention_count":7})),
            ("POST", "backups/verify", json!({"name":"x.sqlite3"})),
            ("GET", "backups/x.sqlite3/download", Value::Null),
            ("POST", "backups/restore", json!({"name":"x.sqlite3"})),
        ] {
            let (st, _) = call(&app, method, path, body, cashier_token).await;
            assert_eq!(st, 403, "expected 403 for {method} {path}");
        }

        // ADMIN can configure, create, list, verify, download, and stage restore
        let (st, cfg) = call(
            &app,
            "POST",
            "backups/config",
            json!({"retention_count": 5, "auto_backup_enabled": false}),
            admin_token,
        )
        .await;
        assert_eq!(st, 200, "{cfg}");
        assert_eq!(cfg["data"]["retention_count"], 5);
        assert_eq!(cfg["data"]["auto_backup_enabled"], false);

        let (st, created) = call(
            &app,
            "POST",
            "backups",
            json!({"reason":"test"}),
            admin_token,
        )
        .await;
        assert_eq!(st, 200, "{created}");
        let name = created["data"]["name"].as_str().unwrap().to_string();

        let (st, list) = call(&app, "GET", "backups", Value::Null, admin_token).await;
        assert_eq!(st, 200, "{list}");
        assert_eq!(list["data"]["backups"].as_array().unwrap().len(), 1);

        let (st, verified) = call(
            &app,
            "POST",
            "backups/verify",
            json!({"name": name}),
            admin_token,
        )
        .await;
        assert_eq!(st, 200, "{verified}");
        assert_eq!(verified["data"]["valid"], true);

        let dl_req = axum::http::Request::builder()
            .method("GET")
            .uri(format!("/api/v1/backups/{name}/download"))
            .header("authorization", format!("Bearer {admin_token}"))
            .body(axum::body::Body::empty())
            .unwrap();
        let dl_res = tower::ServiceExt::oneshot(app.clone(), dl_req)
            .await
            .unwrap();
        assert_eq!(dl_res.status(), 200);
        let dl_bytes = http_body_util::BodyExt::collect(dl_res.into_body())
            .await
            .unwrap()
            .to_bytes();
        assert!(dl_bytes.starts_with(b"SQLite format 3\0"));

        let (st, restored) = call(
            &app,
            "POST",
            "backups/restore",
            json!({"name": name}),
            admin_token,
        )
        .await;
        assert_eq!(st, 200, "{restored}");
        assert_eq!(restored["data"]["staged"], true);
        assert_eq!(restored["data"]["restart_required"], true);

        let history = call(&app, "GET", "activity-history", Value::Null, admin_token)
            .await
            .1;
        let actions: Vec<&str> = history["data"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["action"].as_str())
            .collect();
        assert!(actions.contains(&"BACKUP_CREATED"));
        assert!(actions.contains(&"BACKUP_RESTORED"));

        pool.close().await;
        crate::local_database::remove_test_database(&dir).await;
    }

    #[tokio::test]
    async fn rbac_enforces_financial_staff_settings_and_audit_history() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let app = crate::sqlite_staff::routes(pool.clone());
        let admin = call(
            &app,
            "POST",
            "auth/setup",
            json!({"login_id":"admin","password":"test-password-only"}),
            "",
        )
        .await
        .1;
        let admin_token = admin["data"]["token"].as_str().unwrap();

        let waiter_created = call(
            &app,
            "POST",
            "restaurants/staff",
            json!({"name":"Waiter","role":"WAITER","login_id":"waiter_rbac","password":"waiter-password"}),
            admin_token,
        )
        .await;
        assert_eq!(waiter_created.0, 200);
        let waiter_id = waiter_created.1["data"]["id"].as_str().unwrap();

        let cashier_created = call(
            &app,
            "POST",
            "restaurants/staff",
            json!({"name":"Cashier","role":"CASHIER","login_id":"cashier_rbac","password":"cashier-password"}),
            admin_token,
        )
        .await;
        assert_eq!(cashier_created.0, 200);

        let waiter_login = call(
            &app,
            "POST",
            "auth/login",
            json!({"login_id":"waiter_rbac","password":"waiter-password"}),
            "",
        )
        .await
        .1;
        let waiter_token = waiter_login["data"]["token"].as_str().unwrap();

        let cashier_login = call(
            &app,
            "POST",
            "auth/login",
            json!({"login_id":"cashier_rbac","password":"cashier-password"}),
            "",
        )
        .await
        .1;
        let cashier_token = cashier_login["data"]["token"].as_str().unwrap();

        // Update staff & settings as admin
        let (st, _) = call(
            &app,
            "PUT",
            &format!("restaurants/staff/{waiter_id}"),
            json!({"shift":"Evening"}),
            admin_token,
        )
        .await;
        assert_eq!(st, 200);
        let (st, _) = call(
            &app,
            "PUT",
            "restaurants/settings",
            json!({"name":"Updated Bistro"}),
            admin_token,
        )
        .await;
        assert_eq!(st, 200);

        // Waiter cannot view staff list, edit settings, or settle/reprint bills
        assert_eq!(
            call(&app, "GET", "restaurants/staff", Value::Null, waiter_token)
                .await
                .0,
            403
        );
        assert_eq!(
            call(
                &app,
                "PUT",
                "restaurants/settings",
                json!({"name":"Hacked"}),
                waiter_token
            )
            .await
            .0,
            403
        );
        assert_eq!(
            call(
                &app,
                "POST",
                &format!("orders/{}/settle", Uuid::new_v4()),
                json!({"payment_method":"CASH","amount_paise":1000}),
                waiter_token
            )
            .await
            .0,
            403
        );
        assert_eq!(
            call(
                &app,
                "GET",
                &format!("orders/{}/receipt", Uuid::new_v4()),
                Value::Null,
                waiter_token
            )
            .await
            .0,
            403
        );

        // Cashier cannot view staff list, edit settings, or apply manual discount without permission
        assert_eq!(
            call(&app, "GET", "restaurants/staff", Value::Null, cashier_token)
                .await
                .0,
            403
        );
        assert_eq!(
            call(
                &app,
                "POST",
                &format!("orders/{}/settle", Uuid::new_v4()),
                json!({"payment_method":"CASH","amount_paise":1000,"discount_paise":100}),
                cashier_token
            )
            .await
            .0,
            403
        );

        // Create & settle an order, then fetch receipt as cashier to verify INVOICE_REPRINTED audit log
        let order = call(
            &app,
            "POST",
            "orders",
            json!({"order_type":"TAKEAWAY","items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":1}]}),
            waiter_token,
        )
        .await
        .1;
        let order_id = order["data"]["id"].as_str().unwrap();
        let total_paise = order["data"]["total_amount_paise"].as_i64().unwrap();
        let (st, _) = call(
            &app,
            "POST",
            &format!("orders/{order_id}/settle"),
            json!({"payment_method":"CASH","amount_paise":total_paise}),
            cashier_token,
        )
        .await;
        assert_eq!(st, 200);
        let (st, _) = call(
            &app,
            "GET",
            &format!("orders/{order_id}/receipt"),
            Value::Null,
            cashier_token,
        )
        .await;
        assert_eq!(st, 200);

        let history = call(&app, "GET", "activity-history", Value::Null, admin_token)
            .await
            .1;
        let actions: Vec<&str> = history["data"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["action"].as_str())
            .collect();
        assert!(actions.contains(&"LOGIN_SUCCESS"));
        assert!(actions.contains(&"STAFF_UPDATED"));
        assert!(actions.contains(&"SETTINGS_UPDATED"));
        assert!(actions.contains(&"INVOICE_REPRINTED"));
    }

    #[tokio::test]
    async fn phase6_recipe_deduction_edit_cancel_and_daily_closing() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let app = routes(pool.clone());
        let (st, auth) = call(
            &app,
            "POST",
            "auth/setup",
            json!({"login_id":"admin","password":"test-password-only"}),
            "",
        )
        .await;
        assert_eq!(st, 200, "{auth}");
        let token = auth["data"]["token"].as_str().unwrap();

        // 1. Create inventory items (kg & L) with reorder levels and initial prices
        let (st, paneer) = call(
            &app,
            "POST",
            "inventory/items",
            json!({"name":"Paneer","category":"Dairy","unit_of_measure":"kg","initial_stock":5.0,"reorder_level":4.6,"cost_per_unit_paise":40000}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{paneer}");
        let paneer_id = paneer["data"]["id"].as_str().unwrap();

        let (st, cream) = call(
            &app,
            "POST",
            "inventory/items",
            json!({"name":"Cream","category":"Dairy","unit_of_measure":"L","initial_stock":2.0,"reorder_level":0.5,"cost_per_unit_paise":20000}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{cream}");
        let cream_id = cream["data"]["id"].as_str().unwrap();

        // Verify initial price history recorded
        let (st, ph) = call(
            &app,
            "GET",
            &format!("inventory/items/{paneer_id}/price-history"),
            Value::Null,
            token,
        )
        .await;
        assert_eq!(st, 200, "{ph}");
        assert_eq!(ph["data"].as_array().unwrap().len(), 1);
        assert_eq!(ph["data"][0]["cost_per_unit_paise"], 40000);

        // 2. Create menu item "Paneer Tikka" and attach recipe (250 g Paneer + 100 ml Cream)
        let (st, cat) = call(
            &app,
            "POST",
            "menu/categories",
            json!({"name":"Phase6 Starters"}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{cat}");
        let cat_id = cat["data"]["id"].as_str().unwrap();
        let (st, dish) = call(
            &app,
            "POST",
            "menu/items",
            json!({"category_id":cat_id,"name":"Paneer Tikka","base_price_paise":25000}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{dish}");
        let dish_id = dish["data"]["id"].as_str().unwrap();

        let (st, recipe) = call(
            &app,
            "POST",
            "inventory/recipes",
            json!({
                "menu_item_id": dish_id,
                "yield_quantity": 1.0,
                "ingredients": [
                    {"inventory_item_id": paneer_id, "quantity": 250.0, "unit_of_measure": "g"},
                    {"inventory_item_id": cream_id, "quantity": 100.0, "unit_of_measure": "ml"}
                ]
            }),
            token,
        )
        .await;
        assert_eq!(st, 200, "{recipe}");
        assert_eq!(recipe["data"]["ingredients"].as_array().unwrap().len(), 2);

        // 3. Create order with 2x Paneer Tikka -> NOT deducted yet before dispatch
        let (st, ord1) = call(
            &app,
            "POST",
            "orders",
            json!({"order_type":"TAKEAWAY","items":[{"menu_item_id":dish_id,"quantity":2}]}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{ord1}");
        let ord1_id = ord1["data"]["id"].as_str().unwrap();

        let (_, items) = call(&app, "GET", "inventory/items", Value::Null, token).await;
        let get_stock = |items: &Value, id: &str| -> f64 {
            items["data"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["id"] == id)
                .unwrap()["current_stock"]
                .as_f64()
                .unwrap()
        };
        assert!((get_stock(&items, paneer_id) - 5.0).abs() < 1e-6);

        // 4. Dispatch to PREPARING -> deducts 2x recipe ONCE (0.5 kg Paneer, 0.2 L Cream)
        let (st, _) = call(
            &app,
            "PUT",
            &format!("orders/{ord1_id}/status"),
            json!({"status":"PREPARING"}),
            token,
        )
        .await;
        assert_eq!(st, 200);
        let (_, items) = call(&app, "GET", "inventory/items", Value::Null, token).await;
        assert!((get_stock(&items, paneer_id) - 4.5).abs() < 1e-6);
        assert!((get_stock(&items, cream_id) - 1.8).abs() < 1e-6);

        // Re-dispatching / advancing status to READY must NOT double-deduct
        let (st, _) = call(
            &app,
            "PUT",
            &format!("orders/{ord1_id}/status"),
            json!({"status":"READY"}),
            token,
        )
        .await;
        assert_eq!(st, 200);
        let (_, items) = call(&app, "GET", "inventory/items", Value::Null, token).await;
        assert!((get_stock(&items, paneer_id) - 4.5).abs() < 1e-6);
        assert!((get_stock(&items, cream_id) - 1.8).abs() < 1e-6);

        // Paneer (4.5 <= 4.6) should now appear in low-stock alerts
        let (st, low) = call(&app, "GET", "inventory/low-stock", Value::Null, token).await;
        assert_eq!(st, 200, "{low}");
        assert_eq!(low["data"].as_array().unwrap().len(), 1);
        assert_eq!(low["data"][0]["id"], paneer_id);

        // 5. Edit quantity 2 -> 3 (delta +0.25 kg Paneer, +0.1 L Cream), then 3 -> 1 (delta -0.5 kg Paneer, -0.2 L Cream)
        let (st, _) = call(
            &app,
            "PUT",
            &format!("orders/{ord1_id}/items"),
            json!({"items":[{"menu_item_id":dish_id,"quantity":3}]}),
            token,
        )
        .await;
        assert_eq!(st, 200);
        let (_, items) = call(&app, "GET", "inventory/items", Value::Null, token).await;
        assert!((get_stock(&items, paneer_id) - 4.25).abs() < 1e-6);
        assert!((get_stock(&items, cream_id) - 1.7).abs() < 1e-6);

        let (st, _) = call(
            &app,
            "PUT",
            &format!("orders/{ord1_id}/items"),
            json!({"items":[{"menu_item_id":dish_id,"quantity":1}]}),
            token,
        )
        .await;
        assert_eq!(st, 200);
        let (_, items) = call(&app, "GET", "inventory/items", Value::Null, token).await;
        assert!((get_stock(&items, paneer_id) - 4.75).abs() < 1e-6);
        assert!((get_stock(&items, cream_id) - 1.9).abs() < 1e-6);

        // 6. Cancel from CONFIRMED -> returns stock
        let (st, ord2) = call(
            &app,
            "POST",
            "orders",
            json!({"order_type":"TAKEAWAY","items":[{"menu_item_id":dish_id,"quantity":1}]}),
            token,
        )
        .await;
        assert_eq!(st, 200);
        let ord2_id = ord2["data"]["id"].as_str().unwrap();
        assert_eq!(
            call(
                &app,
                "PUT",
                &format!("orders/{ord2_id}/status"),
                json!({"status":"CONFIRMED"}),
                token
            )
            .await
            .0,
            200
        );
        let (_, items) = call(&app, "GET", "inventory/items", Value::Null, token).await;
        assert!((get_stock(&items, paneer_id) - 4.5).abs() < 1e-6);
        assert_eq!(
            call(
                &app,
                "PUT",
                &format!("orders/{ord2_id}/status"),
                json!({"status":"CANCELLED"}),
                token
            )
            .await
            .0,
            200
        );
        let (_, items) = call(&app, "GET", "inventory/items", Value::Null, token).await;
        assert!((get_stock(&items, paneer_id) - 4.75).abs() < 1e-6);

        // 7. Cancel from PREPARING -> prepared-food wastage (stock NOT returned, wastage_records created)
        let (st, ord3) = call(
            &app,
            "POST",
            "orders",
            json!({"order_type":"TAKEAWAY","items":[{"menu_item_id":dish_id,"quantity":1}]}),
            token,
        )
        .await;
        assert_eq!(st, 200);
        let ord3_id = ord3["data"]["id"].as_str().unwrap();
        assert_eq!(
            call(
                &app,
                "PUT",
                &format!("orders/{ord3_id}/status"),
                json!({"status":"PREPARING"}),
                token
            )
            .await
            .0,
            200
        );
        assert_eq!(
            call(
                &app,
                "PUT",
                &format!("orders/{ord3_id}/status"),
                json!({"status":"CANCELLED"}),
                token
            )
            .await
            .0,
            200
        );
        let (_, items) = call(&app, "GET", "inventory/items", Value::Null, token).await;
        assert!((get_stock(&items, paneer_id) - 4.5).abs() < 1e-6);

        // 8. Purchase restock updates stock & records price history
        let (st, restocked) = call(
            &app,
            "POST",
            &format!("inventory/items/{paneer_id}/purchase"),
            json!({"quantity":500.0,"unit_of_measure":"g","cost_per_unit_paise":42000,"idempotency_key":"po-1"}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{restocked}");
        assert!((restocked["data"]["current_stock"].as_f64().unwrap() - 5.0).abs() < 1e-6);

        // 9. Settle ord1 and issue partial refund, then verify daily closing report = payments - refunds
        let ord1_total = call(
            &app,
            "GET",
            &format!("orders/{ord1_id}"),
            Value::Null,
            token,
        )
        .await
        .1["data"]["total_amount_paise"]
            .as_i64()
            .unwrap();
        let (st, _) = call(
            &app,
            "POST",
            &format!("orders/{ord1_id}/settle"),
            json!({"payment_method":"CASH","amount_paise":ord1_total}),
            token,
        )
        .await;
        assert_eq!(st, 200);

        let refund_amt = 5000i64;
        let (st, ref_res) = call(
            &app,
            "POST",
            &format!("orders/{ord1_id}/refund"),
            json!({"refund_amount_paise":refund_amt,"reason":"Test partial refund"}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{ref_res}");
        let refund_id = ref_res["data"]["id"].as_str().unwrap();
        let (st, _) = call(
            &app,
            "PUT",
            &format!("refunds/{refund_id}/status"),
            json!({"status":"completed"}),
            token,
        )
        .await;
        assert_eq!(st, 200);

        let (st, closing) = call(&app, "GET", "reports/daily-closing", Value::Null, token).await;
        assert_eq!(st, 200, "{closing}");
        let c = &closing["data"];
        assert_eq!(c["collections"]["total_collections_paise"], ord1_total);
        assert_eq!(c["refunds"]["total_refunds_paise"], refund_amt);
        assert_eq!(c["net_collections_paise"], ord1_total - refund_amt);
        // Wastage from ord3 (0.25 kg * 40000 + 0.1 L * 20000 = 10000 + 2000 = 12000)
        assert_eq!(c["inventory"]["wastage_cost_paise"], 12000);
        // COGS from ord1 (1x = 12000) + ord3 (1x = 12000) = 24000 (ord2 was returned so net 0)
        assert_eq!(c["inventory"]["cogs_paise"], 24000);
        assert!(!c["staff_performance"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn whatsapp_outbox_and_printer_queue_routes_work_end_to_end() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let app = routes(pool.clone());
        let (st, auth) = call(
            &app,
            "POST",
            "auth/setup",
            json!({"login_id":"admin","password":"test-password-only"}),
            "",
        )
        .await;
        assert_eq!(st, 200, "{auth}");
        let token = auth["data"]["token"].as_str().unwrap();
        let rid: String = sqlx::query_scalar("SELECT id FROM restaurants LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();

        // 1. Enqueue WhatsApp messages: invalid phone skipped, valid phone deduped
        let skipped = crate::services::WhatsAppService::enqueue_message(
            &pool,
            &rid,
            "12345",
            "BILL",
            "Short",
            "bill:invalid",
        )
        .await
        .unwrap();
        assert!(skipped.is_none());

        let msg_id = crate::services::WhatsAppService::enqueue_message(
            &pool,
            &rid,
            "+91 9876543210",
            "BILL",
            "Bill Rs. 500",
            "bill:ord-1",
        )
        .await
        .unwrap()
        .unwrap();

        sqlx::query("UPDATE whatsapp_outbox SET status='FAILED', retry_count=5, last_error='offline' WHERE id=?")
            .bind(&msg_id)
            .execute(&pool)
            .await
            .unwrap();

        let (st, outbox_res) = call(&app, "GET", "whatsapp/outbox", Value::Null, token).await;
        assert_eq!(st, 200, "{outbox_res}");
        assert_eq!(outbox_res["data"]["summary"]["failed"], 1);
        assert_eq!(outbox_res["data"]["items"].as_array().unwrap().len(), 1);

        let (st, retry_res) = call(
            &app,
            "POST",
            "whatsapp/outbox/retry",
            json!({ "id": msg_id }),
            token,
        )
        .await;
        assert_eq!(st, 200, "{retry_res}");
        assert_eq!(retry_res["data"]["reset"], 1);

        // 2. Printer discovery + config persistence
        let (st, printers_res) = call(&app, "GET", "printers", Value::Null, token).await;
        assert_eq!(st, 200, "{printers_res}");
        assert!(printers_res["data"]["printers"].is_array());

        let (st, cfg_res) = call(
            &app,
            "POST",
            "printers/config",
            json!({
                "target": "NETWORK",
                "network_address": "127.0.0.1:19999",
                "paper_width_mm": 58,
                "auto_print_kot": true,
                "auto_print_invoice": false
            }),
            token,
        )
        .await;
        assert_eq!(st, 200, "{cfg_res}");
        assert_eq!(cfg_res["data"]["paper_width_mm"], 58);
        assert_eq!(cfg_res["data"]["auto_print_kot"], true);

        let (st, cfg_get) = call(&app, "GET", "printers/config", Value::Null, token).await;
        assert_eq!(st, 200, "{cfg_get}");
        assert_eq!(cfg_get["data"]["target"], "NETWORK");

        // 3. Test print against closed port queues FAILED job in print_jobs, then retry against live mock TCP printer
        let (st, test_res) = call(&app, "POST", "printers/test", json!({}), token).await;
        assert_eq!(st, 200, "{test_res}");
        assert_eq!(test_res["data"]["printed"], false);
        assert_eq!(test_res["data"]["queued"], true);
        let job_id = test_res["data"]["job_id"].as_str().unwrap().to_string();

        let (st, queue_res) = call(&app, "GET", "printers/queue", Value::Null, token).await;
        assert_eq!(st, 200, "{queue_res}");
        assert_eq!(queue_res["data"]["summary"]["failed"], 1);

        // Bind an ephemeral TCP listener and update job's network_address to verify retry succeeds
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let accept_handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let _ = std::io::Read::read_to_end(&mut stream, &mut buf);
            buf
        });

        sqlx::query("UPDATE print_jobs SET network_address = ? WHERE id = ?")
            .bind(&addr)
            .bind(&job_id)
            .execute(&pool)
            .await
            .unwrap();

        let (st, retry_q) = call(
            &app,
            "POST",
            "printers/queue/retry",
            json!({ "id": job_id }),
            token,
        )
        .await;
        assert_eq!(st, 200, "{retry_q}");
        assert_eq!(retry_q["data"]["attempted"], 1);
        assert_eq!(retry_q["data"]["printed"], 1);
        assert_eq!(retry_q["data"]["failed"], 0);

        let received = accept_handle.join().unwrap();
        assert!(received.starts_with(&[0x1B, 0x40]));

        let (st, queue_after) = call(&app, "GET", "printers/queue", Value::Null, token).await;
        assert_eq!(st, 200, "{queue_after}");
        assert_eq!(queue_after["data"]["summary"]["printed"], 1);
        assert_eq!(queue_after["data"]["summary"]["failed"], 0);
    }

    #[tokio::test]
    async fn purchase_order_receive_updates_stock_price_history_and_supplier_balance() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let app = routes(pool.clone());
        let (_, auth) = call(
            &app,
            "POST",
            "auth/setup",
            json!({"login_id":"admin","password":"test-password-only"}),
            "",
        )
        .await;
        let token = auth["data"]["token"].as_str().unwrap();

        let (st, inv) = call(
            &app,
            "POST",
            "inventory/items",
            json!({"name":"Basmati Rice","category":"GRAINS","unit_of_measure":"kg","initial_stock":10.0,"reorder_level":5.0,"cost_per_unit_paise":10000}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{inv}");
        let inv_id = inv["data"]["id"].as_str().unwrap();

        let (st, sup) = call(
            &app,
            "POST",
            "suppliers",
            json!({"name":"Fresh Grains Co","phone":"9999999999"}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{sup}");
        let sup_id = sup["data"]["id"].as_str().unwrap();

        let (st, po) = call(
            &app,
            "POST",
            "purchase-orders",
            json!({
                "supplier_id": sup_id,
                "tax_paise": 5000,
                "items": [{"inventory_item_id": inv_id, "quantity_ordered": 5.0, "unit_cost_paise": 12000}]
            }),
            token,
        )
        .await;
        assert_eq!(st, 200, "{po}");
        assert_eq!(po["data"]["total_paise"], 65000);
        let po_id = po["data"]["id"].as_str().unwrap();

        let (st, recv) = call(
            &app,
            "POST",
            &format!("purchase-orders/{po_id}/receive"),
            json!({}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{recv}");
        assert_eq!(recv["data"]["status"], "RECEIVED");

        let (stock, cost): (f64, i64) = sqlx::query_as(
            "SELECT current_stock, cost_per_unit_paise FROM inventory_items WHERE id = ?",
        )
        .bind(inv_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!((stock - 15.0).abs() < 1e-6);
        assert_eq!(cost, 12000);

        let balance: i64 = sqlx::query_scalar("SELECT balance_paise FROM suppliers WHERE id = ?")
            .bind(sup_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(balance, 65000);

        let (st, paid_sup) = call(
            &app,
            "POST",
            &format!("suppliers/{sup_id}/pay"),
            json!({"amount_paise": 40000, "payment_method": "UPI"}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{paid_sup}");
        assert_eq!(paid_sup["data"]["balance_paise"], 25000);
    }

    #[tokio::test]
    async fn cash_drawer_open_movement_and_close_computes_discrepancy() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let app = routes(pool);
        let (_, auth) = call(
            &app,
            "POST",
            "auth/setup",
            json!({"login_id":"admin","password":"test-password-only"}),
            "",
        )
        .await;
        let token = auth["data"]["token"].as_str().unwrap();

        let (st, opened) = call(
            &app,
            "POST",
            "cash-drawer/open",
            json!({"opening_float_paise": 50000, "notes": "Morning shift"}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{opened}");
        assert_eq!(opened["data"]["status"], "OPEN");

        let (st, mv_in) = call(
            &app,
            "POST",
            "cash-drawer/movement",
            json!({"movement_type": "CASH_IN", "amount_paise": 20000, "reason": "Change top-up"}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{mv_in}");

        let (st, mv_out) = call(
            &app,
            "POST",
            "cash-drawer/movement",
            json!({"movement_type": "PETTY_CASH", "amount_paise": 5000, "reason": "Ice purchase"}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{mv_out}");

        let (st, cur) = call(&app, "GET", "cash-drawer/current", Value::Null, token).await;
        assert_eq!(st, 200, "{cur}");
        assert_eq!(cur["data"]["expected_closing_paise"], 65000);

        let (st, closed) = call(
            &app,
            "POST",
            "cash-drawer/close",
            json!({"actual_closing_paise": 64000}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{closed}");
        assert_eq!(closed["data"]["status"], "CLOSED");
        assert_eq!(closed["data"]["expected_closing_paise"], 65000);
        assert_eq!(closed["data"]["discrepancy_paise"], -1000);
    }

    #[tokio::test]
    async fn pnl_report_reconciles_revenue_expenses_and_payroll() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let app = routes(pool);
        let (_, auth) = call(
            &app,
            "POST",
            "auth/setup",
            json!({"login_id":"admin","password":"test-password-only"}),
            "",
        )
        .await;
        let token = auth["data"]["token"].as_str().unwrap();
        let staff_id = auth["data"]["user"]["id"].as_str().unwrap();

        let (st, order) = call(
            &app,
            "POST",
            "orders",
            json!({"order_type":"takeaway","items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":2}]}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{order}");
        let revenue = order["data"]["total_amount_paise"].as_i64().unwrap();

        let today = (chrono::Utc::now() + chrono::Duration::minutes(330))
            .format("%Y-%m-%d")
            .to_string();
        let (st, exp) = call(
            &app,
            "POST",
            "expenses",
            json!({"category":"UTILITIES","description":"Electricity bill","amount_paise":10000,"expense_date":today}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{exp}");

        let (st, pay) = call(
            &app,
            "POST",
            &format!("staff/{staff_id}/payroll"),
            json!({"entry_type":"ADVANCE","amount_paise":5000}),
            token,
        )
        .await;
        assert_eq!(st, 200, "{pay}");

        let (st, pnl) = call(
            &app,
            "GET",
            &format!("reports/pnl?start_date={today}&end_date={today}"),
            Value::Null,
            token,
        )
        .await;
        assert_eq!(st, 200, "{pnl}");
        assert_eq!(pnl["data"]["revenue_paise"], revenue);
        assert_eq!(pnl["data"]["operating_expenses_paise"], 10000);
        assert_eq!(pnl["data"]["payroll_paid_paise"], 5000);
        assert_eq!(pnl["data"]["net_profit_paise"], revenue - 15000);
    }
}

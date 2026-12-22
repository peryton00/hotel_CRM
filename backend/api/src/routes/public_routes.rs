use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    response::sse::{Event, KeepAlive, Sse},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;
use std::convert::Infallible;
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use uuid::Uuid;

use crate::{
    error::AppError,
    models::{
        common::ApiResponse,
        order::{CreateOrderItemInput, CreateOrderRequest},
    },
    repositories::{
        customer_repo::CustomerRepository, feedback_repo::FeedbackRepository,
        menu_repo::MenuRepository, order_repo::OrderRepository,
    },
};

// ─── Handler 1: Get public table by QR token ────────────────────────────────

#[derive(Deserialize)]
pub struct TableTokenQuery {
    pub rid: Uuid,
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct PublicTable {
    pub id: Uuid,
    pub table_number: String,
    pub section: String,
    pub status: String,
    pub ordering_enabled: bool,
    #[sqlx(default)]
    pub current_seating_session_id: Option<Uuid>,
    #[sqlx(default)]
    pub gst_rate: Option<f64>,
    #[sqlx(default)]
    pub cgst_rate: Option<f64>,
    #[sqlx(default)]
    pub sgst_rate: Option<f64>,
    #[sqlx(default)]
    pub service_charge_rate: Option<f64>,
    #[sqlx(default)]
    pub restaurant_phone: Option<String>,
    #[sqlx(default)]
    pub is_pos_online: bool,
    #[sqlx(default)]
    pub restaurant_status: String,
}

pub async fn get_public_table(
    State(pool): State<PgPool>,
    Path(token): Path<String>,
    Query(q): Query<TableTokenQuery>,
) -> Result<Json<ApiResponse<PublicTable>>, AppError> {
    let mut table = sqlx::query_as::<_, PublicTable>(
        r#"
        SELECT t.id,
               COALESCE(t.table_number, t.number) AS table_number,
               t.section,
               t.status::text AS status,
               t.ordering_enabled,
               CASE 
                   WHEN t.current_seating_session_id::text ~* '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$' 
                   THEN t.current_seating_session_id::uuid 
                   ELSE NULL 
               END AS current_seating_session_id,
               COALESCE(r.gst_rate, 5.0)::float8 AS gst_rate,
               COALESCE(r.cgst_rate, r.gst_rate / 2.0, 2.5)::float8 AS cgst_rate,
               COALESCE(r.sgst_rate, r.gst_rate / 2.0, 2.5)::float8 AS sgst_rate,
               COALESCE(r.service_charge_rate, 0.0)::float8 AS service_charge_rate,
               r.phone AS restaurant_phone,
               false AS is_pos_online,
               'ONLINE'::text AS restaurant_status
        FROM tables t
        LEFT JOIN restaurants r ON r.id = t.restaurant_id
        WHERE (t.qr_token = $1 OR t.qr_code_identifier = $1)
          AND t.restaurant_id = $2
        "#,
    )
    .bind(&token)
    .bind(q.rid)
    .fetch_optional(&pool)
    .await?
    .ok_or_else(|| AppError::NotFound("Table not found".to_string()))?;

    let is_online =
        crate::gateway::GatewayHeartbeatClient::is_restaurant_online(&pool, q.rid).await;

    table.is_pos_online = is_online;
    table.restaurant_status = if is_online {
        "ONLINE".to_string()
    } else {
        "OFFLINE".to_string()
    };

    Ok(Json(ApiResponse::success(table)))
}

#[derive(Debug, Serialize)]
pub struct RestaurantStatusResponse {
    pub restaurant_id: Uuid,
    pub is_pos_online: bool,
    pub restaurant_status: String,
    pub phone: Option<String>,
    pub message: String,
}

pub async fn get_public_restaurant_status(
    State(pool): State<PgPool>,
    Query(q): Query<RestaurantIdQuery>,
) -> Result<Json<ApiResponse<RestaurantStatusResponse>>, AppError> {
    let is_online =
        crate::gateway::GatewayHeartbeatClient::is_restaurant_online(&pool, q.rid).await;

    let phone: Option<String> = sqlx::query_scalar("SELECT phone FROM restaurants WHERE id = $1")
        .bind(q.rid)
        .fetch_optional(&pool)
        .await
        .unwrap_or(None)
        .flatten();

    let (status, message) = if is_online {
        (
            "ONLINE",
            "Restaurant POS is online and actively receiving orders".to_string(),
        )
    } else {
        (
            "OFFLINE",
            "Restaurant kitchen system is currently offline. Please call staff to place your order directly.".to_string(),
        )
    };

    Ok(Json(ApiResponse::success(RestaurantStatusResponse {
        restaurant_id: q.rid,
        is_pos_online: is_online,
        restaurant_status: status.to_string(),
        phone,
        message,
    })))
}

static STATUS_MONITORS: OnceLock<Mutex<HashMap<Uuid, tokio::sync::watch::Sender<Option<bool>>>>> =
    OnceLock::new();

fn status_monitors(
) -> &'static Mutex<HashMap<Uuid, tokio::sync::watch::Sender<Option<bool>>>> {
    STATUS_MONITORS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub async fn stream_public_restaurant_status(
    State(pool): State<PgPool>,
    Query(q): Query<RestaurantIdQuery>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    use tokio_stream::StreamExt as _;

    let rid = q.rid;
    let rx = {
        let mut monitors = status_monitors().lock().unwrap();
        if let Some(tx) = monitors.get(&rid) {
            tx.subscribe()
        } else {
            if monitors.len() >= 1024 {
                monitors.retain(|_, tx| tx.receiver_count() > 0);
            }
            let (tx, rx) = tokio::sync::watch::channel(None);
            monitors.insert(rid, tx.clone());
            let pool = pool.clone();
            tokio::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(5));
                loop {
                    tokio::select! {
                        _ = interval.tick() => {
                            let is_online =
                                crate::gateway::GatewayHeartbeatClient::is_restaurant_online(&pool, rid).await;
                            tx.send_if_modified(|cur| {
                                if *cur == Some(is_online) {
                                    false
                                } else {
                                    *cur = Some(is_online);
                                    true
                                }
                            });
                        }
                        _ = tx.closed() => {
                            let mut monitors = status_monitors().lock().unwrap();
                            if tx.receiver_count() == 0 {
                                monitors.remove(&rid);
                                break;
                            }
                        }
                    }
                }
            });
            rx
        }
    };

    let stream = futures_util::StreamExt::take_until(
        tokio_stream::wrappers::WatchStream::new(rx).filter_map(|opt| {
            opt.map(|is_online| {
                let payload = json!({
                    "is_pos_online": is_online,
                    "restaurant_status": if is_online { "ONLINE" } else { "OFFLINE" }
                })
                .to_string();
                Ok(Event::default().data(payload))
            })
        }),
        tokio::time::sleep(Duration::from_secs(30 * 60)),
    );

    Sse::new(stream).keep_alive(KeepAlive::default())
}

// ─── Handler 2: Get public menu ─────────────────────────────────────────────

#[derive(Deserialize)]
pub struct RestaurantIdQuery {
    pub rid: Uuid,
}

pub async fn get_public_menu(
    State(pool): State<PgPool>,
    Query(q): Query<RestaurantIdQuery>,
) -> Result<Json<ApiResponse<serde_json::Value>>, AppError> {
    let (categories_res, items_res, rest_res) = tokio::join!(
        MenuRepository::list_categories(&pool, q.rid),
        MenuRepository::list_items(&pool, q.rid, None),
        sqlx::query_as::<_, (Option<f64>, Option<f64>, Option<f64>, Option<f64>)>(
            "SELECT COALESCE(gst_rate, 5.0)::float8, COALESCE(cgst_rate, gst_rate / 2.0, 2.5)::float8, COALESCE(sgst_rate, gst_rate / 2.0, 2.5)::float8, COALESCE(service_charge_rate, 0.0)::float8 FROM restaurants WHERE id = $1"
        )
        .bind(q.rid)
        .fetch_optional(&pool)
    );

    let categories = categories_res?;
    let items: Vec<_> = items_res?
        .into_iter()
        .filter(|item| item.is_available)
        .collect();

    let (gst_rate, cgst_rate, sgst_rate, service_charge_rate) = rest_res
        .ok()
        .flatten()
        .map(|(g, c, s, sc)| {
            (
                g.unwrap_or(5.0),
                c.unwrap_or(2.5),
                s.unwrap_or(2.5),
                sc.unwrap_or(0.0),
            )
        })
        .unwrap_or((5.0, 2.5, 2.5, 0.0));

    Ok(Json(ApiResponse::success(json!({
        "categories": categories,
        "items": items,
        "gst_rate": gst_rate,
        "cgst_rate": cgst_rate,
        "sgst_rate": sgst_rate,
        "service_charge_rate": service_charge_rate,
    }))))
}

// ─── Handler 3: Create public order ─────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct PublicOrderItem {
    pub menu_item_id: Uuid,
    pub item_name: String,
    pub quantity: i32,
    pub unit_price_paise: i64,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PublicCreateOrderRequest {
    #[serde(alias = "idempotency_key")]
    pub request_id: Option<Uuid>,
    pub restaurant_id: Uuid,
    pub table_id: Option<Uuid>,
    pub table_number: Option<String>,
    pub customer_name: String,
    pub customer_phone: String,
    pub seating_session_id: Option<Uuid>,
    pub items: Vec<PublicOrderItem>,
    pub notes: Option<String>,
    pub coupon_code: Option<String>,
    pub discount_paise: Option<i64>,
}

pub(crate) fn normalize_public_phone(raw: &str) -> Result<(String, String), AppError> {
    let digits: String = raw
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '(' | ')' | '+'))
        .collect();
    let local = if digits.len() == 12 && digits.starts_with("91") {
        &digits[2..]
    } else if digits.len() == 11 && digits.starts_with('0') {
        &digits[1..]
    } else {
        digits.as_str()
    };
    if local.len() != 10 || !local.bytes().all(|b| b.is_ascii_digit()) {
        return Err(AppError::BadRequest(
            "A 10-digit mobile number is required".into(),
        ));
    }
    Ok((local.to_owned(), format!("+91{local}")))
}

fn check_operating_hours_window(
    time: chrono::DateTime<chrono::Utc>,
    tz: Option<&str>,
    open_hour: u32,
    open_min: u32,
    close_hour: u32,
    close_min: u32,
) -> Result<(), AppError> {
    use chrono::{FixedOffset, Timelike};
    let offset_secs = match tz.unwrap_or("Asia/Kolkata") {
        "UTC" | "Etc/UTC" => 0,
        _ => 5 * 3600 + 30 * 60,
    };
    let offset =
        FixedOffset::east_opt(offset_secs).unwrap_or_else(|| FixedOffset::east_opt(0).unwrap());
    let local = time.with_timezone(&offset);
    let mins = local.hour() * 60 + local.minute();
    let open_mins = open_hour * 60 + open_min;
    let close_mins = close_hour * 60 + close_min;
    let within = if open_mins <= close_mins {
        mins >= open_mins && mins <= close_mins
    } else {
        mins >= open_mins || mins <= close_mins
    };
    if !within {
        return Err(AppError::BadRequest(format!(
            "Reservations are only accepted during operating hours ({open_hour:02}:{open_min:02} - {close_hour:02}:{close_min:02})"
        )));
    }
    Ok(())
}

pub(crate) fn mask_phone(phone: &str) -> String {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    let len = digits.len();
    if len <= 4 {
        return "*".repeat(len.max(4));
    }
    format!("{}{}", "*".repeat(len - 4), &digits[len - 4..])
}

fn rate_limit_store() -> &'static Mutex<HashMap<String, (u32, Instant)>> {
    static STORE: OnceLock<Mutex<HashMap<String, (u32, Instant)>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn extract_client_ip(headers: &HeaderMap) -> String {
    if let Some(ip) = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return ip.to_string();
    }
    if let Some(ip) = headers
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return ip.to_string();
    }
    "unknown".to_string()
}

fn check_rate_limit_in(
    store: &Mutex<HashMap<String, (u32, Instant)>>,
    key: &str,
    limit: u32,
    window: Duration,
    now: Instant,
) -> Result<(), AppError> {
    let mut map = store
        .lock()
        .map_err(|_| AppError::Internal("Rate limiter lock poisoned".to_string()))?;
    if map.len() > 1024 {
        map.retain(|_, (_, started)| now.duration_since(*started) < window);
    }
    let entry = map.entry(key.to_string()).or_insert((0, now));
    if now.duration_since(entry.1) >= window {
        *entry = (1, now);
        return Ok(());
    }
    if entry.0 >= limit {
        return Err(AppError::TooManyRequests(
            "Too many requests. Please wait a moment and try again.".to_string(),
        ));
    }
    entry.0 += 1;
    Ok(())
}

fn check_public_rate_limit(
    bucket: &str,
    ip: &str,
    phone: Option<&str>,
    ip_limit: u32,
    phone_limit: u32,
    window: Duration,
) -> Result<(), AppError> {
    let now = Instant::now();
    let store = rate_limit_store();
    check_rate_limit_in(store, &format!("{bucket}:ip:{ip}"), ip_limit, window, now)?;
    if let Some(p) = phone.filter(|s| !s.is_empty()) {
        check_rate_limit_in(
            store,
            &format!("{bucket}:phone:{p}"),
            phone_limit,
            window,
            now,
        )?;
    }
    Ok(())
}

pub async fn create_public_order(
    user: Option<crate::auth::AuthenticatedUser>,
    headers: HeaderMap,
    State(pool): State<PgPool>,
    Json(req): Json<PublicCreateOrderRequest>,
) -> Result<Json<ApiResponse<crate::models::order::OrderWithItems>>, AppError> {
    let client_ip = extract_client_ip(&headers);
    if req.customer_name.trim().is_empty() {
        return Err(AppError::BadRequest(
            "Customer name is required".to_string(),
        ));
    }
    let mut req = req;
    let request_id = req
        .request_id
        .or_else(|| {
            headers
                .get("idempotency-key")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| Uuid::parse_str(s.trim()).ok())
        })
        .ok_or_else(|| AppError::BadRequest("request_id or idempotency_key is required".into()))?;
    let (local_phone, _) = normalize_public_phone(&req.customer_phone)?;
    req.customer_phone = local_phone;
    check_public_rate_limit(
        "public:order",
        &client_ip,
        Some(&req.customer_phone),
        15,
        8,
        Duration::from_secs(60),
    )?;

    if req.items.is_empty() {
        return Err(AppError::BadRequest(
            "Order must contain at least one item".to_string(),
        ));
    }
    for item in &req.items {
        if item.quantity <= 0 {
            return Err(AppError::BadRequest(
                "Item quantity must be greater than zero".to_string(),
            ));
        }
    }

    if let Some(id) = sqlx::query_scalar::<_, Uuid>(
        "SELECT order_id FROM guest_order_receipts WHERE request_id=$1",
    )
    .bind(request_id)
    .fetch_optional(&pool)
    .await?
    {
        if let Some(order) = OrderRepository::get_order(&pool, req.restaurant_id, id).await? {
            return Ok(Json(ApiResponse::success(order)));
        }
    }
    let is_pos_online =
        crate::gateway::GatewayHeartbeatClient::is_restaurant_online(&pool, req.restaurant_id)
            .await;

    if !is_pos_online {
        return Err(AppError::Conflict(
            "RESTAURANT_POS_OFFLINE: Restaurant kitchen system is currently offline. Please call staff to place your order directly.".to_string(),
        ));
    }

    let verified_customer = if req.coupon_code.is_some() {
        if let Some(user) = user {
            require_verified_phone(&user, &req.customer_phone)?;
            sqlx::query_scalar::<_,Uuid>("SELECT id FROM customers WHERE restaurant_id=$1 AND right(phone,10)=right($2,10) ORDER BY updated_at DESC LIMIT 1")
                .bind(req.restaurant_id).bind(&req.customer_phone).fetch_optional(&pool).await?
        } else {
            None
        }
    } else {
        None
    };
    let create_req = CreateOrderRequest {
        id: None,
        order_type: "DINE_IN".to_string(),
        table_id: req.table_id,
        customer_name: Some(req.customer_name),
        customer_phone: Some(req.customer_phone),
        items: req
            .items
            .into_iter()
            .map(|i| CreateOrderItemInput {
                menu_item_id: Some(i.menu_item_id),
                item_name: i.item_name,
                quantity: i.quantity,
                unit_price_paise: i.unit_price_paise,
                notes: i.notes,
            })
            .collect(),
        notes: req.notes,
        discount_paise: req.discount_paise,
        applied_coupon_code: req.coupon_code,
        pickup_reference: None,
        customer_id: verified_customer,
        seating_session_id: req.seating_session_id,
    };

    let order =
        OrderRepository::create_guest_order(&pool, req.restaurant_id, create_req, request_id)
            .await?;

    Ok(Json(ApiResponse::success(order)))
}

// ─── Handler 4: Get customer orders by phone ───────────────────────────────

#[derive(Deserialize)]
pub struct CustomerOrdersQuery {
    pub rid: Uuid,
    pub phone: Option<String>,
    pub table_id: Option<Uuid>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub async fn get_customer_orders(
    headers: axum::http::HeaderMap,
    State(pool): State<PgPool>,
    Query(q): Query<CustomerOrdersQuery>,
) -> Result<Json<ApiResponse<Vec<crate::models::order::OrderWithItems>>>, AppError> {
    let mut orders = Vec::new();
    let keys: Vec<Uuid> = headers
        .get("x-order-receipts")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .split(',')
        .take(50)
        .filter_map(|value| Uuid::parse_str(value).ok())
        .collect();
    let clean_phone: Option<String> = q
        .phone
        .as_deref()
        .map(|p| p.chars().filter(|c| c.is_ascii_digit()).collect::<String>())
        .filter(|p| p.len() >= 10)
        .map(|p| p[p.len() - 10..].to_string());

    if keys.is_empty() && clean_phone.is_none() {
        return Ok(Json(ApiResponse::success(orders)));
    }

    let limit = q.limit.unwrap_or(50).clamp(1, 50);
    let offset = q.offset.unwrap_or(0).max(0);

    let ids: Vec<Uuid> = match (keys.is_empty(), clean_phone) {
        (true, Some(phone)) => {
            let e164 = format!("+91{phone}");
            sqlx::query_scalar(
                r#"
                SELECT id FROM orders
                WHERE restaurant_id = $1
                  AND ($2::uuid IS NULL OR table_id = $2)
                  AND (
                    customer_phone = $3
                    OR customer_phone_e164 = $3
                    OR customer_phone = $4
                    OR customer_phone_e164 = $4
                    OR RIGHT(COALESCE(NULLIF(customer_phone_e164, ''), customer_phone), 10) = $3
                  )
                ORDER BY created_at DESC
                LIMIT $5 OFFSET $6
                "#,
            )
            .bind(q.rid)
            .bind(q.table_id)
            .bind(&phone)
            .bind(&e164)
            .bind(limit)
            .bind(offset)
            .fetch_all(&pool)
            .await?
        }
        (false, None) => {
            sqlx::query_scalar(
                r#"
                SELECT o.id FROM orders o
                JOIN guest_order_receipts r ON r.order_id = o.id
                WHERE r.request_id = ANY($1)
                  AND o.restaurant_id = $2
                  AND ($3::uuid IS NULL OR o.table_id = $3)
                ORDER BY o.created_at DESC
                LIMIT $4 OFFSET $5
                "#,
            )
            .bind(keys)
            .bind(q.rid)
            .bind(q.table_id)
            .bind(limit)
            .bind(offset)
            .fetch_all(&pool)
            .await?
        }
        (false, Some(phone)) => {
            let e164 = format!("+91{phone}");
            sqlx::query_scalar(
                r#"
                SELECT id FROM (
                    SELECT o.id, o.created_at FROM orders o
                    JOIN guest_order_receipts r ON r.order_id = o.id
                    WHERE r.request_id = ANY($1) AND o.restaurant_id = $2 AND ($3::uuid IS NULL OR o.table_id = $3)
                    UNION
                    SELECT o.id, o.created_at FROM orders o
                    WHERE o.restaurant_id = $2 AND ($3::uuid IS NULL OR o.table_id = $3)
                      AND (
                        o.customer_phone = $4 OR o.customer_phone_e164 = $4
                        OR o.customer_phone = $5 OR o.customer_phone_e164 = $5
                        OR RIGHT(COALESCE(NULLIF(o.customer_phone_e164, ''), o.customer_phone), 10) = $4
                      )
                ) sub
                ORDER BY sub.created_at DESC
                LIMIT $6 OFFSET $7
                "#,
            )
            .bind(keys)
            .bind(q.rid)
            .bind(q.table_id)
            .bind(&phone)
            .bind(&e164)
            .bind(limit)
            .bind(offset)
            .fetch_all(&pool)
            .await?
        }
        (true, None) => Vec::new(),
    };

    let fetched = OrderRepository::get_orders_by_ids(&pool, q.rid, &ids).await?;

    for mut order in fetched {
        order.order.customer_phone_e164 =
            order.order.customer_phone_e164.as_deref().map(mask_phone);
        orders.push(order);
    }
    Ok(Json(ApiResponse::success(orders)))
}

// ─── Handler 5: Public Reservations ──────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct PublicReservationRequest {
    pub restaurant_id: Uuid,
    pub customer_name: String,
    pub customer_phone: String,
    pub guest_count: i32,
    pub reservation_time: chrono::DateTime<chrono::Utc>,
    pub special_requests: Option<String>,
    pub honeypot: Option<String>,
}

pub async fn create_public_reservation(
    headers: HeaderMap,
    State(pool): State<PgPool>,
    Json(req): Json<PublicReservationRequest>,
) -> Result<Json<ApiResponse<crate::models::customer::Reservation>>, AppError> {
    let client_ip = extract_client_ip(&headers);
    // PentAGI Honeypot anti-bot check
    if req
        .honeypot
        .as_ref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
    {
        return Err(AppError::BadRequest(
            "Invalid submission request".to_string(),
        ));
    }

    if req.customer_name.trim().len() < 2 {
        return Err(AppError::BadRequest(
            "Name must be at least 2 characters".to_string(),
        ));
    }
    let (clean_phone, _) = normalize_public_phone(&req.customer_phone)?;
    if req.guest_count < 1 || req.guest_count > 30 {
        return Err(AppError::BadRequest(
            "Party size must be between 1 and 30 guests".to_string(),
        ));
    }
    check_public_rate_limit(
        "public:reservation",
        &client_ip,
        Some(&clean_phone),
        5,
        3,
        Duration::from_secs(60),
    )?;

    // PentAGI & Gravitas trust boundary: prevent booking a date before today or in the past
    let now = chrono::Utc::now();
    if req.reservation_time < now - chrono::Duration::minutes(15) {
        return Err(AppError::BadRequest(
            "Reservation date cannot be before today".to_string(),
        ));
    }

    let tz: Option<String> = sqlx::query_scalar("SELECT timezone FROM restaurants WHERE id = $1")
        .bind(req.restaurant_id)
        .fetch_optional(&pool)
        .await?
        .flatten();
    check_operating_hours_window(req.reservation_time, tz.as_deref(), 8, 0, 23, 0)?;

    // PentAGI Rapid Double-Click Defense:
    let recent_reservation: Option<crate::models::customer::Reservation> = sqlx::query_as(
        r#"
        SELECT id, restaurant_id, table_id, customer_id, customer_name,
               COALESCE(customer_phone, '') AS customer_phone,
               guest_count, reservation_time, status::text AS status, special_requests,
               created_at, created_at AS updated_at
        FROM reservations
        WHERE customer_phone = $1
          AND restaurant_id = $2
          AND created_at > NOW() - INTERVAL '5 seconds'
        ORDER BY created_at DESC
        LIMIT 1
        "#,
    )
    .bind(&clean_phone)
    .bind(req.restaurant_id)
    .fetch_optional(&pool)
    .await?;

    if let Some(existing) = recent_reservation {
        tracing::warn!(
            "PentAGI: Blocked duplicate reservation submission within 5s window for reservation {}",
            existing.id
        );
        return Err(AppError::Conflict(
            "A recent submission was already received.".into(),
        ));
    }

    let create_req = crate::models::customer::CreateReservationRequest {
        table_id: None,
        customer_id: None,
        customer_name: req.customer_name.trim().to_string(),
        customer_phone: clean_phone,
        guest_count: req.guest_count,
        reservation_time: req.reservation_time,
        special_requests: req.special_requests.map(|s| s.trim().to_string()),
    };

    let reservation =
        CustomerRepository::create_reservation(&pool, req.restaurant_id, create_req).await?;

    // Real-time broadcast to connected local Admin CRM instances (which handle local WhatsApp dispatch)
    crate::sync::device::guest_committed();
    crate::ws::broadcast_new_reservation(&reservation);

    Ok(Json(ApiResponse::success(reservation)))
}

// ─── Handler 6: Public Feedback ──────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct PublicFeedbackRequest {
    pub restaurant_id: Uuid,
    pub customer_name: Option<String>,
    pub customer_phone: Option<String>,
    pub rating: i32,
    pub comments: Option<String>,
    pub honeypot: Option<String>,
}

pub async fn create_public_feedback(
    headers: HeaderMap,
    State(pool): State<PgPool>,
    Json(req): Json<PublicFeedbackRequest>,
) -> Result<Json<ApiResponse<crate::models::feedback::CustomerFeedback>>, AppError> {
    let client_ip = extract_client_ip(&headers);
    // PentAGI Honeypot anti-bot check
    if req
        .honeypot
        .as_ref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
    {
        return Err(AppError::BadRequest(
            "Invalid submission request".to_string(),
        ));
    }

    if req.rating < 1 || req.rating > 5 {
        return Err(AppError::BadRequest(
            "Rating must be between 1 and 5 stars".to_string(),
        ));
    }

    let clean_phone = req
        .customer_phone
        .map(|p| p.chars().filter(|c| c.is_ascii_digit()).collect::<String>());

    if req.customer_name.as_deref().unwrap_or("").trim().is_empty()
        || !clean_phone
            .as_ref()
            .is_some_and(|p| (10..=15).contains(&p.len()))
    {
        return Err(AppError::BadRequest(
            "Enter your name and phone number".into(),
        ));
    }
    check_public_rate_limit(
        "public:feedback",
        &client_ip,
        clean_phone.as_deref(),
        5,
        3,
        Duration::from_secs(60),
    )?;

    // PentAGI Rapid Double-Click Defense:
    if let Some(ref phone) = clean_phone {
        let recent_feedback: Option<crate::models::feedback::CustomerFeedback> = sqlx::query_as(
            r#"
            SELECT id, restaurant_id, order_id, customer_name, customer_phone,
                   rating, comments, resolution_note, is_resolved,
                   COALESCE(is_public, FALSE) as is_public,
                   created_at, updated_at
            FROM customer_feedback
            WHERE customer_phone = $1
              AND restaurant_id = $2
              AND created_at > NOW() - INTERVAL '5 seconds'
            ORDER BY created_at DESC
            LIMIT 1
            "#,
        )
        .bind(phone)
        .bind(req.restaurant_id)
        .fetch_optional(&pool)
        .await?;

        if let Some(existing) = recent_feedback {
            tracing::warn!(
                "PentAGI: Blocked duplicate feedback submission within 5s window for feedback {}",
                existing.id
            );
            return Err(AppError::Conflict(
                "A recent submission was already received.".into(),
            ));
        }
    }

    let create_req = crate::models::feedback::CreateFeedbackRequest {
        order_id: None,
        customer_name: req.customer_name.map(|s| s.trim().to_string()),
        customer_phone: clean_phone,
        rating: req.rating,
        comments: req.comments.map(|s| s.trim().to_string()),
    };

    let feedback =
        FeedbackRepository::create_feedback(&pool, req.restaurant_id, create_req).await?;

    Ok(Json(ApiResponse::success(feedback)))
}

pub async fn get_public_feedback(
    State(pool): State<PgPool>,
    Query(q): Query<RestaurantIdQuery>,
) -> Result<Json<ApiResponse<Vec<serde_json::Value>>>, AppError> {
    let list = FeedbackRepository::list_public_feedback(&pool, q.rid).await?;
    let reviews = list
        .into_iter()
        .map(|review| {
            serde_json::json!({
                "id": review.id, "customer_name": review.customer_name, "rating": review.rating,
                "comments": review.comments, "created_at": review.created_at
            })
        })
        .collect();
    Ok(Json(ApiResponse::success(reviews)))
}

// ─── Handler 7: Public Active Offers/Coupons ─────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct PublicCouponsQuery {
    pub rid: Uuid,
    pub phone: Option<String>,
}

fn require_verified_phone(
    user: &crate::auth::AuthenticatedUser,
    phone: &str,
) -> Result<(), AppError> {
    fn normalize(value: &str) -> Option<String> {
        let digits: String = value.chars().filter(char::is_ascii_digit).collect();
        match digits.len() {
            10 => Some(format!("91{digits}")),
            12 if digits.starts_with("91") => Some(digits),
            _ => None,
        }
    }
    let verified = user.claims.phone.as_deref().and_then(normalize);
    if verified.is_none() || verified != normalize(phone) {
        return Err(AppError::Forbidden(
            "Verify this mobile number to access the diner account.".into(),
        ));
    }
    Ok(())
}

async fn load_customer_coupons(
    pool: &PgPool,
    rid: Uuid,
    phone_num: &str,
) -> Vec<crate::models::coupon::Coupon> {
    sqlx::query_as::<_, crate::models::coupon::Coupon>(
        r#"
        SELECT c.id, c.restaurant_id, c.code, c.description,
               c.discount_type::text AS discount_type,
               c.discount_value::float8 AS discount_value,
               c.min_order_amount_paise, c.max_discount_amount_paise, c.one_time_per_customer,
               c.is_active, c.start_date, c.end_date, c.created_at, c.updated_at
        FROM coupons c
        INNER JOIN coupon_assignments ca ON ca.coupon_id = c.id
        INNER JOIN customers cust ON cust.id = ca.customer_id
        WHERE c.restaurant_id = $1
          AND ca.status='ACTIVE' AND ca.redemptions_used<ca.max_redemptions AND now() BETWEEN c.valid_from AND c.valid_until
          AND c.is_active = true
          AND (
            cust.phone = $2
            OR cust.phone_e164 = $2
            OR RIGHT(cust.phone, 10) = RIGHT($2, 10)
          )
        ORDER BY c.created_at DESC
        "#,
    )
    .bind(rid)
    .bind(phone_num)
    .fetch_all(pool)
    .await
    .unwrap_or_default()
}

pub async fn get_public_coupons(
    user: crate::auth::AuthenticatedUser,
    State(pool): State<PgPool>,
    Query(q): Query<PublicCouponsQuery>,
) -> Result<Json<ApiResponse<Vec<crate::models::coupon::Coupon>>>, AppError> {
    require_verified_phone(&user, q.phone.as_deref().unwrap_or(""))?;
    let clean_phone = q
        .phone
        .as_deref()
        .map(|p| p.chars().filter(|c| c.is_ascii_digit()).collect::<String>())
        .filter(|p| p.len() >= 10);

    let Some(phone_num) = clean_phone else {
        // Without a valid linked customer phone, return no coupons (only customer-held coupons are shown)
        return Ok(Json(ApiResponse::success(vec![])));
    };

    let coupons = load_customer_coupons(&pool, q.rid, &phone_num).await;
    Ok(Json(ApiResponse::success(coupons)))
}

// ─── Handler 8: Public Restaurant Info & Metadata ────────────────────────────

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct PublicRestaurantInfo {
    pub id: Uuid,
    pub name: String,
    pub tagline: Option<String>,
    pub description: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub address: Option<String>,
    pub city: Option<String>,
    pub state: Option<String>,
    pub currency_symbol: String,
    pub gst_rate: f64,
    pub service_charge_rate: f64,
    #[sqlx(default)]
    pub google_review_url: Option<String>,
    #[sqlx(default)]
    pub is_pos_online: bool,
    #[sqlx(default)]
    pub restaurant_status: String,
}

pub async fn get_public_restaurant_info(
    State(pool): State<PgPool>,
    Query(q): Query<RestaurantIdQuery>,
) -> Result<Json<ApiResponse<PublicRestaurantInfo>>, AppError> {
    let mut info = sqlx::query_as::<_, PublicRestaurantInfo>(
        r#"
        SELECT id, name, tagline, description, phone, email, address, city, state,
               currency_symbol,
               COALESCE(gst_rate, 5.0)::float8 AS gst_rate,
               COALESCE(service_charge_rate, 0.0)::float8 AS service_charge_rate,
               google_review_url,
               false AS is_pos_online,
               'ONLINE'::text AS restaurant_status
        FROM restaurants
        WHERE id = $1
        "#,
    )
    .bind(q.rid)
    .fetch_optional(&pool)
    .await?
    .ok_or_else(|| AppError::NotFound("Restaurant not found".to_string()))?;

    let is_online =
        crate::gateway::GatewayHeartbeatClient::is_restaurant_online(&pool, q.rid).await;

    info.is_pos_online = is_online;
    info.restaurant_status = if is_online {
        "ONLINE".to_string()
    } else {
        "OFFLINE".to_string()
    };

    Ok(Json(ApiResponse::success(info)))
}

// ─── Handler 9: Public Tables List ───────────────────────────────────────────

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct PublicTableSummary {
    pub qr_token: String,
    pub id: Uuid,
    pub number: String,
    pub table_number: Option<String>,
    pub section: String,
    pub capacity: i32,
    pub status: String,
    pub ordering_enabled: bool,
}

pub async fn list_public_tables(
    State(pool): State<PgPool>,
    Query(q): Query<RestaurantIdQuery>,
) -> Result<Json<ApiResponse<Vec<PublicTableSummary>>>, AppError> {
    let tables = sqlx::query_as::<_, PublicTableSummary>(
        r#"
        SELECT id, qr_token, number, table_number, section, capacity,
               status::text AS status, ordering_enabled
        FROM tables
        WHERE restaurant_id = $1
        ORDER BY number ASC
        "#,
    )
    .bind(q.rid)
    .fetch_all(&pool)
    .await?;

    Ok(Json(ApiResponse::success(tables)))
}

// ─── Handler 10: Public Loyalty Milestone Policy & Customer Loyalty Progress ──

#[derive(Debug, Deserialize)]
pub struct CustomerLoyaltyQuery {
    pub rid: Uuid,
    pub phone: String,
}

#[derive(Debug, Serialize)]
pub struct PublicLoyaltyMilestoneConfig {
    pub target_visits: i32,
    pub reward_type: String,
    pub discount_percent: Option<f64>,
    pub max_discount_paise: Option<i64>,
    pub flat_discount_paise: Option<i64>,
    pub coupon_code: String,
    pub title: String,
    pub description: String,
    pub is_active: bool,
}

#[derive(Debug, Serialize)]
pub struct PublicCustomerLoyaltyResponse {
    pub loyalty_points: i64,
    pub phone: String,
    pub name: Option<String>,
    pub visit_count: i32,
    pub lifetime_visits: i32,
    pub next_milestone_visits: i32,
    pub loyalty_tier: String,
    pub target_visits: i32,
    pub milestone_unlocked: bool,
    pub eligible_coupon_code: String,
    pub reward_title: String,
    pub reward_description: String,
    pub discount_percent: Option<f64>,
    pub max_discount_paise: Option<i64>,
}

pub async fn get_public_loyalty_config(
    State(pool): State<PgPool>,
    Query(q): Query<RestaurantIdQuery>,
) -> Result<Json<ApiResponse<PublicLoyaltyMilestoneConfig>>, AppError> {
    let policy: serde_json::Value =
        sqlx::query_scalar("SELECT config FROM reward_policy WHERE restaurant_id=$1")
            .bind(q.rid)
            .fetch_optional(&pool)
            .await?
            .unwrap_or_default();
    let text = |key: &str| policy[key].as_str().unwrap_or_default().to_owned();
    Ok(Json(ApiResponse::success(PublicLoyaltyMilestoneConfig {
        target_visits: policy["targetVisits"].as_i64().unwrap_or(7).clamp(1, 1000) as i32,
        reward_type: text("rewardType"),
        discount_percent: policy["discountPercent"].as_f64(),
        max_discount_paise: policy["maxDiscountPaise"].as_i64(),
        flat_discount_paise: policy["flatDiscountPaise"].as_i64(),
        coupon_code: text("couponCode"),
        title: text("title"),
        description: text("description"),
        is_active: policy["isActive"].as_bool().unwrap_or(false),
    })))
}

pub async fn get_public_customer_name(
    State(pool): State<PgPool>,
    Query(q): Query<CustomerLoyaltyQuery>,
) -> Result<Json<ApiResponse<serde_json::Value>>, AppError> {
    let clean_phone: String = q.phone.chars().filter(|c| c.is_ascii_digit()).collect();
    if clean_phone.len() < 10 {
        return Ok(Json(ApiResponse::success(
            serde_json::json!({ "name": null }),
        )));
    }
    let last10 = &clean_phone[clean_phone.len() - 10..];
    let e164 = format!("+91{last10}");

    let mut name: Option<String> = sqlx::query_scalar(
        r#"
        SELECT NULLIF(TRIM(name), '')
        FROM customers
        WHERE restaurant_id = $1
          AND (phone = $2 OR phone_e164 = $2 OR phone = $3 OR phone_e164 = $3 OR RIGHT(phone, 10) = $2)
          AND name IS NOT NULL AND TRIM(name) != ''
        ORDER BY updated_at DESC
        LIMIT 1
        "#,
    )
    .bind(q.rid)
    .bind(last10)
    .bind(&e164)
    .fetch_optional(&pool)
    .await?
    .flatten();

    if name.is_none() {
        name = sqlx::query_scalar(
            r#"
            SELECT NULLIF(TRIM(customer_name), '')
            FROM orders
            WHERE restaurant_id = $1
              AND RIGHT(COALESCE(NULLIF(customer_phone_e164, ''), customer_phone), 10) = $2
              AND customer_name IS NOT NULL AND TRIM(customer_name) != ''
            ORDER BY created_at DESC
            LIMIT 1
            "#,
        )
        .bind(q.rid)
        .bind(last10)
        .fetch_optional(&pool)
        .await?
        .flatten();
    }

    Ok(Json(ApiResponse::success(
        serde_json::json!({ "name": name }),
    )))
}

#[derive(Debug, Serialize)]
pub struct PublicCustomerSummaryResponse {
    pub loyalty: PublicCustomerLoyaltyResponse,
    pub coupons: Vec<crate::models::coupon::Coupon>,
}

pub async fn get_public_customer_loyalty(
    user: crate::auth::AuthenticatedUser,
    State(pool): State<PgPool>,
    Query(q): Query<CustomerLoyaltyQuery>,
) -> Result<Json<ApiResponse<PublicCustomerLoyaltyResponse>>, AppError> {
    require_verified_phone(&user, &q.phone)?;
    let clean_phone: String = q.phone.chars().filter(|c| c.is_ascii_digit()).collect();
    let loyalty = load_customer_loyalty_data(&pool, q.rid, &clean_phone).await?;
    Ok(Json(ApiResponse::success(loyalty)))
}

pub async fn get_public_customer_summary(
    State(pool): State<PgPool>,
    Query(q): Query<CustomerLoyaltyQuery>,
) -> Result<Json<ApiResponse<PublicCustomerSummaryResponse>>, AppError> {
    let clean_phone: String = q.phone.chars().filter(|c| c.is_ascii_digit()).collect();
    if clean_phone.len() < 10 {
        return Err(AppError::BadRequest("Valid 10-digit phone required".into()));
    }
    let loyalty = load_customer_loyalty_data(&pool, q.rid, &clean_phone).await?;
    let coupons = load_customer_coupons(&pool, q.rid, &clean_phone).await;
    Ok(Json(ApiResponse::success(PublicCustomerSummaryResponse {
        loyalty,
        coupons,
    })))
}

async fn load_customer_loyalty_data(
    pool: &PgPool,
    rid: Uuid,
    clean_phone: &str,
) -> Result<PublicCustomerLoyaltyResponse, AppError> {
    #[derive(sqlx::FromRow)]
    struct CustomerLoyaltyRow {
        name: Option<String>,
        visit_count: Option<i32>,
        loyalty_tier: Option<String>,
    }

    // Query customer from database by phone or phone_e164
    let row = sqlx::query_as::<_, CustomerLoyaltyRow>(
        r#"
        SELECT name,
               COALESCE(visit_count, total_orders, 0) AS visit_count,
               COALESCE(loyalty_tier::text, 'BRONZE') AS loyalty_tier
        FROM customers
        WHERE restaurant_id = $1
          AND (
            phone = $2
            OR phone_e164 = $2
            OR phone = $3
            OR phone_e164 = $3
            OR RIGHT(phone, 10) = RIGHT($2, 10)
          )
        ORDER BY updated_at DESC
        LIMIT 1
        "#,
    )
    .bind(rid)
    .bind(clean_phone)
    .bind(format!("+91{}", clean_phone.trim_start_matches("91")))
    .fetch_optional(pool)
    .await?;

    let policy: serde_json::Value =
        sqlx::query_scalar("SELECT config FROM reward_policy WHERE restaurant_id=$1")
            .bind(rid)
            .fetch_optional(pool)
            .await?
            .unwrap_or_default();
    let target_visits = policy["targetVisits"].as_i64().unwrap_or(7).clamp(1, 1000) as i32;
    let (mut name, mut visits, tier) = match row {
        Some(r) => (
            r.name.filter(|n| !n.trim().is_empty()),
            r.visit_count.unwrap_or(0),
            r.loyalty_tier.unwrap_or_else(|| "BRONZE".to_string()),
        ),
        None => (None, 0, "BRONZE".to_string()),
    };

    // Fallback: If customer record did not have a name, look for recent order under this phone
    if name.is_none() {
        if let Ok(Some(order_name)) = sqlx::query_scalar::<_, String>(
            r#"
            SELECT customer_name
            FROM orders
            WHERE restaurant_id = $1
              AND (
                customer_phone = $2
                OR customer_phone_e164 = $2
                OR RIGHT(customer_phone, 10) = RIGHT($2, 10)
              )
              AND customer_name IS NOT NULL
              AND TRIM(customer_name) != ''
            ORDER BY created_at DESC
            LIMIT 1
            "#,
        )
        .bind(rid)
        .bind(clean_phone)
        .fetch_optional(pool)
        .await
        {
            name = Some(order_name);
        }
    }

    let recorded: i32 = sqlx::query_scalar(
        "SELECT count(DISTINCT coalesce(seating_session_id::text,id::text))::int FROM orders WHERE restaurant_id=$1 AND right(coalesce(nullif(customer_phone_e164,''),customer_phone),10)=right($2,10) AND upper(coalesce(status::text,''))!='CANCELLED' AND (upper(coalesce(payment_status::text,''))='COMPLETED' OR upper(coalesce(status::text,''))='COMPLETED')"
    ).bind(rid).bind(clean_phone).fetch_one(pool).await?;
    visits = visits.max(recorded);

    let loyalty_points: i64 = sqlx::query_scalar("SELECT (COALESCE(SUM(p.amount_paise),0)::bigint - (SELECT coalesce(sum(r.refund_amount_paise),0)::bigint FROM refunds r JOIN orders x ON x.id=r.order_id WHERE x.restaurant_id=$1 AND right(x.customer_phone_e164,10)=right($2,10) AND lower(r.status::text)='completed'))/1000 FROM payments p JOIN orders o ON o.id=p.order_id WHERE o.restaurant_id=$1 AND right(o.customer_phone_e164,10)=right($2,10) AND lower(p.status::text)='completed'").bind(rid).bind(clean_phone).fetch_one(pool).await?;
    let tier = policy["tierVisits"]
        .as_object()
        .and_then(|tiers| {
            tiers
                .iter()
                .filter_map(|(name, v)| Some((v.as_i64()?, name)))
                .filter(|(min, _)| *min <= i64::from(visits))
                .max_by_key(|(min, _)| *min)
                .map(|(_, name)| name.clone())
        })
        .unwrap_or(tier);
    let eligible_coupon_code = policy["couponCode"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("VISIT7FREE")
        .to_string();
    let milestones_redeemed: i32 = sqlx::query_scalar(
        r#"
        SELECT COALESCE(SUM(ca.redemptions_used), 0)::int
        FROM coupon_assignments ca
        JOIN coupons c ON c.id = ca.coupon_id
        JOIN customers cust ON cust.id = ca.customer_id
        WHERE ca.restaurant_id = $1
          AND RIGHT(COALESCE(NULLIF(cust.phone_e164, ''), cust.phone), 10) = RIGHT($2, 10)
          AND UPPER(c.code) = UPPER($3)
        "#,
    )
    .bind(rid)
    .bind(clean_phone)
    .bind(&eligible_coupon_code)
    .fetch_one(pool)
    .await
    .unwrap_or(0);
    let redeemed:i64=sqlx::query_scalar("SELECT count(*) FROM points_rewards r JOIN customers c ON c.id=r.customer_id WHERE r.restaurant_id=$1 AND right(c.phone,10)=right($2,10)").bind(rid).bind(clean_phone).fetch_one(pool).await?;
    let loyalty_points = (loyalty_points - redeemed * 1000).max(0);

    let cycle_visits = (visits - milestones_redeemed * target_visits).max(0);
    let next_milestone_visits = (milestones_redeemed + 1) * target_visits;
    let milestone_unlocked = cycle_visits >= target_visits;

    Ok(PublicCustomerLoyaltyResponse {
        loyalty_points,
        phone: mask_phone(clean_phone),
        name,
        visit_count: cycle_visits,
        lifetime_visits: visits,
        next_milestone_visits,
        loyalty_tier: tier,
        target_visits,
        milestone_unlocked,
        eligible_coupon_code,
        reward_title: "7th Visit Celebration Reward".to_string(),
        reward_description:
            "Enjoy 50% OFF your bill (up to ₹500) as a special thank-you on your 7th dining visit."
                .to_string(),
        discount_percent: Some(50.0),
        max_discount_paise: Some(50000),
    })
}

// ─── Handler 11: Public Customer Profile Update ──────────────────────────────

#[derive(Debug, Deserialize)]
pub struct UpdateCustomerProfileRequest {
    pub restaurant_id: Uuid,
    pub phone: String,
    pub name: String,
}

pub async fn update_public_customer_profile(
    user: crate::auth::AuthenticatedUser,
    State(pool): State<PgPool>,
    Json(req): Json<UpdateCustomerProfileRequest>,
) -> Result<Json<ApiResponse<PublicCustomerLoyaltyResponse>>, AppError> {
    require_verified_phone(&user, &req.phone)?;
    let (clean_phone, e164) = normalize_public_phone(&req.phone)?;
    let trimmed_name = req.name.trim().to_string();

    if trimmed_name.is_empty() {
        return Err(AppError::BadRequest("Name cannot be empty".to_string()));
    }

    // Deduplicate on (restaurant_id, phone_e164) / phone before upserting
    let updated = sqlx::query(
        r#"
        UPDATE customers
        SET name = $1,
            phone = $3,
            phone_e164 = $4,
            updated_at = NOW()
        WHERE restaurant_id = $2
          AND (phone_e164 = $4 OR RIGHT(phone, 10) = RIGHT($3, 10))
        "#,
    )
    .bind(&trimmed_name)
    .bind(req.restaurant_id)
    .bind(&clean_phone)
    .bind(&e164)
    .execute(&pool)
    .await?;

    if updated.rows_affected() == 0 {
        sqlx::query(
            r#"
            INSERT INTO customers (restaurant_id, name, phone, phone_e164, updated_at)
            VALUES ($1, $2, $3, $4, NOW())
            ON CONFLICT (restaurant_id, phone) DO UPDATE
            SET name = EXCLUDED.name,
                phone_e164 = COALESCE(EXCLUDED.phone_e164, customers.phone_e164),
                updated_at = NOW()
            "#,
        )
        .bind(req.restaurant_id)
        .bind(&trimmed_name)
        .bind(&clean_phone)
        .bind(&e164)
        .execute(&pool)
        .await?;
    }

    // Also update any orders under this phone that had no name or older name
    let _ = sqlx::query(
        r#"
        UPDATE orders
        SET customer_name = $1
        WHERE restaurant_id = $2
          AND (customer_phone = $3 OR customer_phone_e164 = $3 OR RIGHT(customer_phone, 10) = RIGHT($3, 10))
          AND (customer_name IS NULL OR customer_name = '' OR customer_name = 'Guest')
        "#,
    )
    .bind(&trimmed_name)
    .bind(req.restaurant_id)
    .bind(&clean_phone)
    .execute(&pool)
    .await;

    // Return the updated loyalty response
    get_public_customer_loyalty(
        user,
        State(pool),
        Query(CustomerLoyaltyQuery {
            rid: req.restaurant_id,
            phone: clean_phone,
        }),
    )
    .await
}

/// A private checkout receipt reveals only the state of its own ticket.
pub async fn guest_order_status(
    State(pool): State<PgPool>,
    Path(key): Path<Uuid>,
) -> Result<Json<ApiResponse<serde_json::Value>>, AppError> {
    let (accepted, status, settled): (bool, String, bool) = sqlx::query_as("SELECT r.received_at IS NOT NULL,o.status,lower(o.payment_status::text)='paid' AND NOT EXISTS(SELECT 1 FROM orders sibling WHERE sibling.restaurant_id=o.restaurant_id AND sibling.seating_session_id=o.seating_session_id AND lower(sibling.status::text)<>'cancelled' AND lower(sibling.payment_status::text) NOT IN ('paid','refunded')) FROM guest_order_receipts r JOIN orders o ON o.id=r.order_id WHERE r.request_id=$1")
        .bind(key).fetch_optional(&pool).await?.ok_or_else(|| AppError::NotFound("Receipt unavailable".into()))?;
    Ok(Json(ApiResponse::success(
        json!({"accepted":accepted,"settled":settled,"status":if accepted {status} else {"pending".into()}}),
    )))
}

#[derive(Deserialize)]
pub struct PointsClaim {
    restaurant_id: Uuid,
    phone: String,
    request_id: Uuid,
}
pub async fn claim_points(
    user: crate::auth::AuthenticatedUser,
    State(pool): State<PgPool>,
    Json(req): Json<PointsClaim>,
) -> Result<Json<ApiResponse<bool>>, AppError> {
    require_verified_phone(&user, &req.phone)?;
    let mut tx = pool.begin().await?;
    let customer:Uuid=sqlx::query_scalar("SELECT id FROM customers WHERE restaurant_id=$1 AND right(phone,10)=right($2,10) ORDER BY updated_at DESC LIMIT 1 FOR UPDATE").bind(req.restaurant_id).bind(&req.phone).fetch_optional(&mut *tx).await?.ok_or_else(||AppError::BadRequest("Customer unavailable".into()))?;
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM points_rewards WHERE request_id=$1 AND customer_id=$2)",
    )
    .bind(req.request_id)
    .bind(customer)
    .fetch_one(&mut *tx)
    .await?
    {
        return Ok(Json(ApiResponse::success(true)));
    }
    let points:i64=sqlx::query_scalar("SELECT (COALESCE(SUM(p.amount_paise),0)::bigint - (SELECT coalesce(sum(r.refund_amount_paise),0)::bigint FROM refunds r JOIN orders x ON x.id=r.order_id WHERE x.restaurant_id=$1 AND right(x.customer_phone_e164,10)=right($2,10) AND lower(r.status::text)='completed'))/1000-(SELECT count(*)*1000 FROM points_rewards WHERE customer_id=$3) FROM payments p JOIN orders o ON o.id=p.order_id WHERE o.restaurant_id=$1 AND right(o.customer_phone_e164,10)=right($2,10) AND lower(p.status::text)='completed'").bind(req.restaurant_id).bind(&req.phone).bind(customer).fetch_one(&mut *tx).await?;
    if points < 1000 {
        return Err(AppError::BadRequest("1000 points required".into()));
    }
    let coupon:Uuid=sqlx::query_scalar("SELECT c.id FROM reward_policy r JOIN coupons c ON c.restaurant_id=r.restaurant_id AND upper(c.code)=upper(r.config->>'pointsCouponCode') WHERE r.restaurant_id=$1 AND c.is_active AND now() BETWEEN c.valid_from AND c.valid_until").bind(req.restaurant_id).fetch_optional(&mut *tx).await?.ok_or_else(||AppError::BadRequest("Points reward is unavailable".into()))?;
    sqlx::query("INSERT INTO points_rewards(request_id,restaurant_id,customer_id,coupon_id) VALUES($1,$2,$3,$4)")
        .bind(req.request_id)
        .bind(req.restaurant_id)
        .bind(customer)
        .bind(coupon)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO coupon_assignments(restaurant_id,customer_id,coupon_id,max_redemptions,status) VALUES($1,$2,$3,1,'ACTIVE') ON CONFLICT(coupon_id,customer_id) DO UPDATE SET max_redemptions=coupon_assignments.max_redemptions+1,status='ACTIVE'").bind(req.restaurant_id).bind(customer).bind(coupon).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(ApiResponse::success(true)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        auth::SupabaseClaims,
        config::{AppConfig, AppState},
        routes::create_router,
    };
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use jsonwebtoken::{encode, EncodingKey, Header};
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;

    fn test_state() -> AppState {
        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://postgres:postgres@127.0.0.1:5432/hotel_crm_test")
            .expect("lazy pool");
        AppState {
            pool,
            config: AppConfig {
                port: 3000,
                database_url: "postgres://postgres:postgres@127.0.0.1:5432/hotel_crm_test".into(),
                local_database_url: None,
                device_sync_url: None,
                device_sync_token: None,
                is_offline_first: false,
                supabase_jwt_secret: "test-jwt-secret-with-at-least-32-characters".into(),
                supabase_url: None,
                allowed_origins: vec!["http://localhost:4200".into()],
                environment: "production".into(),
                allow_dev_auth: false,
            },
        }
    }

    fn sign_diner_token(secret: &str, phone: Option<&str>) -> String {
        let claims = SupabaseClaims {
            sub: Uuid::new_v4().to_string(),
            email: None,
            phone: phone.map(str::to_string),
            role: Some("authenticated".to_string()),
            aud: Some("authenticated".to_string()),
            iss: None,
            app_metadata: None,
            user_metadata: None,
            exp: chrono::Utc::now().timestamp() + 3600,
            iat: Some(chrono::Utc::now().timestamp()),
        };
        encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(secret.as_bytes()),
        )
        .expect("jwt encode")
    }

    #[test]
    fn mask_phone_masks_leading_digits() {
        assert_eq!(mask_phone("9876543210"), "******3210");
        assert_eq!(mask_phone("+91 98765-43210"), "********3210");
        assert_eq!(mask_phone("1234"), "****");
    }

    #[test]
    fn require_verified_phone_enforces_matching_phone_claim() {
        let user_with_phone = crate::auth::AuthenticatedUser {
            user_id: Uuid::new_v4(),
            email: None,
            role: "authenticated".into(),
            claims: SupabaseClaims {
                sub: Uuid::new_v4().to_string(),
                email: None,
                phone: Some("+919876543210".into()),
                role: Some("authenticated".into()),
                aud: Some("authenticated".into()),
                iss: None,
                app_metadata: None,
                user_metadata: None,
                exp: chrono::Utc::now().timestamp() + 3600,
                iat: None,
            },
        };
        assert!(require_verified_phone(&user_with_phone, "9876543210").is_ok());
        assert!(require_verified_phone(&user_with_phone, "919876543210").is_ok());
        assert!(matches!(
            require_verified_phone(&user_with_phone, "9999988888"),
            Err(AppError::Forbidden(_))
        ));

        let user_without_phone = crate::auth::AuthenticatedUser {
            claims: SupabaseClaims {
                phone: None,
                ..user_with_phone.claims
            },
            ..user_with_phone
        };
        assert!(matches!(
            require_verified_phone(&user_without_phone, "9876543210"),
            Err(AppError::Forbidden(_))
        ));
    }

    #[test]
    fn rate_limiter_enforces_window_and_resets_after_expiry() {
        let store = Mutex::new(HashMap::new());
        let start = Instant::now();
        let window = Duration::from_secs(60);

        assert!(check_rate_limit_in(&store, "ip:1.2.3.4", 2, window, start).is_ok());
        assert!(check_rate_limit_in(&store, "ip:1.2.3.4", 2, window, start).is_ok());
        assert!(matches!(
            check_rate_limit_in(&store, "ip:1.2.3.4", 2, window, start),
            Err(AppError::TooManyRequests(_))
        ));
        // Different key is unaffected
        assert!(check_rate_limit_in(&store, "ip:5.6.7.8", 2, window, start).is_ok());
        // After window expires, counter resets
        let after_window = start + Duration::from_secs(61);
        assert!(check_rate_limit_in(&store, "ip:1.2.3.4", 2, window, after_window).is_ok());
    }

    #[tokio::test]
    async fn public_customer_endpoints_reject_unauthenticated_and_mismatched_phone() {
        let state = test_state();
        let rid = Uuid::new_v4();
        let other_token =
            sign_diner_token(&state.config.supabase_jwt_secret, Some("+919999900000"));

        for path in [
            format!("/public/customer-lookup?rid={rid}&phone=9876543210"),
            format!("/public/customer/loyalty?rid={rid}&phone=9876543210"),
            format!("/public/coupons?rid={rid}&phone=9876543210"),
        ] {
            let app = create_router(state.clone());
            let unauth = app
                .oneshot(Request::builder().uri(&path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

            let app = create_router(state.clone());
            let wrong_phone = app
                .oneshot(
                    Request::builder()
                        .uri(&path)
                        .header("authorization", format!("Bearer {other_token}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(wrong_phone.status(), StatusCode::FORBIDDEN);
        }

        let profile_body = serde_json::json!({
            "restaurant_id": rid,
            "phone": "9876543210",
            "name": "Test Guest"
        })
        .to_string();
        let app = create_router(state.clone());
        let unauth_profile = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/public/customer/profile")
                    .header("content-type", "application/json")
                    .body(Body::from(profile_body.clone()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(unauth_profile.status(), StatusCode::UNAUTHORIZED);

        let app = create_router(state);
        let wrong_profile = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/public/customer/profile")
                    .header("content-type", "application/json")
                    .header("authorization", format!("Bearer {other_token}"))
                    .body(Body::from(profile_body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(wrong_profile.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn public_reservation_submission_enforces_rate_limit() {
        let state = test_state();
        let rid = Uuid::new_v4();
        let payload = serde_json::json!({
            "restaurant_id": rid,
            "customer_name": "Rate Test",
            "customer_phone": "9811122233",
            "guest_count": 2,
            "reservation_time": "2020-01-01T12:00:00Z"
        })
        .to_string();

        for attempt in 0..3 {
            let app = create_router(state.clone());
            let res = app
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/public/reservations")
                        .header("content-type", "application/json")
                        .header("x-forwarded-for", "203.0.113.42")
                        .body(Body::from(payload.clone()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                res.status(),
                StatusCode::BAD_REQUEST,
                "attempt {attempt} should pass rate limit and fail on past timestamp"
            );
        }

        let app = create_router(state);
        let throttled = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/public/reservations")
                    .header("content-type", "application/json")
                    .header("x-forwarded-for", "203.0.113.42")
                    .body(Body::from(payload))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(throttled.status(), StatusCode::TOO_MANY_REQUESTS);
    }

    #[test]
    fn normalize_public_phone_and_idempotency_alias_and_operating_hours() {
        assert_eq!(
            normalize_public_phone("+91 98765-43210").unwrap(),
            ("9876543210".into(), "+919876543210".into())
        );
        assert_eq!(
            normalize_public_phone("09876543210").unwrap(),
            ("9876543210".into(), "+919876543210".into())
        );
        assert!(normalize_public_phone("12345").is_err());

        let key = Uuid::new_v4();
        let json_payload = serde_json::json!({
            "idempotency_key": key,
            "restaurant_id": Uuid::new_v4(),
            "customer_name": "Guest",
            "customer_phone": "+91 98765-43210",
            "items": []
        });
        let parsed: PublicCreateOrderRequest = serde_json::from_value(json_payload).unwrap();
        assert_eq!(parsed.request_id, Some(key));

        // 13:30 UTC = 19:00 IST (within 08:00 - 23:00)
        let ok_time = chrono::DateTime::parse_from_rfc3339("2026-12-22T13:30:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        assert!(check_operating_hours_window(ok_time, Some("Asia/Kolkata"), 8, 0, 23, 0).is_ok());

        // 20:00 UTC = 01:30 IST (outside 08:00 - 23:00)
        let closed_time = chrono::DateTime::parse_from_rfc3339("2026-12-22T20:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        assert!(
            check_operating_hours_window(closed_time, Some("Asia/Kolkata"), 8, 0, 23, 0).is_err()
        );
    }
}

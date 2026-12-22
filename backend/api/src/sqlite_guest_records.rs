use super::{bad, ok, record, Response};
use crate::{
    error::AppError,
    models::{customer::*, feedback::*},
    routes::customer_routes::{CustomerSearchQuery, ReservationQuery},
    sqlite_staff::{identity, StaffState},
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    routing::{get, post, put},
    Json, Router,
};
use chrono::{DateTime, FixedOffset, Timelike, Utc};
use serde_json::{json, Value};
use uuid::Uuid;

pub(crate) fn normalize_phone(raw: &str) -> Option<String> {
    let digits: String = raw
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '(' | ')' | '+'))
        .collect();
    let normalized = if digits.len() == 12 && digits.starts_with("91") {
        &digits[2..]
    } else if digits.len() == 11 && digits.starts_with('0') {
        &digits[1..]
    } else {
        digits.as_str()
    };
    ((10..=15).contains(&normalized.len()) && normalized.bytes().all(|b| b.is_ascii_digit()))
        .then(|| normalized.to_owned())
}

fn parse_hm(value: Option<&Value>, default_hour: u32, default_min: u32) -> (u32, u32) {
    if let Some(s) = value.and_then(Value::as_str) {
        let mut parts = s.split(':');
        if let (Some(h), Some(m)) = (
            parts.next().and_then(|v| v.parse::<u32>().ok()),
            parts.next().and_then(|v| v.parse::<u32>().ok()),
        ) {
            if h <= 23 && m <= 59 {
                return (h, m);
            }
        }
    }
    (default_hour, default_min)
}

async fn validate_operating_hours(
    pool: &sqlx::SqlitePool,
    rid: &str,
    reservation_time: DateTime<Utc>,
) -> Result<(), AppError> {
    let tz: Option<String> = sqlx::query_scalar("SELECT timezone FROM restaurants WHERE id=?1")
        .bind(rid)
        .fetch_optional(pool)
        .await?;
    let policy_raw: Option<String> =
        sqlx::query_scalar("SELECT config FROM reward_policy WHERE restaurant_id=?1")
            .bind(rid)
            .fetch_optional(pool)
            .await?;
    let policy: Value = policy_raw
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(Value::Null);
    let hours = &policy["operatingHours"];
    let (open_h, open_m) = parse_hm(hours.get("open"), 8, 0);
    let (close_h, close_m) = parse_hm(hours.get("close"), 23, 0);

    let offset_secs = match tz.as_deref().unwrap_or("Asia/Kolkata") {
        "UTC" | "Etc/UTC" => 0,
        _ => 5 * 3600 + 30 * 60,
    };
    let offset =
        FixedOffset::east_opt(offset_secs).unwrap_or_else(|| FixedOffset::east_opt(0).unwrap());
    let local = reservation_time.with_timezone(&offset);
    let minutes = local.hour() * 60 + local.minute();
    let open_mins = open_h * 60 + open_m;
    let close_mins = close_h * 60 + close_m;
    let within = if open_mins <= close_mins {
        minutes >= open_mins && minutes <= close_mins
    } else {
        minutes >= open_mins || minutes <= close_mins
    };
    if !within {
        return Err(bad(&format!(
            "Reservations are only accepted during operating hours ({open_h:02}:{open_m:02} - {close_h:02}:{close_m:02})"
        )));
    }
    Ok(())
}

async fn check_table_conflict(
    pool: &sqlx::SqlitePool,
    rid: &str,
    table_id: &str,
    reservation_time_rfc3339: &str,
    exclude_id: Option<&str>,
) -> Result<(), AppError> {
    let conflict: bool = sqlx::query_scalar(
        "SELECT EXISTS(
            SELECT 1 FROM reservations
            WHERE restaurant_id=?1
              AND table_id=?2
              AND (?3 IS NULL OR id!=?3)
              AND lower(status) IN ('pending','confirmed','seated')
              AND abs(julianday(reservation_time) - julianday(?4)) * 1440.0 < 90.0
        )",
    )
    .bind(rid)
    .bind(table_id)
    .bind(exclude_id)
    .bind(reservation_time_rfc3339)
    .fetch_one(pool)
    .await?;
    if conflict {
        return Err(AppError::Conflict(
            "Table is already reserved for that time slot".into(),
        ));
    }
    Ok(())
}

pub(super) fn routes() -> Router<StaffState> {
    Router::new()
        .route("/api/v1/customers", get(customers).post(customer))
        .route("/api/v1/customers/:id/points", post(points))
        .route("/api/v1/reservations", get(reservations).post(reserve))
        .route("/api/v1/reservations/:id/status", put(reservation_status))
        .route("/api/v1/feedback", get(feedback).post(submit))
        .route("/api/v1/feedback/:id/reply", put(reply))
        .route("/api/v1/feedback/:id/visibility", put(visibility))
}
async fn customers(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<CustomerSearchQuery>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let limit = q.limit.unwrap_or(200).clamp(1, 1000);
    let offset = q.offset.unwrap_or(0).max(0);
    let rows=sqlx::query("SELECT * FROM customers WHERE restaurant_id=?1 AND id IN (SELECT id FROM customer_phone_lookup WHERE length(digits) BETWEEN 10 AND 15 AND digits NOT GLOB '*[^0-9]*') AND (?2 IS NULL OR instr(lower(name),lower(?2))>0 OR instr(phone,?2)>0) ORDER BY name LIMIT ?3 OFFSET ?4").bind(rid).bind(q.search).bind(limit).bind(offset).fetch_all(&s.pool).await?;
    ok(json!(rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?))
}
async fn customer(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<CreateCustomerRequest>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let phone = normalize_phone(&req.phone).ok_or_else(|| bad("Name and phone required"))?;
    if req.name.trim().is_empty() {
        return Err(bad("Name and phone required"));
    }
    if let Some(existing_id) = sqlx::query_scalar::<_, String>(
        "SELECT id FROM customer_phone_lookup
         WHERE restaurant_id=?1
           AND (digits=?2 OR digits='91'||?2 OR ?2='91'||digits OR substr(digits,-10)=substr(?2,-10))
         ORDER BY id LIMIT 1",
    )
    .bind(&rid)
    .bind(&phone)
    .fetch_optional(&s.pool)
    .await?
    {
        let row = sqlx::query(
            "UPDATE customers
             SET name=?1,
                 email=coalesce(?2,email),
                 address=coalesce(?3,address),
                 notes=coalesce(?4,notes),
                 updated_at=CURRENT_TIMESTAMP
             WHERE id=?5 AND restaurant_id=?6
             RETURNING *",
        )
        .bind(req.name.trim())
        .bind(req.email)
        .bind(req.address)
        .bind(req.notes)
        .bind(existing_id)
        .bind(rid)
        .fetch_one(&s.pool)
        .await?;
        return ok(record(row)?);
    }
    let row = sqlx::query(
        "INSERT INTO customers(id,restaurant_id,name,phone,email,address,notes)
         VALUES(?,?,?,?,?,?,?)
         ON CONFLICT(restaurant_id,phone) DO UPDATE SET
             name=excluded.name,
             email=coalesce(excluded.email,customers.email),
             address=coalesce(excluded.address,customers.address),
             notes=coalesce(excluded.notes,customers.notes),
             updated_at=CURRENT_TIMESTAMP
         RETURNING *",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(rid)
    .bind(req.name.trim())
    .bind(&phone)
    .bind(req.email)
    .bind(req.address)
    .bind(req.notes)
    .fetch_one(&s.pool)
    .await?;
    ok(record(row)?)
}
async fn points(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<AwardPointsRequest>,
) -> Response {
    let rid = super::catalog_admin::manager(&s, &h).await?;
    let row=sqlx::query("UPDATE customers SET loyalty_points=loyalty_points+?1,updated_at=CURRENT_TIMESTAMP WHERE restaurant_id=?2 AND id=?3 AND loyalty_points+?1>=0 RETURNING *").bind(req.points).bind(rid).bind(id).fetch_optional(&s.pool).await?.ok_or_else(||bad("Invalid customer or points balance"))?;
    ok(record(row)?)
}
async fn reservations(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<ReservationQuery>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let limit = q.limit.unwrap_or(200).clamp(1, 1000);
    let offset = q.offset.unwrap_or(0).max(0);
    let rows=sqlx::query("SELECT * FROM reservations WHERE restaurant_id=?1 AND (?2 IS NULL OR julianday(reservation_time)>=julianday(?2)) ORDER BY reservation_time LIMIT ?3 OFFSET ?4").bind(rid).bind(q.from_time.map(|v|v.to_rfc3339())).bind(limit).bind(offset).fetch_all(&s.pool).await?;
    ok(json!(rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?))
}
async fn reserve(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<CreateReservationRequest>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    if req.guest_count <= 0 || req.customer_name.trim().is_empty() {
        return Err(bad("Provide the guest name and party size"));
    }
    let phone = normalize_phone(&req.customer_phone)
        .ok_or_else(|| bad("Provide a valid 10-digit mobile number"))?;
    validate_operating_hours(&s.pool, &rid, req.reservation_time).await?;
    let time_str = req.reservation_time.to_rfc3339();
    let table_id_str = req.table_id.map(|v| v.to_string());
    if let Some(ref tid) = table_id_str {
        check_table_conflict(&s.pool, &rid, tid, &time_str, None).await?;
    }
    let row=sqlx::query("INSERT INTO reservations(id,restaurant_id,table_id,customer_id,customer_name,customer_phone,guest_count,reservation_time,special_requests) SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9 WHERE (?3 IS NULL OR EXISTS(SELECT 1 FROM tables WHERE restaurant_id=?2 AND id=?3)) AND (?4 IS NULL OR EXISTS(SELECT 1 FROM customers WHERE restaurant_id=?2 AND id=?4)) RETURNING *").bind(Uuid::new_v4().to_string()).bind(rid).bind(table_id_str).bind(req.customer_id.map(|v|v.to_string())).bind(req.customer_name.trim()).bind(phone).bind(req.guest_count).bind(time_str).bind(req.special_requests).fetch_optional(&s.pool).await?.ok_or_else(||bad("Unknown table or customer"))?;
    ok(record(row)?)
}
async fn reservation_status(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdateReservationStatusRequest>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let status = req.status.map(|s| s.to_ascii_lowercase());
    if status.as_deref().is_some_and(|v| {
        !matches!(
            v,
            "pending" | "confirmed" | "seated" | "cancelled" | "no_show" | "completed"
        )
    }) {
        return Err(bad("Invalid reservation status"));
    }
    let table_id_str = req.table_id.map(|v| v.to_string());
    let current: Option<(Option<String>, String, String)> = sqlx::query_as(
        "SELECT table_id, reservation_time, lower(status) FROM reservations WHERE id=?1 AND restaurant_id=?2",
    )
    .bind(&id)
    .bind(&rid)
    .fetch_optional(&s.pool)
    .await?;
    let (existing_table, res_time, existing_status) =
        current.ok_or_else(|| bad("Unknown reservation or table"))?;
    let target_status = status.as_deref().unwrap_or(&existing_status);
    let target_table = table_id_str.as_deref().or(existing_table.as_deref());
    if matches!(target_status, "pending" | "confirmed" | "seated") {
        if let Some(tid) = target_table {
            check_table_conflict(&s.pool, &rid, tid, &res_time, Some(&id)).await?;
        }
    }
    let row=sqlx::query("UPDATE reservations SET status=coalesce(?1,status),table_id=coalesce(?2,table_id),updated_at=CURRENT_TIMESTAMP WHERE id=?3 AND restaurant_id=?4 AND (?2 IS NULL OR EXISTS(SELECT 1 FROM tables WHERE restaurant_id=?4 AND id=?2)) RETURNING *").bind(status).bind(table_id_str).bind(id).bind(rid).fetch_optional(&s.pool).await?.ok_or_else(||bad("Unknown reservation or table"))?;
    ok(record(row)?)
}
async fn feedback(State(s): State<StaffState>, h: HeaderMap) -> Response {
    super::catalog(
        s,
        h,
        "SELECT * FROM feedback WHERE restaurant_id=? ORDER BY created_at DESC",
    )
    .await
}
async fn submit(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<CreateFeedbackRequest>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    if !(1..=5).contains(&req.rating) {
        return Err(bad("Rating must be from 1 to 5"));
    }
    let row=sqlx::query("INSERT INTO feedback(id,restaurant_id,order_id,customer_name,customer_phone,rating,comments) SELECT ?1,?2,?3,?4,?5,?6,?7 WHERE ?3 IS NULL OR EXISTS(SELECT 1 FROM orders WHERE restaurant_id=?2 AND id=?3) RETURNING *").bind(Uuid::new_v4().to_string()).bind(rid).bind(req.order_id.map(|v|v.to_string())).bind(req.customer_name).bind(req.customer_phone).bind(req.rating).bind(req.comments).fetch_optional(&s.pool).await?.ok_or_else(||bad("Unknown order"))?;
    ok(record(row)?)
}
async fn reply(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<ReplyFeedbackRequest>,
) -> Response {
    let rid = super::catalog_admin::manager(&s, &h).await?;
    let row=sqlx::query("UPDATE feedback SET resolution_note=?,is_resolved=1,updated_at=CURRENT_TIMESTAMP WHERE id=? AND restaurant_id=? RETURNING *").bind(req.resolution_note).bind(id).bind(rid).fetch_optional(&s.pool).await?.ok_or_else(||bad("Unknown feedback"))?;
    ok(record(row)?)
}
async fn visibility(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<ToggleFeedbackVisibilityRequest>,
) -> Response {
    let rid = super::catalog_admin::manager(&s, &h).await?;
    let row=sqlx::query("UPDATE feedback SET is_public=?,updated_at=CURRENT_TIMESTAMP WHERE id=? AND restaurant_id=? RETURNING *").bind(req.is_public).bind(id).bind(rid).fetch_optional(&s.pool).await?.ok_or_else(||bad("Unknown feedback"))?;
    ok(record(row)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{to_bytes, Body},
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    async fn setup_app() -> (sqlx::SqlitePool, Router, String) {
        let dir = std::env::temp_dir().join(format!("loyalty-phase5-{}", Uuid::new_v4()));
        let pool = crate::local_database::open(&dir).await.unwrap();
        let app = crate::sqlite_staff::routes(pool.clone());
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/auth/setup")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({"login_id":"admin","password":"test-password-only"}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(res.into_body(), 1 << 20).await.unwrap()).unwrap();
        let token = body["data"]["token"].as_str().unwrap().to_string();
        (pool, app, token)
    }

    async fn call(
        app: &Router,
        method: &str,
        path: &str,
        body: Value,
        token: &str,
    ) -> (u16, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1/{path}"))
            .header("content-type", "application/json");
        if !token.is_empty() {
            req = req.header("authorization", format!("Bearer {token}"));
        }
        let res = app
            .clone()
            .oneshot(
                req.body(Body::from(if body.is_null() {
                    String::new()
                } else {
                    body.to_string()
                }))
                .unwrap(),
            )
            .await
            .unwrap();
        let status = res.status().as_u16();
        let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let parsed = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, parsed)
    }

    #[tokio::test]
    async fn phone_dedup_multi_round_visit_and_idempotent_seven_visit_reward() {
        let (pool, app, token) = setup_app().await;

        // 1. Phone normalization & deduplication across +91 / spaces / 0-prefix
        let (s1, c1) = call(
            &app,
            "POST",
            "customers",
            json!({"name":"Asha","phone":"+91 98765-43210"}),
            &token,
        )
        .await;
        assert_eq!(s1, 200, "{c1}");
        let (s2, c2) = call(
            &app,
            "POST",
            "customers",
            json!({"name":"Asha Updated","phone":"09876543210"}),
            &token,
        )
        .await;
        assert_eq!(s2, 200, "{c2}");
        assert_eq!(c1["data"]["id"], c2["data"]["id"]);
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM customers WHERE phone='9876543210'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(count, 1);

        // Configure 7-visit milestone reward
        let (cs, coupon) = call(
            &app,
            "POST",
            "coupons",
            json!({
                "code":"VISIT7","title":"7th Visit","discount_type":"fixed","discount_value":100.0
            }),
            &token,
        )
        .await;
        assert_eq!(cs, 200, "{coupon}");
        let (ps, _) = call(
            &app,
            "PUT",
            "reward-policy",
            json!({
                "targetVisits": 7, "couponCode": "VISIT7", "isActive": true
            }),
            &token,
        )
        .await;
        assert_eq!(ps, 200);

        // 2. Cancelled order = 0 visits; unpaid multi-round = 0 visits until settled -> 1 visit
        let (os, o_cancel) = call(
            &app,
            "POST",
            "orders",
            json!({
                "order_type":"dine_in",
                "table_id":"11111111-0000-0000-0000-000000000001",
                "customer_phone":"9876543210",
                "items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":1}]
            }),
            &token,
        )
        .await;
        assert_eq!(os, 200, "{o_cancel}");
        let cancel_id = o_cancel["data"]["id"].as_str().unwrap();
        assert_eq!(
            call(
                &app,
                "PUT",
                &format!("orders/{cancel_id}/status"),
                json!({"status":"CANCELLED"}),
                &token
            )
            .await
            .0,
            200
        );
        let visits_after_cancel: i64 =
            sqlx::query_scalar("SELECT visit_count FROM customers WHERE id=?")
                .bind(c1["data"]["id"].as_str().unwrap())
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(visits_after_cancel, 0);

        // Create 7 completed sessions (session 1 has 2 rounds -> still 1 visit)
        for round_idx in 0..7 {
            let (s, o1) = call(
                &app,
                "POST",
                "orders",
                json!({
                    "order_type":"dine_in",
                    "table_id":"11111111-0000-0000-0000-000000000001",
                    "customer_phone":"+919876543210",
                    "items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":1}]
                }),
                &token,
            )
            .await;
            assert_eq!(s, 200, "{o1}");
            let o1_id = o1["data"]["id"].as_str().unwrap();
            assert_eq!(
                call(
                    &app,
                    "PUT",
                    &format!("orders/{o1_id}/status"),
                    json!({"status":"PREPARING"}),
                    &token
                )
                .await
                .0,
                200
            );
            let session = o1["data"]["seating_session_id"].as_str().unwrap();
            if round_idx == 0 {
                // Second round in the same seating session
                let (s_r2, o2) = call(&app, "POST", "orders", json!({
                    "order_type":"dine_in",
                    "table_id":"11111111-0000-0000-0000-000000000001",
                    "seating_session_id": session,
                    "customer_phone":"9876543210",
                    "items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":1}]
                }), &token).await;
                assert_eq!(s_r2, 200, "{o2}");
                let o2_id = o2["data"]["id"].as_str().unwrap();
                assert_eq!(
                    call(
                        &app,
                        "PUT",
                        &format!("orders/{o2_id}/status"),
                        json!({"status":"PREPARING"}),
                        &token
                    )
                    .await
                    .0,
                    200
                );
                let (ss, settled) = call(&app, "POST", "session-settle", json!({
                    "session_id": session,
                    "payment_method": "cash",
                    "rounds": [
                        {"order_id": o1_id, "original_paise": o1["data"]["total_amount_paise"], "amount_paise": o1["data"]["total_amount_paise"]},
                        {"order_id": o2_id, "original_paise": o2["data"]["total_amount_paise"], "amount_paise": o2["data"]["total_amount_paise"]}
                    ]
                }), &token).await;
                assert_eq!(ss, 200, "{settled}");
            } else {
                let (ss, settled) = call(
                    &app,
                    "POST",
                    &format!("orders/{o1_id}/settle"),
                    json!({
                        "payment_method": "cash",
                        "amount_paise": o1["data"]["total_amount_paise"]
                    }),
                    &token,
                )
                .await;
                assert_eq!(ss, 200, "{settled}");
            }
        }

        let visits: i64 = sqlx::query_scalar("SELECT visit_count FROM customers WHERE id=?")
            .bind(c1["data"]["id"].as_str().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(visits, 7);

        let wallet_max: i64 =
            sqlx::query_scalar("SELECT max_redemptions FROM reward_wallet WHERE customer_id=?")
                .bind(c1["data"]["id"].as_str().unwrap())
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(wallet_max, 1);

        // Simulate visit_count bouncing 7 -> 6 -> 7; milestone 7 must NOT be issued a second time.
        sqlx::query("UPDATE customers SET visit_count=6 WHERE id=?")
            .bind(c1["data"]["id"].as_str().unwrap())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE customers SET visit_count=7 WHERE id=?")
            .bind(c1["data"]["id"].as_str().unwrap())
            .execute(&pool)
            .await
            .unwrap();
        let wallet_max_after_bounce: i64 =
            sqlx::query_scalar("SELECT max_redemptions FROM reward_wallet WHERE customer_id=?")
                .bind(c1["data"]["id"].as_str().unwrap())
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(wallet_max_after_bounce, 1);
    }

    #[tokio::test]
    async fn fractional_points_carry_forward_and_refund_reverses_spend_and_points() {
        let (pool, app, token) = setup_app().await;
        let (_, cust) = call(
            &app,
            "POST",
            "customers",
            json!({"name":"Ravi","phone":"9123456780"}),
            &token,
        )
        .await;
        let cid = cust["data"]["id"].as_str().unwrap();

        let (_, o1) = call(
            &app,
            "POST",
            "orders",
            json!({
                "order_type":"takeaway",
                "customer_phone":"9123456780",
                "items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":1}]
            }),
            &token,
        )
        .await;
        let oid = o1["data"]["id"].as_str().unwrap();

        // Post two fractional payments of 550 paise each: 550 -> 0 pts, +550 = 1100 -> 1 pt
        sqlx::query("INSERT INTO payments(id,restaurant_id,order_id,amount_paise,payment_method,status,idempotency_key) VALUES(?1,(SELECT restaurant_id FROM orders WHERE id=?2),?2,550,'cash','COMPLETED',?1)")
            .bind(Uuid::new_v4().to_string()).bind(oid).execute(&pool).await.unwrap();
        let p1: (i64, i64) =
            sqlx::query_as("SELECT total_spend_paise, loyalty_points FROM customers WHERE id=?")
                .bind(cid)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(p1, (550, 0));

        sqlx::query("INSERT INTO payments(id,restaurant_id,order_id,amount_paise,payment_method,status,idempotency_key) VALUES(?1,(SELECT restaurant_id FROM orders WHERE id=?2),?2,550,'cash','COMPLETED',?1)")
            .bind(Uuid::new_v4().to_string()).bind(oid).execute(&pool).await.unwrap();
        let p2: (i64, i64) =
            sqlx::query_as("SELECT total_spend_paise, loyalty_points FROM customers WHERE id=?")
                .bind(cid)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(p2, (1100, 1));

        // Refund 550 paise -> spend drops to 550, points drop to 0
        sqlx::query("INSERT INTO refunds(id,restaurant_id,order_id,refund_amount_paise,refund_method,reason,status,idempotency_key,requested_at,created_at,updated_at) VALUES(?1,(SELECT restaurant_id FROM orders WHERE id=?2),?2,550,'cash','Test reversal','completed',?1,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP,CURRENT_TIMESTAMP)")
            .bind(Uuid::new_v4().to_string()).bind(oid).execute(&pool).await.unwrap();
        let after_refund: (i64, i64) =
            sqlx::query_as("SELECT total_spend_paise, loyalty_points FROM customers WHERE id=?")
                .bind(cid)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(after_refund, (550, 0));
    }

    #[tokio::test]
    async fn double_redemption_prevented_across_phone_formats() {
        let (_pool, app, token) = setup_app().await;
        let (cs, _) = call(&app, "POST", "coupons", json!({
            "code":"ONCEONLY","title":"One Time","discount_type":"fixed","discount_value":50.0,"one_time_per_customer":true
        }), &token).await;
        assert_eq!(cs, 200);

        let (_, o1) = call(
            &app,
            "POST",
            "orders",
            json!({
                "order_type":"dine_in",
                "table_id":"11111111-0000-0000-0000-000000000001",
                "customer_phone":"9876501234",
                "items":[{"menu_item_id":"33333333-0000-0000-0000-000000000001","quantity":1}]
            }),
            &token,
        )
        .await;
        let o1_id = o1["data"]["id"].as_str().unwrap();
        let subtotal = o1["data"]["subtotal_paise"].as_i64().unwrap();
        let expected_total = crate::services::order_service::OrderService::calculate_bill(
            subtotal, 5000, 5.0, 0.0, true,
        )
        .final_amount_paise;
        assert_eq!(
            call(
                &app,
                "PUT",
                &format!("orders/{o1_id}/status"),
                json!({"status":"PREPARING"}),
                &token
            )
            .await
            .0,
            200
        );
        let (ss, settle1) = call(
            &app,
            "POST",
            &format!("orders/{o1_id}/settle"),
            json!({
                "payment_method": "cash",
                "amount_paise": expected_total,
                "discount_paise": 5000,
                "applied_coupon_code": "ONCEONLY"
            }),
            &token,
        )
        .await;
        assert_eq!(ss, 200, "{settle1}");

        // Second validation with differently formatted phone for same customer must be rejected
        let (vs, val) = call(
            &app,
            "POST",
            "coupons/validate",
            json!({
                "code":"ONCEONLY",
                "order_amount_paise": 50000,
                "customer_phone": "+91 98765-01234"
            }),
            &token,
        )
        .await;
        assert_eq!(vs, 200);
        assert_eq!(val["data"]["is_valid"], false);
    }

    #[tokio::test]
    async fn reservation_validates_operating_hours_and_table_conflicts() {
        let (_pool, app, token) = setup_app().await;
        // 20:00 UTC = 01:30 IST -> outside 08:00 - 23:00
        let (closed_status, _) = call(
            &app,
            "POST",
            "reservations",
            json!({
                "table_id":"11111111-0000-0000-0000-000000000001",
                "customer_name":"Late Guest",
                "customer_phone":"9876543210",
                "guest_count":2,
                "reservation_time":"2026-12-22T20:00:00Z"
            }),
            &token,
        )
        .await;
        assert_eq!(closed_status, 400);

        // 13:30 UTC = 19:00 IST -> inside 08:00 - 23:00
        let (ok_status, r1) = call(
            &app,
            "POST",
            "reservations",
            json!({
                "table_id":"11111111-0000-0000-0000-000000000001",
                "customer_name":"Evening Guest",
                "customer_phone":"9876543210",
                "guest_count":2,
                "reservation_time":"2026-12-22T13:30:00Z"
            }),
            &token,
        )
        .await;
        assert_eq!(ok_status, 200, "{r1}");

        // Overlapping reservation on same table within 90 minutes -> 409 Conflict
        let (conflict_status, _) = call(
            &app,
            "POST",
            "reservations",
            json!({
                "table_id":"11111111-0000-0000-0000-000000000001",
                "customer_name":"Second Guest",
                "customer_phone":"9876543211",
                "guest_count":4,
                "reservation_time":"2026-12-22T14:00:00Z"
            }),
            &token,
        )
        .await;
        assert_eq!(conflict_status, 409);

        // Non-overlapping reservation (>90 minutes later) succeeds
        let (later_status, _) = call(
            &app,
            "POST",
            "reservations",
            json!({
                "table_id":"11111111-0000-0000-0000-000000000001",
                "customer_name":"Late Evening Guest",
                "customer_phone":"9876543212",
                "guest_count":2,
                "reservation_time":"2026-12-22T15:30:00Z"
            }),
            &token,
        )
        .await;
        assert_eq!(later_status, 200);
    }
}

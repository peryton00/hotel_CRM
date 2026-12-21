use super::{bad, missing, ok, queue, record, Response};
use crate::{
    error::AppError,
    models::billing::{CreateRefundRequest, SplitOrderRequest, UpdateRefundStatusRequest},
    sqlite_staff::{identity, StaffState},
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    Json,
};
use serde_json::json;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(serde::Deserialize)]
pub(super) struct RefundInput {
    #[serde(flatten)]
    request: CreateRefundRequest,
    split_bill_id: Option<Uuid>,
}
pub(super) async fn refund(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(order): Path<String>,
    Json(input): Json<RefundInput>,
) -> Response {
    let req = input.request;
    let (staff, _, _, rid) = identity(&s, &h).await?;
    if req.reason.trim().is_empty() || req.refund_amount_paise <= 0 {
        return Err(bad("Provide the refund amount and reason"));
    }
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    let payment = if let Some(split) = input.split_bill_id {
        let paid:String=sqlx::query_scalar("SELECT p.id FROM payments p JOIN split_bills b ON b.payment_id=p.id WHERE b.id=? AND b.order_id=? AND p.restaurant_id=?").bind(split.to_string()).bind(&order).bind(&rid).fetch_optional(&mut *tx).await?.ok_or_else(||bad("Split payment unavailable"))?;
        Some(paid)
    } else {
        req.payment_id.map(|id| id.to_string())
    };
    let key = req.idempotency_key;
    if let Some(k) = &key {
        if let Some(row) =
            sqlx::query("SELECT * FROM refunds WHERE restaurant_id=? AND idempotency_key=?")
                .bind(&rid)
                .bind(k)
                .fetch_optional(&mut *tx)
                .await?
        {
            let existing = record(row)?;
            if existing["order_id"] != order
                || existing["refund_amount_paise"] != req.refund_amount_paise
                || existing["payment_id"] != json!(payment)
                || existing["reason"] != req.reason.trim()
            {
                return Err(bad("Refund key already used"));
            }
            return ok(existing);
        }
    }
    let (collected,reserved):(i64,i64)=sqlx::query_as("SELECT (SELECT COALESCE(sum(amount_paise),0) FROM payments WHERE restaurant_id=?1 AND order_id=?2 AND status='COMPLETED'),(SELECT COALESCE(sum(refund_amount_paise),0) FROM refunds WHERE restaurant_id=?1 AND order_id=?2 AND status!='cancelled')").bind(&rid).bind(&order).fetch_one(&mut *tx).await?;
    if req.refund_amount_paise > collected - reserved {
        return Err(bad("Refund exceeds the remaining collected balance"));
    }
    if let Some(p) = &payment {
        let balance:Option<i64>=sqlx::query_scalar("SELECT amount_paise-(SELECT COALESCE(sum(refund_amount_paise),0) FROM refunds WHERE payment_id=payments.id AND status!='cancelled') FROM payments WHERE id=? AND order_id=? AND restaurant_id=? AND status='COMPLETED'").bind(p).bind(&order).bind(&rid).fetch_optional(&mut *tx).await?;
        if req.refund_amount_paise > balance.unwrap_or(0) {
            return Err(bad("Refund exceeds this payment's balance"));
        }
    }
    let id = Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    let row=sqlx::query("INSERT INTO refunds(id,restaurant_id,order_id,payment_id,refund_amount_paise,reason,status,requested_at,refund_method,processed_by_staff_id,idempotency_key,created_at,updated_at) VALUES(?,?,?,?,?,?,'requested',?,?,?,?,?,?) RETURNING *").bind(&id).bind(rid).bind(order).bind(payment).bind(req.refund_amount_paise).bind(req.reason.trim()).bind(&now).bind(req.refund_method).bind(staff).bind(key).bind(&now).bind(&now).fetch_one(&mut *tx).await?;
    let result = record(row)?;
    queue(&mut tx, "refund", &id, "REFUND_REQUESTED", &result).await?;
    tx.commit().await?;
    ok(result)
}

pub(super) async fn decide(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdateRefundStatusRequest>,
) -> Response {
    let (actor, label, role, rid) = identity(&s, &h).await?;
    if !matches!(role.as_str(), "ADMIN" | "MANAGER") {
        return Err(AppError::Forbidden("Manager approval required".into()));
    }
    let status = req.status.to_lowercase();
    if !matches!(status.as_str(), "completed" | "cancelled") {
        return Err(bad("Unknown refund decision"));
    }
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    let previous = record(
        sqlx::query("SELECT * FROM refunds WHERE id=? AND restaurant_id=?")
            .bind(&id)
            .bind(&rid)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| bad("Unknown refund"))?,
    )?;
    if previous["status"] == status {
        return ok(previous);
    }
    if previous["status"] != "requested" {
        return Err(bad("Refund already decided"));
    }
    let now = chrono::Utc::now().to_rfc3339();
    let result=record(sqlx::query("UPDATE refunds SET status=?1,updated_at=?2,completed_at=CASE WHEN ?1='completed' THEN ?2 END,cancelled_at=CASE WHEN ?1='cancelled' THEN ?2 END WHERE id=?3 RETURNING *").bind(&status).bind(now).bind(&id).fetch_one(&mut *tx).await?)?;
    sqlx::query("UPDATE orders SET payment_status='REFUNDED' WHERE id=? AND payment_status='PAID' AND total_amount_paise<=(SELECT sum(refund_amount_paise) FROM refunds WHERE refunds.order_id=orders.id AND status='completed')").bind(result["order_id"].as_str()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO activity_history(restaurant_id,action,entity_type,entity_id,notes,actor_id,actor_role,actor_label) VALUES(?,'REFUND_DECIDED','REFUND',?,?,?,?,?)")
        .bind(&rid).bind(&id).bind(json!({"status":status,"amount_paise":result["refund_amount_paise"],"reason":result["reason"],"order_id":result["order_id"]}).to_string())
        .bind(actor).bind(role).bind(label).execute(&mut *tx).await?;
    queue(&mut tx, "refund", &id, "REFUND_STATUS_UPDATED", &result).await?;
    tx.commit().await?;
    ok(result)
}

pub(super) async fn splits(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let rows=sqlx::query("SELECT b.*,(SELECT json_group_array(json_object('orderItemId',i.id,'quantity',a.quantity,'unitPrice',i.unit_price_paise/100.0,'itemTotal',a.quantity*i.unit_price_paise/100.0,'name',i.name)) FROM split_item_allocations a JOIN order_items i ON i.id=a.order_item_id WHERE a.split_bill_id=b.id) AS allocated_items_json,o.order_number,o.order_type,o.customer_name,o.pickup_reference FROM split_bills b JOIN orders o ON o.id=b.order_id WHERE o.restaurant_id=? AND (? IS NULL OR o.id=?) ORDER BY o.created_at,b.split_number").bind(rid).bind(q.get("order_id")).bind(q.get("order_id")).fetch_all(&s.pool).await?;
    ok(json!(rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?))
}
pub(super) async fn order_splits(
    s: State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    splits(s, h, Query(HashMap::from([("order_id".into(), id)]))).await
}
pub(super) async fn split(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<SplitOrderRequest>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    let rows = split_round(&mut tx, &rid, &id, req, None, false).await?;
    tx.commit().await?;
    ok(json!(rows))
}

async fn split_round(
    db: &mut sqlx::SqliteConnection,
    rid: &str,
    id: &str,
    req: SplitOrderRequest,
    custom: Option<Vec<i64>>,
    session: bool,
) -> Result<Vec<serde_json::Value>, AppError> {
    let kind = req.split_type.to_lowercase();
    let allocations = req.item_allocations.unwrap_or_default();
    let ways = req.ways.unwrap_or_else(|| {
        allocations
            .iter()
            .map(|a| a.split_number.max(0) as usize)
            .max()
            .unwrap_or(0)
    });
    if (!matches!(kind.as_str(), "equal" | "item") && custom.is_none())
        || !(2..=100).contains(&ways)
        || (kind == "equal" && !allocations.is_empty())
    {
        return Err(bad("Choose between 2 and 100 equal shares"));
    }
    let (total,status,payment):(i64,String,String)=sqlx::query_as("SELECT total_amount_paise,status,payment_status FROM orders WHERE restaurant_id=? AND id=?").bind(rid).bind(id).fetch_optional(&mut *db).await?.ok_or_else(missing)?;
    if total < ways as i64 || status == "CANCELLED" || payment != "UNPAID" {
        return Err(bad("This order cannot be split"));
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM split_bills WHERE order_id=?")
        .bind(id)
        .fetch_one(&mut *db)
        .await?;
    if !session && count != 0 && count != ways as i64 {
        return Err(bad("Order already split"));
    }
    let mut shares: Vec<i64> = (0..ways as i64)
        .map(|i| total / ways as i64 + i64::from(i < total % ways as i64))
        .collect();
    if let Some(amounts) = custom {
        shares = amounts;
    }
    let mut by_share = std::collections::BTreeMap::<(usize, String), i64>::new();
    if kind == "item" {
        let lines: Vec<(String, i64, i64)> =
            sqlx::query_as("SELECT id,quantity,unit_price_paise FROM order_items WHERE order_id=?")
                .bind(id)
                .fetch_all(&mut *db)
                .await?;
        let mut available: HashMap<String, (i64, i64)> =
            lines.into_iter().map(|(id, q, p)| (id, (q, p))).collect();
        let mut weights = vec![0i64; ways];
        for allocation in allocations {
            if allocation.quantity <= 0
                || allocation.split_number <= 0
                || allocation.split_number as usize > ways
            {
                return Err(bad("Invalid item allocation"));
            }
            let key = allocation.order_item_id.to_string();
            let share = (allocation.split_number - 1) as usize;
            let (left, price) = available
                .get_mut(&key)
                .ok_or_else(|| bad("Item belongs to another order"))?;
            let qty = i64::from(allocation.quantity);
            if qty > *left {
                return Err(bad("Item allocated more than once"));
            }
            *left -= qty;
            weights[share] += qty * *price;
            *by_share.entry((share, key)).or_default() += qty;
        }
        if available.values().any(|(remaining, _)| *remaining != 0)
            || weights.iter().all(|v| *v == 0)
            || (!session && weights.contains(&0))
        {
            return Err(bad(
                "Allocate every item and give each share a positive value",
            ));
        }
        let weight: i128 = weights.iter().map(|x| i128::from(*x)).sum();
        let mut cumulative = 0i128;
        let mut previous = 0;
        for (i, part) in weights.iter().copied().enumerate() {
            cumulative += i128::from(part);
            let end = (i128::from(total) * cumulative / weight) as i64;
            shares[i] = end - previous;
            previous = end;
        }
        if shares.iter().zip(&weights).any(|(a, w)| *a == 0 && *w > 0) {
            return Err(bad("Bill too small for these allocations"));
        }
    }
    if count > 0 {
        let existing:Vec<(String,i64,i64,i64)>=sqlx::query_as("SELECT split_type,amount_paise,split_number,split_total_count FROM split_bills WHERE order_id=? ORDER BY split_number").bind(id).fetch_all(&mut *db).await?;
        let existing_lines:Vec<(i32,String,i64)>=sqlx::query_as("SELECT b.split_number,a.order_item_id,a.quantity FROM split_item_allocations a JOIN split_bills b ON b.id=a.split_bill_id WHERE b.order_id=?").bind(id).fetch_all(&mut *db).await?;
        if existing.len() != shares.iter().filter(|a| **a > 0).count()
            || existing.iter().any(|(k, amt, n, size)| {
                k != &kind || *size != ways as i64 || shares.get((*n - 1) as usize) != Some(amt)
            })
            || existing_lines.len() != by_share.len()
            || existing_lines
                .iter()
                .any(|(n, i, q)| by_share.get(&((*n - 1) as usize, i.clone())) != Some(q))
        {
            return Err(bad("This order already has different allocations"));
        }
    }
    if count == 0 {
        for (i, amount) in shares.into_iter().enumerate() {
            if amount == 0 {
                continue;
            }
            let sid = Uuid::new_v4().to_string();
            sqlx::query("INSERT INTO split_bills(id,order_id,split_number,split_total_count,split_type,amount_paise) VALUES(?,?,?,?,?,?)").bind(&sid).bind(id).bind((i+1) as i64).bind(ways as i64).bind(&kind).bind(amount).execute(&mut *db).await?;
            for ((_, item), quantity) in by_share.iter().filter(|((index, _), _)| *index == i) {
                sqlx::query("INSERT INTO split_item_allocations(split_bill_id,order_item_id,quantity) VALUES(?,?,?)").bind(&sid).bind(item).bind(quantity).execute(&mut *db).await?;
            }
        }
        sqlx::query("UPDATE orders SET is_split=1,split_count=? WHERE id=?")
            .bind(ways as i64)
            .bind(id)
            .execute(&mut *db)
            .await?;
    }
    let rows = sqlx::query("SELECT b.*,(SELECT json_group_array(json_object('orderItemId',i.id,'quantity',a.quantity,'unitPrice',i.unit_price_paise/100.0,'itemTotal',a.quantity*i.unit_price_paise/100.0,'name',i.name)) FROM split_item_allocations a JOIN order_items i ON i.id=a.order_item_id WHERE a.split_bill_id=b.id) AS allocated_items_json FROM split_bills b WHERE order_id=? ORDER BY split_number")
        .bind(id)
        .fetch_all(&mut *db)
        .await?;
    rows.into_iter().map(record).collect()
}
pub(super) async fn list_refunds(State(s): State<StaffState>, h: HeaderMap) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let rows=sqlx::query("SELECT r.*,o.order_number,o.customer_name,p.split_bill_id,u.name AS staff_name FROM refunds r JOIN orders o ON o.id=r.order_id LEFT JOIN payments p ON p.id=r.payment_id LEFT JOIN users u ON u.id=r.processed_by_staff_id WHERE r.restaurant_id=? ORDER BY r.created_at DESC,r.id").bind(rid).fetch_all(&s.pool).await?;
    ok(json!(rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?))
}

#[derive(serde::Deserialize)]
pub(super) struct SessionSplit {
    order_ids: Vec<Uuid>,
    ways: usize,
    amounts_paise: Option<Vec<i64>>,
    item_allocations: Option<
        std::collections::BTreeMap<Uuid, Vec<crate::models::billing::SplitItemAllocationInput>>,
    >,
    discount_paise: Option<i64>,
    coupon_code: Option<String>,
}
pub(super) async fn session_split(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<SessionSplit>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    if req.order_ids.is_empty() || req.order_ids.len() > 200 || !(2..=100).contains(&req.ways) {
        return Err(bad("Invalid rounds or shares"));
    }
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    let mut rounds = Vec::new();
    let mut visit = None;
    let mut seen = std::collections::HashSet::new();
    for key in &req.order_ids {
        if !seen.insert(key) {
            return Err(bad("Duplicate round"));
        }
        let id = key.to_string();
        let row = super::snapshot(&mut tx, &rid, &id).await?;
        let session = row["seating_session_id"].as_str().map(str::to_owned);
        if req.order_ids.len() > 1
            && (session.is_none() || (!rounds.is_empty() && session != visit))
        {
            return Err(bad("Rounds must belong to the same visit"));
        }
        if !matches!(
            row["status"].as_str(),
            Some("PREPARING" | "IN_PREPARATION" | "READY" | "DISPATCHED" | "SERVED")
        ) || row["payment_status"] != "UNPAID"
        {
            return Err(bad("Send all rounds to the kitchen before splitting"));
        }
        visit = session;
        rounds.push((id, row));
    }
    if let Some(session) = &visit {
        let active:i64=sqlx::query_scalar("SELECT count(*) FROM orders WHERE restaurant_id=? AND seating_session_id=? AND payment_status IN ('UNPAID','PARTIAL') AND status<>'CANCELLED'").bind(&rid).bind(session).fetch_one(&mut *tx).await?;
        if active != rounds.len() as i64 {
            return Err(bad(
                "The visit changed. Refresh its rounds before splitting.",
            ));
        }
    }
    apply_session_terms(
        &mut tx,
        &rid,
        &rounds,
        req.discount_paise,
        req.coupon_code.as_deref(),
    )
    .await?;
    let equal_session = req.amounts_paise.is_none() && req.item_allocations.is_none();
    let mut amounts = req.amounts_paise;
    let mut items = req.item_allocations;
    if amounts.is_some() && items.is_some() {
        return Err(bad("Choose one split method"));
    }
    let mut remaining = 0i64;
    for (id, _) in &rounds {
        let total: i64 = sqlx::query_scalar("SELECT total_amount_paise FROM orders WHERE id=?")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        remaining += total;
    }
    if equal_session {
        amounts = Some(
            (0..req.ways as i64)
                .map(|i| remaining / req.ways as i64 + i64::from(i < remaining % req.ways as i64))
                .collect(),
        );
    }
    if let Some(values) = &amounts {
        if values.len() != req.ways
            || values.iter().any(|v| *v <= 0)
            || values.iter().map(|v| i128::from(*v)).sum::<i128>() != i128::from(remaining)
        {
            return Err(bad("Shares must match the payable amount"));
        }
    }
    let mut covered = std::collections::HashSet::new();
    let mut result = Vec::new();
    for (id, _) in rounds {
        let mut custom = None;
        if let Some(values) = &mut amounts {
            let total: i64 = sqlx::query_scalar("SELECT total_amount_paise FROM orders WHERE id=?")
                .bind(&id)
                .fetch_one(&mut *tx)
                .await?;
            if total <= 0 || remaining <= 0 {
                return Err(bad("Invalid round total"));
            }
            let mut cumulative = 0i128;
            let mut previous = 0;
            custom = Some(
                values
                    .iter_mut()
                    .map(|v| {
                        cumulative += i128::from(*v);
                        let end = (cumulative * i128::from(total) / i128::from(remaining)) as i64;
                        let part = end - previous;
                        previous = end;
                        *v -= part;
                        part
                    })
                    .collect(),
            );
            remaining -= total;
        }
        let allocations = if let Some(map) = &mut items {
            Some(
                map.remove(&Uuid::parse_str(&id).map_err(|_| bad("Invalid round"))?)
                    .ok_or_else(|| bad("Allocate every round"))?,
            )
        } else {
            None
        };
        let shares = split_round(
            &mut tx,
            &rid,
            &id,
            SplitOrderRequest {
                split_type: if equal_session {
                    "equal"
                } else if custom.is_some() {
                    "custom"
                } else if allocations.is_some() {
                    "item"
                } else {
                    "equal"
                }
                .into(),
                ways: Some(req.ways),
                item_allocations: allocations,
            },
            custom,
            true,
        )
        .await?;
        for share in &shares {
            covered.insert(share["split_number"].as_i64());
        }
        result.push(json!({"order":super::snapshot(&mut tx,&rid,&id).await?, "shares":shares}));
    }
    if covered.len() != req.ways || items.is_some_and(|m| !m.is_empty()) {
        return Err(bad("Assign every share to items from this session"));
    }
    tx.commit().await?;
    ok(json!(result))
}

// Allocate cumulative amounts in paise so the last round absorbs any remainder.
pub(super) async fn apply_session_terms(
    db: &mut sqlx::SqliteConnection,
    rid: &str,
    rounds: &[(String, serde_json::Value)],
    requested: Option<i64>,
    code: Option<&str>,
) -> Result<(), AppError> {
    if requested.is_none() && code.is_none() {
        return Ok(());
    }
    let subtotal = rounds.iter().try_fold(0i64, |sum, (_, row)| {
        sum.checked_add(row["subtotal_paise"].as_i64().unwrap_or(0))
            .ok_or_else(|| bad("Invalid subtotal"))
    })?;
    if subtotal <= 0 || requested.is_some_and(|v| v < 0 || v > subtotal) {
        return Err(bad("Invalid session discount"));
    }
    let (first, primary) = &rounds[0];
    let phone = primary["customer_phone_e164"].as_str();
    for (id, _) in rounds {
        sqlx::query("DELETE FROM coupon_redemptions WHERE order_id=?")
            .bind(id)
            .execute(&mut *db)
            .await?;
    }
    let discount = if let Some(code) = code {
        let (coupon, amount) =
            super::coupons::quote(db, rid, code, subtotal, phone, Some(first)).await?;
        if amount <= 0 || requested.is_some_and(|v| v != amount) {
            return Err(bad("Coupon value changed. Reopen the bill."));
        }
        super::coupons::save(db, &coupon, first, phone, amount).await?;
        amount
    } else {
        requested.unwrap_or(0)
    };
    let (tax, service): (f64, f64) =
        sqlx::query_as("SELECT gst_rate,service_charge_rate FROM restaurants WHERE id=?")
            .bind(rid)
            .fetch_one(&mut *db)
            .await?;
    let bill = crate::services::order_service::OrderService::calculate_bill(
        subtotal, discount, tax, service, true,
    );
    let mut start = 0i128;
    let mut sorted: Vec<_> = rounds.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    for (id, row) in sorted {
        let sub = row["subtotal_paise"].as_i64().unwrap_or(0);
        let end = start + i128::from(sub);
        let portion = |amount: i64| {
            let value = i128::from(amount);
            let base = i128::from(subtotal);
            (value * end / base - value * start / base) as i64
        };
        let part = portion(discount);
        let gst = portion(bill.tax_paise);
        let fee = portion(bill.service_charge_paise);
        let total = portion(bill.final_amount_paise);
        if total <= 0 {
            return Err(bad("Each round must have a positive balance"));
        }
        if row["is_split"] == 1 || row["is_split"] == true {
            if row["discount_paise"] != part
                || row["applied_coupon_code"].as_str() != code
                || row["total_amount_paise"] != total
            {
                return Err(bad("Cannot change an issued split bill"));
            }
        } else {
            sqlx::query("UPDATE orders SET discount_paise=?,tax_paise=?,service_charge_paise=?,round_off_paise=?,total_amount_paise=?,applied_coupon_code=? WHERE id=?")
                .bind(part).bind(gst).bind(fee).bind(total-sub+part-gst-fee).bind(total).bind(code).bind(id).execute(&mut *db).await?;
        }
        start = end;
    }
    Ok(())
}

use super::{bad, ok, record, Response};
use crate::{
    error::AppError,
    sqlite_staff::{authorize, log_activity, StaffState},
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    routing::{delete, get, post, put},
    Json, Router,
};
use chrono::{Duration, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use uuid::Uuid;

pub(super) fn routes() -> Router<StaffState> {
    Router::new()
        .route(
            "/api/v1/suppliers",
            get(list_suppliers).post(create_supplier),
        )
        .route("/api/v1/suppliers/:id", put(update_supplier))
        .route("/api/v1/suppliers/:id/pay", post(pay_supplier))
        .route(
            "/api/v1/purchase-orders",
            get(list_purchase_orders).post(create_purchase_order),
        )
        .route(
            "/api/v1/purchase-orders/:id/receive",
            post(receive_purchase_order),
        )
        .route("/api/v1/expenses", get(list_expenses).post(create_expense))
        .route("/api/v1/expenses/:id", delete(delete_expense))
        .route("/api/v1/cash-drawer/current", get(current_cash_drawer))
        .route("/api/v1/cash-drawer/history", get(cash_drawer_history))
        .route("/api/v1/cash-drawer/open", post(open_cash_drawer))
        .route("/api/v1/cash-drawer/movement", post(record_cash_movement))
        .route("/api/v1/cash-drawer/close", post(close_cash_drawer))
}

async fn actor(
    s: &StaffState,
    h: &HeaderMap,
) -> Result<(String, String, String, String), AppError> {
    authorize(s, h, &["ADMIN", "MANAGER", "CASHIER"], None).await
}

#[derive(Debug, Deserialize)]
struct CreateSupplierPayload {
    name: String,
    contact_name: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    address: Option<String>,
    gstin: Option<String>,
    payment_terms: Option<String>,
    notes: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UpdateSupplierPayload {
    name: Option<String>,
    contact_name: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    address: Option<String>,
    gstin: Option<String>,
    payment_terms: Option<String>,
    is_active: Option<bool>,
    notes: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PaySupplierPayload {
    amount_paise: i64,
    payment_method: Option<String>,
    reference_number: Option<String>,
    notes: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PurchaseOrderQuery {
    status: Option<String>,
    supplier_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CreatePurchaseOrderItemPayload {
    inventory_item_id: String,
    quantity_ordered: f64,
    unit_cost_paise: i64,
}

#[derive(Debug, Deserialize)]
struct CreatePurchaseOrderPayload {
    supplier_id: String,
    tax_paise: Option<i64>,
    status: Option<String>,
    notes: Option<String>,
    items: Vec<CreatePurchaseOrderItemPayload>,
}

#[derive(Debug, Deserialize)]
struct ReceivePurchaseOrderItemPayload {
    id: Option<String>,
    inventory_item_id: Option<String>,
    quantity_received: f64,
    unit_cost_paise: Option<i64>,
}

#[derive(Debug, Deserialize, Default)]
struct ReceivePurchaseOrderPayload {
    items: Option<Vec<ReceivePurchaseOrderItemPayload>>,
    notes: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ExpenseQuery {
    start_date: Option<String>,
    end_date: Option<String>,
    category: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CreateExpensePayload {
    category: String,
    description: String,
    amount_paise: i64,
    payment_method: Option<String>,
    expense_date: Option<String>,
    vendor_name: Option<String>,
    reference_number: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OpenCashDrawerPayload {
    opening_float_paise: i64,
    notes: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CashMovementPayload {
    movement_type: String,
    amount_paise: i64,
    reason: String,
}

#[derive(Debug, Deserialize)]
struct CloseCashDrawerPayload {
    actual_closing_paise: i64,
    notes: Option<String>,
}

async fn list_suppliers(State(s): State<StaffState>, h: HeaderMap) -> Response {
    let (_, _, _, rid) = actor(&s, &h).await?;
    let rows = sqlx::query(
        "SELECT * FROM suppliers WHERE restaurant_id=? ORDER BY is_active DESC, name ASC",
    )
    .bind(&rid)
    .fetch_all(&s.pool)
    .await?;
    ok(json!(rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?))
}

async fn create_supplier(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<CreateSupplierPayload>,
) -> Response {
    let (staff_id, staff_name, role, rid) = actor(&s, &h).await?;
    if req.name.trim().is_empty() {
        return Err(bad("Supplier name is required"));
    }
    let id = Uuid::new_v4().to_string();
    let row = sqlx::query(
        "INSERT INTO suppliers(id,restaurant_id,name,contact_name,phone,email,address,gstin,payment_terms,notes)
         VALUES(?,?,?,?,?,?,?,?,?,?) RETURNING *",
    )
    .bind(&id)
    .bind(&rid)
    .bind(req.name.trim())
    .bind(req.contact_name.as_deref().map(str::trim))
    .bind(req.phone.as_deref().map(str::trim))
    .bind(req.email.as_deref().map(str::trim))
    .bind(req.address.as_deref().map(str::trim))
    .bind(req.gstin.as_deref().map(str::trim))
    .bind(req.payment_terms.as_deref().map(str::trim))
    .bind(req.notes.as_deref().map(str::trim))
    .fetch_one(&s.pool)
    .await?;
    log_activity(
        &s.pool,
        &rid,
        "SUPPLIER_CREATED",
        "SUPPLIER",
        &id,
        &format!("Created supplier '{}'", req.name.trim()),
        Some(&staff_id),
        &role,
        Some(&staff_name),
    )
    .await;
    ok(record(row)?)
}

async fn update_supplier(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdateSupplierPayload>,
) -> Response {
    let (staff_id, staff_name, role, rid) = actor(&s, &h).await?;
    if req.name.as_deref().is_some_and(|v| v.trim().is_empty()) {
        return Err(bad("Supplier name cannot be empty"));
    }
    let row = sqlx::query(
        "UPDATE suppliers
         SET name=coalesce(?1,name),
             contact_name=coalesce(?2,contact_name),
             phone=coalesce(?3,phone),
             email=coalesce(?4,email),
             address=coalesce(?5,address),
             gstin=coalesce(?6,gstin),
             payment_terms=coalesce(?7,payment_terms),
             is_active=coalesce(?8,is_active),
             notes=coalesce(?9,notes),
             updated_at=CURRENT_TIMESTAMP
         WHERE id=?10 AND restaurant_id=?11
         RETURNING *",
    )
    .bind(req.name.as_deref().map(str::trim))
    .bind(req.contact_name.as_deref().map(str::trim))
    .bind(req.phone.as_deref().map(str::trim))
    .bind(req.email.as_deref().map(str::trim))
    .bind(req.address.as_deref().map(str::trim))
    .bind(req.gstin.as_deref().map(str::trim))
    .bind(req.payment_terms.as_deref().map(str::trim))
    .bind(req.is_active.map(|v| if v { 1_i64 } else { 0_i64 }))
    .bind(req.notes.as_deref().map(str::trim))
    .bind(&id)
    .bind(&rid)
    .fetch_optional(&s.pool)
    .await?
    .ok_or_else(|| AppError::NotFound("Supplier not found".into()))?;
    log_activity(
        &s.pool,
        &rid,
        "SUPPLIER_UPDATED",
        "SUPPLIER",
        &id,
        "Updated supplier details",
        Some(&staff_id),
        &role,
        Some(&staff_name),
    )
    .await;
    ok(record(row)?)
}

async fn pay_supplier(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<PaySupplierPayload>,
) -> Response {
    let (staff_id, staff_name, role, rid) = actor(&s, &h).await?;
    if req.amount_paise <= 0 {
        return Err(bad("Payment amount must be positive"));
    }
    let method = req
        .payment_method
        .as_deref()
        .unwrap_or("BANK_TRANSFER")
        .trim()
        .to_uppercase();
    let row = sqlx::query(
        "UPDATE suppliers
         SET balance_paise = balance_paise - ?1,
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ?2 AND restaurant_id = ?3
         RETURNING *",
    )
    .bind(req.amount_paise)
    .bind(&id)
    .bind(&rid)
    .fetch_optional(&s.pool)
    .await?
    .ok_or_else(|| AppError::NotFound("Supplier not found".into()))?;
    let note = format!(
        "Paid supplier {} paise via {}{}",
        req.amount_paise,
        method,
        req.reference_number
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .map(|v| format!(" (ref: {})", v.trim()))
            .unwrap_or_default()
    );
    log_activity(
        &s.pool,
        &rid,
        "SUPPLIER_PAYMENT",
        "SUPPLIER",
        &id,
        req.notes.as_deref().unwrap_or(&note),
        Some(&staff_id),
        &role,
        Some(&staff_name),
    )
    .await;
    ok(record(row)?)
}

async fn load_po(db: &mut SqliteConnection, rid: &str, po_id: &str) -> Result<Value, AppError> {
    let row = sqlx::query(
        "SELECT po.*, s.name AS supplier_name
         FROM purchase_orders po
         JOIN suppliers s ON s.id = po.supplier_id
         WHERE po.id = ? AND po.restaurant_id = ?",
    )
    .bind(po_id)
    .bind(rid)
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(|| AppError::NotFound("Purchase order not found".into()))?;
    let mut po = record(row)?;
    let items = sqlx::query(
        "SELECT * FROM purchase_order_items WHERE purchase_order_id = ? ORDER BY rowid ASC",
    )
    .bind(po_id)
    .fetch_all(&mut *db)
    .await?;
    po["items"] = json!(items
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?);
    Ok(po)
}

async fn list_purchase_orders(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<PurchaseOrderQuery>,
) -> Response {
    let (_, _, _, rid) = actor(&s, &h).await?;
    let mut tx = s.pool.begin().await?;
    let rows = sqlx::query(
        "SELECT po.*, s.name AS supplier_name
         FROM purchase_orders po
         JOIN suppliers s ON s.id = po.supplier_id
         WHERE po.restaurant_id = ?1
           AND (?2 IS NULL OR po.status = ?2)
           AND (?3 IS NULL OR po.supplier_id = ?3)
         ORDER BY po.created_at DESC, po.rowid DESC",
    )
    .bind(&rid)
    .bind(q.status.map(|v| v.to_uppercase()))
    .bind(q.supplier_id)
    .fetch_all(&mut *tx)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let mut po = record(row)?;
        let po_id = po["id"].as_str().unwrap_or_default().to_string();
        let items = sqlx::query(
            "SELECT * FROM purchase_order_items WHERE purchase_order_id = ? ORDER BY rowid ASC",
        )
        .bind(&po_id)
        .fetch_all(&mut *tx)
        .await?;
        po["items"] = json!(items
            .into_iter()
            .map(record)
            .collect::<Result<Vec<_>, _>>()?);
        out.push(po);
    }
    ok(json!(out))
}

async fn create_purchase_order(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<CreatePurchaseOrderPayload>,
) -> Response {
    let (staff_id, staff_name, role, rid) = actor(&s, &h).await?;
    if req.items.is_empty() {
        return Err(bad("Purchase order must contain at least one item"));
    }
    let tax_paise = req.tax_paise.unwrap_or(0);
    if tax_paise < 0 {
        return Err(bad("Tax cannot be negative"));
    }
    let status = req
        .status
        .as_deref()
        .unwrap_or("ORDERED")
        .trim()
        .to_uppercase();
    if !matches!(status.as_str(), "DRAFT" | "ORDERED") {
        return Err(bad(
            "Initial purchase order status must be DRAFT or ORDERED",
        ));
    }

    let mut tx = s.pool.begin().await?;
    let supplier_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM suppliers WHERE id = ? AND restaurant_id = ?)",
    )
    .bind(&req.supplier_id)
    .bind(&rid)
    .fetch_one(&mut *tx)
    .await?;
    if !supplier_exists {
        return Err(bad("Unknown supplier"));
    }

    let po_id = Uuid::new_v4().to_string();
    let po_number = format!(
        "PO-{}-{}",
        (Utc::now() + Duration::minutes(330)).format("%Y%m%d"),
        po_id[..6].to_uppercase()
    );
    let mut subtotal_paise = 0_i64;
    let mut resolved_items = Vec::with_capacity(req.items.len());
    for item in &req.items {
        if item.quantity_ordered <= 0.0 || item.unit_cost_paise < 0 {
            return Err(bad("Invalid quantity or unit cost"));
        }
        let meta: Option<(String, String)> = sqlx::query_as(
            "SELECT name, unit_of_measure FROM inventory_items WHERE id = ? AND restaurant_id = ?",
        )
        .bind(&item.inventory_item_id)
        .bind(&rid)
        .fetch_optional(&mut *tx)
        .await?;
        let (item_name, uom) =
            meta.ok_or_else(|| bad("Unknown inventory item in purchase order"))?;
        let line_total = (item.quantity_ordered * item.unit_cost_paise as f64).round() as i64;
        subtotal_paise += line_total;
        resolved_items.push((
            Uuid::new_v4().to_string(),
            item.inventory_item_id.clone(),
            item_name,
            uom,
            item.quantity_ordered,
            item.unit_cost_paise,
            line_total,
        ));
    }

    let total_paise = subtotal_paise + tax_paise;
    let ordered_at = (status == "ORDERED").then(|| Utc::now().to_rfc3339());
    sqlx::query(
        "INSERT INTO purchase_orders(id,restaurant_id,supplier_id,po_number,status,subtotal_paise,tax_paise,total_paise,notes,ordered_at,created_by_staff_id)
         VALUES(?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(&po_id)
    .bind(&rid)
    .bind(&req.supplier_id)
    .bind(&po_number)
    .bind(&status)
    .bind(subtotal_paise)
    .bind(tax_paise)
    .bind(total_paise)
    .bind(req.notes.as_deref().map(str::trim))
    .bind(ordered_at)
    .bind(&staff_id)
    .execute(&mut *tx)
    .await?;

    for (line_id, inv_id, name, uom, qty, cost, line_total) in resolved_items {
        sqlx::query(
            "INSERT INTO purchase_order_items(id,purchase_order_id,inventory_item_id,item_name,unit_of_measure,quantity_ordered,unit_cost_paise,line_total_paise)
             VALUES(?,?,?,?,?,?,?,?)",
        )
        .bind(line_id)
        .bind(&po_id)
        .bind(inv_id)
        .bind(name)
        .bind(uom)
        .bind(qty)
        .bind(cost)
        .bind(line_total)
        .execute(&mut *tx)
        .await?;
    }

    let po = load_po(&mut tx, &rid, &po_id).await?;
    tx.commit().await?;
    log_activity(
        &s.pool,
        &rid,
        "PO_CREATED",
        "PURCHASE_ORDER",
        &po_id,
        &format!("Created purchase order {po_number} for {total_paise} paise"),
        Some(&staff_id),
        &role,
        Some(&staff_name),
    )
    .await;
    ok(po)
}

async fn receive_purchase_order(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    req: Option<Json<ReceivePurchaseOrderPayload>>,
) -> Response {
    let (staff_id, staff_name, role, rid) = actor(&s, &h).await?;
    let payload = req.map(|Json(v)| v).unwrap_or_default();

    let mut tx = s.pool.begin().await?;
    let po_row: Option<(String, String, String, i64)> = sqlx::query_as(
        "SELECT supplier_id, po_number, status, tax_paise
         FROM purchase_orders
         WHERE id = ? AND restaurant_id = ?",
    )
    .bind(&id)
    .bind(&rid)
    .fetch_optional(&mut *tx)
    .await?;
    let (supplier_id, po_number, status, tax_paise) =
        po_row.ok_or_else(|| AppError::NotFound("Purchase order not found".into()))?;
    if status == "RECEIVED" {
        return Err(bad("Purchase order has already been received"));
    }
    if status == "CANCELLED" {
        return Err(bad("Cancelled purchase order cannot be received"));
    }

    let po_items: Vec<(String, String, f64, i64)> = sqlx::query_as(
        "SELECT id, inventory_item_id, quantity_ordered, unit_cost_paise
         FROM purchase_order_items
         WHERE purchase_order_id = ?
         ORDER BY rowid ASC",
    )
    .bind(&id)
    .fetch_all(&mut *tx)
    .await?;

    let mut received_subtotal = 0_i64;
    for (line_id, inv_id, qty_ordered, default_cost) in po_items {
        let override_item = payload.items.as_ref().and_then(|list| {
            list.iter().find(|it| {
                it.id.as_deref() == Some(line_id.as_str())
                    || it.inventory_item_id.as_deref() == Some(inv_id.as_str())
            })
        });
        let (qty_received, unit_cost) = match (&payload.items, override_item) {
            (Some(list), Some(ov)) if !list.is_empty() => (
                ov.quantity_received,
                ov.unit_cost_paise.unwrap_or(default_cost),
            ),
            (Some(list), None) if !list.is_empty() => (0.0, default_cost),
            _ => (qty_ordered, default_cost),
        };
        if qty_received < 0.0 || unit_cost < 0 {
            return Err(bad("Invalid received quantity or unit cost"));
        }
        if qty_received == 0.0 {
            continue;
        }
        let line_cost = (qty_received * unit_cost as f64).round() as i64;
        received_subtotal += line_cost;

        sqlx::query(
            "UPDATE purchase_order_items
             SET quantity_received = ?, unit_cost_paise = ?, line_total_paise = ?
             WHERE id = ?",
        )
        .bind(qty_received)
        .bind(unit_cost)
        .bind(line_cost)
        .bind(&line_id)
        .execute(&mut *tx)
        .await?;

        let (old_stock, old_cost): (f64, i64) = sqlx::query_as(
            "SELECT current_stock, cost_per_unit_paise
             FROM inventory_items
             WHERE id = ? AND restaurant_id = ?",
        )
        .bind(&inv_id)
        .bind(&rid)
        .fetch_one(&mut *tx)
        .await?;
        let new_stock = old_stock + qty_received;
        let effective_cost = if unit_cost > 0 { unit_cost } else { old_cost };

        sqlx::query(
            "UPDATE inventory_items
             SET current_stock = ?, cost_per_unit_paise = ?, updated_at = CURRENT_TIMESTAMP
             WHERE id = ? AND restaurant_id = ?",
        )
        .bind(new_stock)
        .bind(effective_cost)
        .bind(&inv_id)
        .bind(&rid)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO stock_movements(id,restaurant_id,inventory_item_id,movement_type,quantity,balance_after,unit_cost_paise,total_cost_paise,idempotency_key,notes)
             VALUES(?,?,?,?,?,?,?,?,?,?)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(&rid)
        .bind(&inv_id)
        .bind("purchase")
        .bind(qty_received)
        .bind(new_stock)
        .bind(effective_cost)
        .bind(line_cost)
        .bind(format!("po-receive:{id}:{line_id}"))
        .bind(format!("Received via {po_number}"))
        .execute(&mut *tx)
        .await?;

        if effective_cost != old_cost || unit_cost > 0 {
            sqlx::query(
                "INSERT INTO ingredient_price_history(id,restaurant_id,inventory_item_id,cost_per_unit_paise,previous_cost_paise,source,notes,recorded_by_staff_id)
                 VALUES(?,?,?,?,?,?,?,?)",
            )
            .bind(Uuid::new_v4().to_string())
            .bind(&rid)
            .bind(&inv_id)
            .bind(effective_cost)
            .bind(old_cost)
            .bind("purchase_order")
            .bind(format!("Received via {po_number}"))
            .bind(&staff_id)
            .execute(&mut *tx)
            .await?;
        }
    }

    let received_total = received_subtotal + tax_paise;
    sqlx::query(
        "UPDATE purchase_orders
         SET status = 'RECEIVED',
             subtotal_paise = ?,
             total_paise = ?,
             received_at = datetime('now'),
             received_by_staff_id = ?,
             notes = coalesce(?, notes),
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND restaurant_id = ?",
    )
    .bind(received_subtotal)
    .bind(received_total)
    .bind(&staff_id)
    .bind(payload.notes.as_deref().map(str::trim))
    .bind(&id)
    .bind(&rid)
    .execute(&mut *tx)
    .await?;

    sqlx::query(
        "UPDATE suppliers
         SET balance_paise = balance_paise + ?,
             updated_at = CURRENT_TIMESTAMP
         WHERE id = ? AND restaurant_id = ?",
    )
    .bind(received_total)
    .bind(&supplier_id)
    .bind(&rid)
    .execute(&mut *tx)
    .await?;

    let po = load_po(&mut tx, &rid, &id).await?;
    tx.commit().await?;
    log_activity(
        &s.pool,
        &rid,
        "PO_RECEIVED",
        "PURCHASE_ORDER",
        &id,
        &format!("Received {po_number} (total {received_total} paise)"),
        Some(&staff_id),
        &role,
        Some(&staff_name),
    )
    .await;
    ok(po)
}

async fn list_expenses(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<ExpenseQuery>,
) -> Response {
    let (_, _, _, rid) = actor(&s, &h).await?;
    let rows = sqlx::query(
        "SELECT * FROM expenses
         WHERE restaurant_id = ?1
           AND (?2 IS NULL OR expense_date >= ?2)
           AND (?3 IS NULL OR expense_date <= ?3)
           AND (?4 IS NULL OR upper(category) = upper(?4))
         ORDER BY expense_date DESC, created_at DESC",
    )
    .bind(&rid)
    .bind(q.start_date)
    .bind(q.end_date)
    .bind(q.category)
    .fetch_all(&s.pool)
    .await?;
    ok(json!(rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?))
}

async fn create_expense(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<CreateExpensePayload>,
) -> Response {
    let (staff_id, staff_name, role, rid) = actor(&s, &h).await?;
    if req.category.trim().is_empty() || req.description.trim().is_empty() || req.amount_paise <= 0
    {
        return Err(bad(
            "Category, description, and positive amount are required",
        ));
    }
    let expense_date = match req.expense_date {
        Some(d) => {
            if chrono::NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d").is_err() {
                return Err(bad("expense_date must be YYYY-MM-DD"));
            }
            d.trim().to_string()
        }
        None => (Utc::now() + Duration::minutes(330))
            .format("%Y-%m-%d")
            .to_string(),
    };
    let category = req.category.trim().to_uppercase();
    let payment_method = req
        .payment_method
        .as_deref()
        .unwrap_or("CASH")
        .trim()
        .to_uppercase();
    let id = Uuid::new_v4().to_string();
    let row = sqlx::query(
        "INSERT INTO expenses(id,restaurant_id,category,description,amount_paise,payment_method,expense_date,vendor_name,reference_number,recorded_by_staff_id)
         VALUES(?,?,?,?,?,?,?,?,?,?) RETURNING *",
    )
    .bind(&id)
    .bind(&rid)
    .bind(&category)
    .bind(req.description.trim())
    .bind(req.amount_paise)
    .bind(&payment_method)
    .bind(&expense_date)
    .bind(req.vendor_name.as_deref().map(str::trim))
    .bind(req.reference_number.as_deref().map(str::trim))
    .bind(&staff_id)
    .fetch_one(&s.pool)
    .await?;
    log_activity(
        &s.pool,
        &rid,
        "EXPENSE_RECORDED",
        "EXPENSE",
        &id,
        &format!("Recorded {category} expense of {} paise", req.amount_paise),
        Some(&staff_id),
        &role,
        Some(&staff_name),
    )
    .await;
    ok(record(row)?)
}

async fn delete_expense(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let (staff_id, staff_name, role, rid) = actor(&s, &h).await?;
    let res = sqlx::query("DELETE FROM expenses WHERE id = ? AND restaurant_id = ?")
        .bind(&id)
        .bind(&rid)
        .execute(&s.pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("Expense not found".into()));
    }
    log_activity(
        &s.pool,
        &rid,
        "EXPENSE_DELETED",
        "EXPENSE",
        &id,
        "Deleted expense entry",
        Some(&staff_id),
        &role,
        Some(&staff_name),
    )
    .await;
    ok(Value::Null)
}

async fn compute_live_drawer(
    db: &mut SqliteConnection,
    rid: &str,
    session_row: sqlx::sqlite::SqliteRow,
) -> Result<Value, AppError> {
    let mut session = record(session_row)?;
    let session_id = session["id"].as_str().unwrap_or_default().to_string();
    let opened_at = session["opened_at"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let opening_float = session["opening_float_paise"].as_i64().unwrap_or(0);

    let (cash_in, cash_out): (i64, i64) = sqlx::query_as(
        "SELECT coalesce(sum(amount_paise) FILTER (WHERE movement_type = 'CASH_IN'), 0),
                coalesce(sum(amount_paise) FILTER (WHERE movement_type IN ('CASH_OUT','SAFE_DROP','PETTY_CASH')), 0)
         FROM cash_movements
         WHERE session_id = ?",
    )
    .bind(&session_id)
    .fetch_one(&mut *db)
    .await?;

    let cash_sales: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(amount_paise), 0)
         FROM payments
         WHERE restaurant_id = ?
           AND payment_method = 'CASH'
           AND status = 'COMPLETED'
           AND legacy_unknown_timestamp = 0
           AND julianday(created_at) >= julianday(?)",
    )
    .bind(rid)
    .bind(&opened_at)
    .fetch_one(&mut *db)
    .await?;

    let expected = opening_float + cash_sales + cash_in - cash_out;
    session["cash_sales_paise"] = json!(cash_sales);
    session["cash_in_paise"] = json!(cash_in);
    session["cash_out_paise"] = json!(cash_out);
    session["expected_closing_paise"] = json!(expected);

    let movements = sqlx::query(
        "SELECT * FROM cash_movements WHERE session_id = ? ORDER BY created_at DESC, rowid DESC",
    )
    .bind(&session_id)
    .fetch_all(&mut *db)
    .await?;
    session["movements"] = json!(movements
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?);
    Ok(session)
}

async fn current_cash_drawer(State(s): State<StaffState>, h: HeaderMap) -> Response {
    let (_, _, _, rid) = actor(&s, &h).await?;
    let mut tx = s.pool.begin().await?;
    let row = sqlx::query(
        "SELECT * FROM cash_drawer_sessions
         WHERE restaurant_id = ? AND status = 'OPEN'
         ORDER BY opened_at DESC, rowid DESC
         LIMIT 1",
    )
    .bind(&rid)
    .fetch_optional(&mut *tx)
    .await?;
    let data = match row {
        Some(r) => compute_live_drawer(&mut tx, &rid, r).await?,
        None => Value::Null,
    };
    ok(data)
}

async fn cash_drawer_history(State(s): State<StaffState>, h: HeaderMap) -> Response {
    let (_, _, _, rid) = actor(&s, &h).await?;
    let rows = sqlx::query(
        "SELECT * FROM cash_drawer_sessions
         WHERE restaurant_id = ?
         ORDER BY opened_at DESC, rowid DESC
         LIMIT 50",
    )
    .bind(&rid)
    .fetch_all(&s.pool)
    .await?;
    ok(json!(rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?))
}

async fn open_cash_drawer(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<OpenCashDrawerPayload>,
) -> Response {
    let (staff_id, staff_name, role, rid) = actor(&s, &h).await?;
    if req.opening_float_paise < 0 {
        return Err(bad("Opening float cannot be negative"));
    }
    let mut tx = s.pool.begin().await?;
    let already_open: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM cash_drawer_sessions WHERE restaurant_id = ? AND status = 'OPEN')",
    )
    .bind(&rid)
    .fetch_one(&mut *tx)
    .await?;
    if already_open {
        return Err(bad("A cash drawer session is already open"));
    }
    let id = Uuid::new_v4().to_string();
    let row = sqlx::query(
        "INSERT INTO cash_drawer_sessions(id,restaurant_id,status,opening_float_paise,expected_closing_paise,opened_by_staff_id,notes)
         VALUES(?,?,'OPEN',?,?,?,?) RETURNING *",
    )
    .bind(&id)
    .bind(&rid)
    .bind(req.opening_float_paise)
    .bind(req.opening_float_paise)
    .bind(&staff_id)
    .bind(req.notes.as_deref().map(str::trim))
    .fetch_one(&mut *tx)
    .await?;
    let mut session = record(row)?;
    session["movements"] = json!([]);
    tx.commit().await?;
    log_activity(
        &s.pool,
        &rid,
        "CASH_DRAWER_OPENED",
        "CASH_DRAWER",
        &id,
        &format!(
            "Opened cash drawer with {} paise float",
            req.opening_float_paise
        ),
        Some(&staff_id),
        &role,
        Some(&staff_name),
    )
    .await;
    ok(session)
}

async fn record_cash_movement(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<CashMovementPayload>,
) -> Response {
    let (staff_id, staff_name, role, rid) = actor(&s, &h).await?;
    let kind = req.movement_type.trim().to_uppercase();
    if !matches!(
        kind.as_str(),
        "CASH_IN" | "CASH_OUT" | "SAFE_DROP" | "PETTY_CASH"
    ) {
        return Err(bad(
            "movement_type must be CASH_IN, CASH_OUT, SAFE_DROP, or PETTY_CASH",
        ));
    }
    if req.amount_paise <= 0 || req.reason.trim().is_empty() {
        return Err(bad("Positive amount and reason are required"));
    }
    let mut tx = s.pool.begin().await?;
    let session_id: Option<String> = sqlx::query_scalar(
        "SELECT id FROM cash_drawer_sessions
         WHERE restaurant_id = ? AND status = 'OPEN'
         ORDER BY opened_at DESC, rowid DESC
         LIMIT 1",
    )
    .bind(&rid)
    .fetch_optional(&mut *tx)
    .await?;
    let session_id = session_id.ok_or_else(|| bad("No open cash drawer session"))?;

    let id = Uuid::new_v4().to_string();
    let row = sqlx::query(
        "INSERT INTO cash_movements(id,restaurant_id,session_id,movement_type,amount_paise,reason,recorded_by_staff_id)
         VALUES(?,?,?,?,?,?,?) RETURNING *",
    )
    .bind(&id)
    .bind(&rid)
    .bind(&session_id)
    .bind(&kind)
    .bind(req.amount_paise)
    .bind(req.reason.trim())
    .bind(&staff_id)
    .fetch_one(&mut *tx)
    .await?;

    if kind == "CASH_IN" {
        sqlx::query(
            "UPDATE cash_drawer_sessions SET cash_in_paise = cash_in_paise + ? WHERE id = ?",
        )
        .bind(req.amount_paise)
        .bind(&session_id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "UPDATE cash_drawer_sessions SET cash_out_paise = cash_out_paise + ? WHERE id = ?",
        )
        .bind(req.amount_paise)
        .bind(&session_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    log_activity(
        &s.pool,
        &rid,
        "CASH_MOVEMENT",
        "CASH_DRAWER",
        &session_id,
        &format!("{kind}: {} paise ({})", req.amount_paise, req.reason.trim()),
        Some(&staff_id),
        &role,
        Some(&staff_name),
    )
    .await;
    ok(record(row)?)
}

async fn close_cash_drawer(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<CloseCashDrawerPayload>,
) -> Response {
    let (staff_id, staff_name, role, rid) = actor(&s, &h).await?;
    if req.actual_closing_paise < 0 {
        return Err(bad("Actual closing cash cannot be negative"));
    }
    let mut tx = s.pool.begin().await?;
    let open_row = sqlx::query(
        "SELECT * FROM cash_drawer_sessions
         WHERE restaurant_id = ? AND status = 'OPEN'
         ORDER BY opened_at DESC, rowid DESC
         LIMIT 1",
    )
    .bind(&rid)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| bad("No open cash drawer session"))?;

    let live = compute_live_drawer(&mut tx, &rid, open_row).await?;
    let session_id = live["id"].as_str().unwrap_or_default().to_string();
    let cash_sales = live["cash_sales_paise"].as_i64().unwrap_or(0);
    let cash_in = live["cash_in_paise"].as_i64().unwrap_or(0);
    let cash_out = live["cash_out_paise"].as_i64().unwrap_or(0);
    let expected = live["expected_closing_paise"].as_i64().unwrap_or(0);
    let discrepancy = req.actual_closing_paise - expected;

    let updated = sqlx::query(
        "UPDATE cash_drawer_sessions
         SET status = 'CLOSED',
             cash_sales_paise = ?,
             cash_in_paise = ?,
             cash_out_paise = ?,
             expected_closing_paise = ?,
             actual_closing_paise = ?,
             discrepancy_paise = ?,
             closed_by_staff_id = ?,
             notes = coalesce(?, notes),
             closed_at = datetime('now')
         WHERE id = ? AND restaurant_id = ?
         RETURNING *",
    )
    .bind(cash_sales)
    .bind(cash_in)
    .bind(cash_out)
    .bind(expected)
    .bind(req.actual_closing_paise)
    .bind(discrepancy)
    .bind(&staff_id)
    .bind(req.notes.as_deref().map(str::trim))
    .bind(&session_id)
    .bind(&rid)
    .fetch_one(&mut *tx)
    .await?;

    let mut out = record(updated)?;
    out["movements"] = live["movements"].clone();
    tx.commit().await?;
    log_activity(
        &s.pool,
        &rid,
        "CASH_DRAWER_CLOSED",
        "CASH_DRAWER",
        &session_id,
        &format!(
            "Closed cash drawer: expected {expected} paise, actual {} paise, discrepancy {discrepancy} paise",
            req.actual_closing_paise
        ),
        Some(&staff_id),
        &role,
        Some(&staff_name),
    )
    .await;
    ok(out)
}

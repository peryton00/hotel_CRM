use super::{bad, missing, ok, record, Response};
use crate::{
    error::AppError,
    models::inventory::*,
    services::inventory_service::InventoryService,
    sqlite_staff::{identity, StaffState},
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    routing::{get, post, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Row, SqliteConnection};
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

pub(super) fn routes() -> Router<StaffState> {
    Router::new()
        .route("/api/v1/inventory/items", get(list).post(create))
        .route("/api/v1/inventory/items/:id", put(update))
        .route("/api/v1/inventory/items/:id/purchase", post(purchase))
        .route(
            "/api/v1/inventory/items/:id/price-history",
            get(item_price_history),
        )
        .route("/api/v1/inventory/price-history", get(price_history))
        .route("/api/v1/inventory/low-stock", get(low_stock))
        .route("/api/v1/inventory/wastage", post(waste))
        .route("/api/v1/inventory/movements", get(movements))
        .route(
            "/api/v1/inventory/recipes",
            get(list_recipes).post(save_recipe),
        )
        .route(
            "/api/v1/inventory/recipes/:id",
            get(get_recipe).put(update_recipe).delete(delete_recipe),
        )
}

#[derive(Debug, Deserialize)]
struct PurchaseRequest {
    quantity: f64,
    unit_of_measure: Option<String>,
    cost_per_unit_paise: Option<i64>,
    notes: Option<String>,
    idempotency_key: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RecipeIngredientInput {
    inventory_item_id: String,
    quantity: f64,
    unit_of_measure: String,
    notes: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SaveRecipeRequest {
    menu_item_id: Option<String>,
    yield_quantity: Option<f64>,
    preparation_notes: Option<String>,
    ingredients: Vec<RecipeIngredientInput>,
}

async fn list(State(s): State<StaffState>, h: HeaderMap) -> Response {
    super::catalog(
        s,
        h,
        "SELECT *, (current_stock <= reorder_level) AS is_low_stock FROM inventory_items WHERE restaurant_id=? ORDER BY name",
    )
    .await
}

async fn low_stock(State(s): State<StaffState>, h: HeaderMap) -> Response {
    super::catalog(
        s,
        h,
        "SELECT *, 1 AS is_low_stock FROM inventory_items WHERE restaurant_id=? AND is_active=1 AND current_stock <= reorder_level ORDER BY (current_stock - reorder_level) ASC, name ASC",
    )
    .await
}

async fn create(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<CreateInventoryItemRequest>,
) -> Response {
    let (staff, _, _, _) = identity(&s, &h).await?;
    let rid = super::catalog_admin::manager(&s, &h).await?;
    if req.name.trim().is_empty()
        || req.initial_stock.unwrap_or(0.) < 0.
        || req.cost_per_unit_paise < 0
    {
        return Err(bad("Invalid inventory item"));
    }
    let mut tx = s.pool.begin().await?;
    let id = Uuid::new_v4().to_string();
    let initial = req.initial_stock.unwrap_or(0.);
    let row = sqlx::query(
        "INSERT INTO inventory_items(id,restaurant_id,name,sku,category,unit_of_measure,current_stock,reorder_level,cost_per_unit_paise) VALUES(?,?,?,?,?,?,?,?,?) RETURNING *, (current_stock <= reorder_level) AS is_low_stock",
    )
    .bind(&id)
    .bind(&rid)
    .bind(req.name)
    .bind(req.sku)
    .bind(req.category)
    .bind(req.unit_of_measure)
    .bind(initial)
    .bind(req.reorder_level.unwrap_or(0.))
    .bind(req.cost_per_unit_paise)
    .fetch_one(&mut *tx)
    .await?;
    if initial > 0. {
        let cost = InventoryService::calculate_wastage_cost(initial, req.cost_per_unit_paise);
        insert_movement(
            &mut tx,
            &rid,
            &id,
            "purchase",
            initial,
            initial,
            Some(req.cost_per_unit_paise),
            Some(cost),
            None,
            None,
            None,
            Some("Initial stock"),
        )
        .await?;
    }
    if req.cost_per_unit_paise > 0 {
        insert_price_history(
            &mut tx,
            &rid,
            &id,
            req.cost_per_unit_paise,
            None,
            "initial",
            Some("Initial item cost"),
            Some(&staff),
        )
        .await?;
    }
    tx.commit().await?;
    ok(record(row)?)
}

#[allow(clippy::too_many_arguments)]
async fn insert_movement(
    db: &mut SqliteConnection,
    rid: &str,
    item: &str,
    kind: &str,
    delta: f64,
    balance: f64,
    unit_cost_paise: Option<i64>,
    total_cost_paise: Option<i64>,
    order_id: Option<&str>,
    waste_id: Option<&str>,
    idempotency_key: Option<&str>,
    notes: Option<&str>,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO stock_movements(id,restaurant_id,inventory_item_id,movement_type,quantity,balance_after,unit_cost_paise,total_cost_paise,reference_order_id,reference_wastage_id,idempotency_key,notes) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(rid)
    .bind(item)
    .bind(kind)
    .bind(delta)
    .bind(balance)
    .bind(unit_cost_paise)
    .bind(total_cost_paise)
    .bind(order_id)
    .bind(waste_id)
    .bind(idempotency_key)
    .bind(notes)
    .execute(db)
    .await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn insert_price_history(
    db: &mut SqliteConnection,
    rid: &str,
    item: &str,
    cost_per_unit_paise: i64,
    previous_cost_paise: Option<i64>,
    source: &str,
    notes: Option<&str>,
    staff_id: Option<&str>,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO ingredient_price_history(id,restaurant_id,inventory_item_id,cost_per_unit_paise,previous_cost_paise,source,notes,recorded_by_staff_id) VALUES(?,?,?,?,?,?,?,?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(rid)
    .bind(item)
    .bind(cost_per_unit_paise)
    .bind(previous_cost_paise)
    .bind(source)
    .bind(notes)
    .bind(staff_id)
    .execute(db)
    .await?;
    Ok(())
}

async fn update(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdateInventoryItemRequest>,
) -> Response {
    let (staff, _, _, _) = identity(&s, &h).await?;
    let rid = super::catalog_admin::manager(&s, &h).await?;
    if req.current_stock.is_some_and(|v| v < 0.) || req.cost_per_unit_paise.is_some_and(|v| v < 0) {
        return Err(bad("Invalid stock or cost"));
    }
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    let (old_stock, old_cost): (f64, i64) = sqlx::query_as(
        "SELECT current_stock, cost_per_unit_paise FROM inventory_items WHERE restaurant_id=? AND id=?",
    )
    .bind(&rid)
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| bad("Unknown inventory item"))?;
    let row = sqlx::query(
        "UPDATE inventory_items SET name=coalesce(?,name),sku=coalesce(?,sku),category=coalesce(?,category),unit_of_measure=coalesce(?,unit_of_measure),current_stock=coalesce(?,current_stock),reorder_level=coalesce(?,reorder_level),cost_per_unit_paise=coalesce(?,cost_per_unit_paise),updated_at=CURRENT_TIMESTAMP WHERE id=? RETURNING *, (current_stock <= reorder_level) AS is_low_stock",
    )
    .bind(req.name)
    .bind(req.sku)
    .bind(req.category)
    .bind(req.unit_of_measure)
    .bind(req.current_stock)
    .bind(req.reorder_level)
    .bind(req.cost_per_unit_paise)
    .bind(&id)
    .fetch_one(&mut *tx)
    .await?;
    let effective_cost = req.cost_per_unit_paise.unwrap_or(old_cost);
    if let Some(stock) = req.current_stock.filter(|v| (*v - old_stock).abs() > 1e-9) {
        let delta = stock - old_stock;
        let total_cost = InventoryService::calculate_wastage_cost(delta.abs(), effective_cost);
        insert_movement(
            &mut tx,
            &rid,
            &id,
            "adjustment",
            delta,
            stock,
            Some(effective_cost),
            Some(if delta >= 0. { total_cost } else { -total_cost }),
            None,
            None,
            None,
            Some("Manual stock adjustment"),
        )
        .await?;
    }
    if let Some(new_cost) = req.cost_per_unit_paise.filter(|v| *v != old_cost) {
        insert_price_history(
            &mut tx,
            &rid,
            &id,
            new_cost,
            Some(old_cost),
            "manual",
            Some("Updated unit cost"),
            Some(&staff),
        )
        .await?;
    }
    tx.commit().await?;
    ok(record(row)?)
}

async fn purchase(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<PurchaseRequest>,
) -> Response {
    let (staff, _, _, _) = identity(&s, &h).await?;
    let rid = super::catalog_admin::manager(&s, &h).await?;
    if req.quantity <= 0. || req.cost_per_unit_paise.is_some_and(|v| v < 0) {
        return Err(bad(
            "Purchase quantity must be positive and cost non-negative",
        ));
    }
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    if let Some(k) = &req.idempotency_key {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM stock_movements WHERE restaurant_id=? AND idempotency_key=?)",
        )
        .bind(&rid)
        .bind(k)
        .fetch_one(&mut *tx)
        .await?;
        if exists {
            let row = sqlx::query(
                "SELECT *, (current_stock <= reorder_level) AS is_low_stock FROM inventory_items WHERE restaurant_id=? AND id=?",
            )
            .bind(&rid)
            .bind(&id)
            .fetch_one(&mut *tx)
            .await?;
            return ok(record(row)?);
        }
    }
    let (old_stock, item_unit, old_cost): (f64, String, i64) = sqlx::query_as(
        "SELECT current_stock, unit_of_measure, cost_per_unit_paise FROM inventory_items WHERE restaurant_id=? AND id=?",
    )
    .bind(&rid)
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| bad("Unknown inventory item"))?;
    let added = match req.unit_of_measure.as_deref() {
        Some(u) => InventoryService::convert_quantity(req.quantity, u, &item_unit)?,
        None => req.quantity,
    };
    let new_stock = old_stock + added;
    let effective_cost = req.cost_per_unit_paise.unwrap_or(old_cost);
    let row = sqlx::query(
        "UPDATE inventory_items SET current_stock=?, cost_per_unit_paise=?, updated_at=CURRENT_TIMESTAMP WHERE id=? RETURNING *, (current_stock <= reorder_level) AS is_low_stock",
    )
    .bind(new_stock)
    .bind(effective_cost)
    .bind(&id)
    .fetch_one(&mut *tx)
    .await?;
    let total_cost = InventoryService::calculate_wastage_cost(added, effective_cost);
    insert_movement(
        &mut tx,
        &rid,
        &id,
        "purchase",
        added,
        new_stock,
        Some(effective_cost),
        Some(total_cost),
        None,
        None,
        req.idempotency_key.as_deref(),
        req.notes.as_deref().or(Some("Stock purchase")),
    )
    .await?;
    if req.cost_per_unit_paise.is_some() {
        insert_price_history(
            &mut tx,
            &rid,
            &id,
            effective_cost,
            Some(old_cost),
            "purchase",
            req.notes.as_deref(),
            Some(&staff),
        )
        .await?;
    }
    tx.commit().await?;
    ok(record(row)?)
}

async fn item_price_history(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let rows = sqlx::query(
        "SELECT * FROM ingredient_price_history WHERE restaurant_id=? AND inventory_item_id=? ORDER BY created_at DESC, rowid DESC",
    )
    .bind(rid)
    .bind(id)
    .fetch_all(&s.pool)
    .await?;
    ok(json!(rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?))
}

async fn price_history(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let rows = sqlx::query(
        "SELECT * FROM ingredient_price_history WHERE restaurant_id=?1 AND (?2 IS NULL OR inventory_item_id=?2) ORDER BY created_at DESC, rowid DESC",
    )
    .bind(rid)
    .bind(q.get("item_id"))
    .fetch_all(&s.pool)
    .await?;
    ok(json!(rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?))
}

async fn waste(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<RecordWastageRequest>,
) -> Response {
    let (staff, _, _, rid) = identity(&s, &h).await?;
    let item = req.inventory_item_id.to_string();
    if req.quantity <= 0. || req.reason.trim().is_empty() {
        return Err(bad("Provide a positive wastage quantity and reason"));
    }
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    if let Some(k) = &req.idempotency_key {
        if let Some(row) =
            sqlx::query("SELECT * FROM wastage_records WHERE restaurant_id=? AND idempotency_key=?")
                .bind(&rid)
                .bind(k)
                .fetch_optional(&mut *tx)
                .await?
        {
            let saved = record(row)?;
            if saved["inventory_item_id"] != item
                || saved["quantity"] != req.quantity
                || saved["unit_of_measure"] != req.unit_of_measure
            {
                return Err(bad("Wastage request key already used"));
            }
            return ok(saved);
        }
    }
    let (stock, unit, cost): (f64, String, i64) = sqlx::query_as(
        "SELECT current_stock,unit_of_measure,cost_per_unit_paise FROM inventory_items WHERE restaurant_id=? AND id=?",
    )
    .bind(&rid)
    .bind(&item)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| bad("Unknown inventory item"))?;
    let used = InventoryService::convert_quantity(req.quantity, &req.unit_of_measure, &unit)?;
    if used > stock {
        return Err(bad("Wastage exceeds available stock"));
    }
    let balance = stock - used;
    let id = Uuid::new_v4().to_string();
    let wastage_cost = InventoryService::calculate_wastage_cost(used, cost);
    let row = sqlx::query(
        "INSERT INTO wastage_records(id,restaurant_id,inventory_item_id,quantity,unit_of_measure,cost_impact_paise,reason,reported_by_staff_id,idempotency_key) VALUES(?,?,?,?,?,?,?,?,?) RETURNING *",
    )
    .bind(&id)
    .bind(&rid)
    .bind(&item)
    .bind(req.quantity)
    .bind(req.unit_of_measure)
    .bind(wastage_cost)
    .bind(req.reason)
    .bind(staff)
    .bind(req.idempotency_key)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE inventory_items SET current_stock=?,updated_at=CURRENT_TIMESTAMP WHERE id=?",
    )
    .bind(balance)
    .bind(&item)
    .execute(&mut *tx)
    .await?;
    insert_movement(
        &mut tx,
        &rid,
        &item,
        "wastage",
        -used,
        balance,
        Some(cost),
        Some(wastage_cost),
        None,
        Some(&id),
        None,
        Some("Manual wastage"),
    )
    .await?;
    tx.commit().await?;
    ok(record(row)?)
}

async fn movements(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let rows = sqlx::query(
        "SELECT *,quantity AS quantity_change FROM stock_movements WHERE restaurant_id=?1 AND (?2 IS NULL OR inventory_item_id=?2) ORDER BY created_at DESC,rowid DESC",
    )
    .bind(rid)
    .bind(q.get("item_id"))
    .fetch_all(&s.pool)
    .await?;
    ok(json!(rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?))
}

async fn recipe_snapshot(
    db: &mut SqliteConnection,
    rid: &str,
    recipe_id: &str,
) -> Result<Value, AppError> {
    let row = sqlx::query(
        "SELECT r.*, m.name AS menu_item_name FROM recipes r LEFT JOIN menu_items m ON m.id=r.menu_item_id WHERE r.restaurant_id=? AND r.id=?",
    )
    .bind(rid)
    .bind(recipe_id)
    .fetch_optional(&mut *db)
    .await?
    .ok_or_else(missing)?;
    let mut recipe = record(row)?;
    let ingredients = sqlx::query(
        "SELECT ri.*, ii.name AS ingredient_name, ii.unit_of_measure AS item_unit_of_measure, ii.cost_per_unit_paise, ii.current_stock FROM recipe_ingredients ri JOIN inventory_items ii ON ii.id=ri.inventory_item_id WHERE ri.recipe_id=? ORDER BY ii.name",
    )
    .bind(recipe_id)
    .fetch_all(&mut *db)
    .await?;
    recipe["ingredients"] = json!(ingredients
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?);
    Ok(recipe)
}

async fn list_recipes(State(s): State<StaffState>, h: HeaderMap) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let mut tx = s.pool.begin().await?;
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM recipes WHERE restaurant_id=? ORDER BY created_at DESC")
            .bind(&rid)
            .fetch_all(&mut *tx)
            .await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(recipe_snapshot(&mut tx, &rid, &id).await?);
    }
    Ok(Json(json!({"success": true, "data": out})))
}

async fn get_recipe(State(s): State<StaffState>, h: HeaderMap, Path(id): Path<String>) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let mut tx = s.pool.begin().await?;
    let recipe_id: String = sqlx::query_scalar(
        "SELECT id FROM recipes WHERE restaurant_id=? AND (id=? OR menu_item_id=?)",
    )
    .bind(&rid)
    .bind(&id)
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound("Recipe not found".into()))?;
    ok(recipe_snapshot(&mut tx, &rid, &recipe_id).await?)
}

async fn upsert_recipe_inner(
    db: &mut SqliteConnection,
    rid: &str,
    menu_item_id: &str,
    req: SaveRecipeRequest,
) -> Result<Value, AppError> {
    let yield_qty = req.yield_quantity.unwrap_or(1.0);
    if yield_qty <= 0. || req.ingredients.is_empty() {
        return Err(bad(
            "Recipe needs a positive yield and at least one ingredient",
        ));
    }
    let menu_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM menu_items WHERE restaurant_id=? AND id=?)",
    )
    .bind(rid)
    .bind(menu_item_id)
    .fetch_one(&mut *db)
    .await?;
    if !menu_exists {
        return Err(bad("Unknown menu item"));
    }
    for ing in &req.ingredients {
        if ing.quantity <= 0. {
            return Err(bad("Ingredient quantity must be positive"));
        }
        let item_unit: String = sqlx::query_scalar(
            "SELECT unit_of_measure FROM inventory_items WHERE restaurant_id=? AND id=?",
        )
        .bind(rid)
        .bind(&ing.inventory_item_id)
        .fetch_optional(&mut *db)
        .await?
        .ok_or_else(|| bad("Unknown inventory item in recipe"))?;
        InventoryService::convert_quantity(ing.quantity, &ing.unit_of_measure, &item_unit)?;
    }

    let existing_id: Option<String> =
        sqlx::query_scalar("SELECT id FROM recipes WHERE restaurant_id=? AND menu_item_id=?")
            .bind(rid)
            .bind(menu_item_id)
            .fetch_optional(&mut *db)
            .await?;
    let recipe_id = match existing_id {
        Some(id) => {
            sqlx::query(
                "UPDATE recipes SET yield_quantity=?, preparation_notes=?, updated_at=CURRENT_TIMESTAMP WHERE id=?",
            )
            .bind(yield_qty)
            .bind(&req.preparation_notes)
            .bind(&id)
            .execute(&mut *db)
            .await?;
            sqlx::query("DELETE FROM recipe_ingredients WHERE recipe_id=?")
                .bind(&id)
                .execute(&mut *db)
                .await?;
            id
        }
        None => {
            let id = Uuid::new_v4().to_string();
            sqlx::query(
                "INSERT INTO recipes(id,restaurant_id,menu_item_id,yield_quantity,preparation_notes) VALUES(?,?,?,?,?)",
            )
            .bind(&id)
            .bind(rid)
            .bind(menu_item_id)
            .bind(yield_qty)
            .bind(&req.preparation_notes)
            .execute(&mut *db)
            .await?;
            id
        }
    };
    for ing in req.ingredients {
        sqlx::query(
            "INSERT INTO recipe_ingredients(id,recipe_id,inventory_item_id,quantity,unit_of_measure,notes) VALUES(?,?,?,?,?,?)",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(&recipe_id)
        .bind(ing.inventory_item_id)
        .bind(ing.quantity)
        .bind(ing.unit_of_measure)
        .bind(ing.notes)
        .execute(&mut *db)
        .await?;
    }
    recipe_snapshot(db, rid, &recipe_id).await
}

async fn save_recipe(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<SaveRecipeRequest>,
) -> Response {
    let rid = super::catalog_admin::manager(&s, &h).await?;
    let menu_item_id = req
        .menu_item_id
        .clone()
        .ok_or_else(|| bad("menu_item_id is required"))?;
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    let data = upsert_recipe_inner(&mut tx, &rid, &menu_item_id, req).await?;
    tx.commit().await?;
    ok(data)
}

async fn update_recipe(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<SaveRecipeRequest>,
) -> Response {
    let rid = super::catalog_admin::manager(&s, &h).await?;
    let mut tx = s.pool.begin_with("BEGIN IMMEDIATE").await?;
    let menu_item_id: Option<String> = sqlx::query_scalar(
        "SELECT menu_item_id FROM recipes WHERE restaurant_id=? AND (id=? OR menu_item_id=?)",
    )
    .bind(&rid)
    .bind(&id)
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?;
    let target_menu_id = menu_item_id
        .or_else(|| req.menu_item_id.clone())
        .ok_or_else(|| AppError::NotFound("Recipe not found".into()))?;
    let data = upsert_recipe_inner(&mut tx, &rid, &target_menu_id, req).await?;
    tx.commit().await?;
    ok(data)
}

async fn delete_recipe(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let rid = super::catalog_admin::manager(&s, &h).await?;
    let res = sqlx::query("DELETE FROM recipes WHERE restaurant_id=? AND (id=? OR menu_item_id=?)")
        .bind(&rid)
        .bind(&id)
        .bind(&id)
        .execute(&s.pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("Recipe not found".into()));
    }
    ok(json!({"deleted": true, "id": id}))
}

async fn compute_order_requirements(
    db: &mut SqliteConnection,
    rid: &str,
    order_id: &str,
) -> Result<HashMap<String, f64>, AppError> {
    let rows = sqlx::query(
        "SELECT ri.inventory_item_id, ri.quantity AS recipe_qty, ri.unit_of_measure AS recipe_unit, r.yield_quantity, oi.quantity AS order_qty, ii.unit_of_measure AS item_unit
         FROM order_items oi
         JOIN recipes r ON r.menu_item_id = oi.menu_item_id AND r.restaurant_id = ?1
         JOIN recipe_ingredients ri ON ri.recipe_id = r.id
         JOIN inventory_items ii ON ii.id = ri.inventory_item_id AND ii.restaurant_id = ?1
         WHERE oi.order_id = ?2",
    )
    .bind(rid)
    .bind(order_id)
    .fetch_all(&mut *db)
    .await?;

    let mut needed: HashMap<String, f64> = HashMap::new();
    for row in rows {
        let item_id: String = row.try_get("inventory_item_id")?;
        let recipe_qty: f64 = row.try_get("recipe_qty")?;
        let recipe_unit: String = row.try_get("recipe_unit")?;
        let yield_qty: f64 = row.try_get("yield_quantity")?;
        let order_qty: i64 = row.try_get("order_qty")?;
        let item_unit: String = row.try_get("item_unit")?;
        let raw_qty = recipe_qty * (order_qty as f64) / yield_qty.max(1e-9);
        let converted = InventoryService::convert_quantity(raw_qty, &recipe_unit, &item_unit)?;
        *needed.entry(item_id).or_insert(0.0) += converted;
    }
    Ok(needed)
}

async fn net_order_consumption(
    db: &mut SqliteConnection,
    rid: &str,
    order_id: &str,
) -> Result<HashMap<String, (f64, i64)>, AppError> {
    let rows = sqlx::query(
        "SELECT inventory_item_id,
                COALESCE(SUM(-quantity), 0.0) AS net_qty,
                COALESCE(MAX(unit_cost_paise), 0) AS unit_cost_paise
         FROM stock_movements
         WHERE restaurant_id=? AND reference_order_id=? AND movement_type IN ('consumption','return')
         GROUP BY inventory_item_id",
    )
    .bind(rid)
    .bind(order_id)
    .fetch_all(&mut *db)
    .await?;

    let mut map = HashMap::new();
    for row in rows {
        let item_id: String = row.try_get("inventory_item_id")?;
        let net_qty: f64 = row.try_get("net_qty")?;
        let unit_cost: i64 = row.try_get("unit_cost_paise")?;
        if net_qty > 1e-9 {
            map.insert(item_id, (net_qty, unit_cost));
        }
    }
    Ok(map)
}

async fn apply_order_delta(
    db: &mut SqliteConnection,
    rid: &str,
    order_id: &str,
    item_id: &str,
    delta_consume: f64,
    idempotency_key: Option<&str>,
    notes: Option<&str>,
) -> Result<(), AppError> {
    if delta_consume.abs() <= 1e-9 {
        return Ok(());
    }
    if let Some(k) = idempotency_key {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM stock_movements WHERE restaurant_id=? AND idempotency_key=?)",
        )
        .bind(rid)
        .bind(k)
        .fetch_one(&mut *db)
        .await?;
        if exists {
            return Ok(());
        }
    }
    let (current_stock, unit_cost): (f64, i64) = sqlx::query_as(
        "SELECT current_stock, cost_per_unit_paise FROM inventory_items WHERE restaurant_id=? AND id=?",
    )
    .bind(rid)
    .bind(item_id)
    .fetch_one(&mut *db)
    .await?;
    let new_stock = current_stock - delta_consume;
    let kind = if delta_consume > 0. {
        "consumption"
    } else {
        "return"
    };
    let signed_qty = -delta_consume;
    let abs_cost = InventoryService::calculate_wastage_cost(delta_consume.abs(), unit_cost);
    let signed_cost = if delta_consume > 0. {
        abs_cost
    } else {
        -abs_cost
    };
    sqlx::query(
        "UPDATE inventory_items SET current_stock=?, updated_at=CURRENT_TIMESTAMP WHERE id=?",
    )
    .bind(new_stock)
    .bind(item_id)
    .execute(&mut *db)
    .await?;
    insert_movement(
        db,
        rid,
        item_id,
        kind,
        signed_qty,
        new_stock,
        Some(unit_cost),
        Some(signed_cost),
        Some(order_id),
        None,
        idempotency_key,
        notes,
    )
    .await
}

pub(crate) async fn deduct_order_recipes(
    db: &mut SqliteConnection,
    rid: &str,
    order_id: &str,
) -> Result<(), AppError> {
    let already_dispatched: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM stock_movements WHERE restaurant_id=? AND reference_order_id=? AND movement_type='consumption')",
    )
    .bind(rid)
    .bind(order_id)
    .fetch_one(&mut *db)
    .await?;
    if already_dispatched {
        return Ok(());
    }
    let needed = compute_order_requirements(db, rid, order_id).await?;
    for (item_id, qty) in needed {
        let idem = format!("order-dispatch:{order_id}:{item_id}");
        apply_order_delta(
            db,
            rid,
            order_id,
            &item_id,
            qty,
            Some(&idem),
            Some("Kitchen dispatch recipe consumption"),
        )
        .await?;
    }
    Ok(())
}

pub(crate) async fn reconcile_order_edit(
    db: &mut SqliteConnection,
    rid: &str,
    order_id: &str,
) -> Result<(), AppError> {
    let already_dispatched: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM stock_movements WHERE restaurant_id=? AND reference_order_id=? AND movement_type='consumption')",
    )
    .bind(rid)
    .bind(order_id)
    .fetch_one(&mut *db)
    .await?;
    if !already_dispatched {
        return Ok(());
    }
    let needed = compute_order_requirements(db, rid, order_id).await?;
    let consumed = net_order_consumption(db, rid, order_id).await?;
    let keys: BTreeSet<String> = needed.keys().chain(consumed.keys()).cloned().collect();
    for item_id in keys {
        let target = needed.get(&item_id).copied().unwrap_or(0.0);
        let already = consumed.get(&item_id).map(|v| v.0).unwrap_or(0.0);
        let delta = target - already;
        if delta.abs() > 1e-9 {
            apply_order_delta(
                db,
                rid,
                order_id,
                &item_id,
                delta,
                None,
                Some("Order edit quantity delta"),
            )
            .await?;
        }
    }
    Ok(())
}

pub(crate) async fn cancel_order_inventory(
    db: &mut SqliteConnection,
    rid: &str,
    order_id: &str,
    staff_id: &str,
    return_stock: bool,
    reason: Option<&str>,
) -> Result<(), AppError> {
    let consumed = net_order_consumption(db, rid, order_id).await?;
    if consumed.is_empty() {
        return Ok(());
    }
    if return_stock {
        for (item_id, (qty, _)) in consumed {
            let idem = format!("order-cancel-return:{order_id}:{item_id}");
            apply_order_delta(
                db,
                rid,
                order_id,
                &item_id,
                -qty,
                Some(&idem),
                Some(reason.unwrap_or("Order cancelled - stock returned")),
            )
            .await?;
        }
    } else {
        for (item_id, (qty, unit_cost)) in consumed {
            let unit: String = sqlx::query_scalar(
                "SELECT unit_of_measure FROM inventory_items WHERE restaurant_id=? AND id=?",
            )
            .bind(rid)
            .bind(&item_id)
            .fetch_one(&mut *db)
            .await?;
            let cost_impact = InventoryService::calculate_wastage_cost(qty, unit_cost);
            let idem = format!("order-cancel-waste:{order_id}:{item_id}");
            sqlx::query(
                "INSERT INTO wastage_records(id,restaurant_id,inventory_item_id,quantity,unit_of_measure,cost_impact_paise,reason,reported_by_staff_id,idempotency_key)
                 VALUES(?,?,?,?,?,?,?,?,?)
                 ON CONFLICT(restaurant_id,idempotency_key) DO NOTHING",
            )
            .bind(Uuid::new_v4().to_string())
            .bind(rid)
            .bind(&item_id)
            .bind(qty)
            .bind(unit)
            .bind(cost_impact)
            .bind(reason.unwrap_or("Order cancelled - prepared food wastage"))
            .bind(staff_id)
            .bind(idem)
            .execute(&mut *db)
            .await?;
        }
    }
    Ok(())
}

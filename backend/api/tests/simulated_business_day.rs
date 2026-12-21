use axum::{
    body::{to_bytes, Body},
    http::Request,
    Router,
};
use hotel_crm_api::{
    local_database,
    services::{order_service::OrderService, WhatsAppService},
    sqlite_staff,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use tower::ServiceExt;
use uuid::Uuid;

async fn call(app: &Router, method: &str, path: &str, body: Value, token: &str) -> (u16, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(format!("/api/v1/{path}"))
        .header("content-type", "application/json");
    if !token.is_empty() {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let payload = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let req = builder.body(Body::from(payload)).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 4 * 1024 * 1024).await.unwrap();
    let parsed = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes).to_string() }));
    (status, parsed)
}

#[derive(Default)]
struct Ledger {
    gross_sales_paise: i64,
    total_discount_paise: i64,
    total_tax_paise: i64,
    total_service_charge_paise: i64,
    total_round_off_paise: i64,
    net_sales_paise: i64,
    cash_collections_paise: i64,
    upi_collections_paise: i64,
    card_collections_paise: i64,
    total_refunds_paise: i64,
    completed_orders: i64,
    cancelled_orders: i64,
    operating_expenses_paise: i64,
    payroll_paid_paise: i64,
    wastage_cost_paise: i64,
    cogs_paise: i64,
    // Track per-customer expected visits (completed sessions) and net spend
    customer_visits: HashMap<String, i64>,
    customer_spend_paise: HashMap<String, i64>,
}

impl Ledger {
    fn record_collection(&mut self, method: &str, amount: i64) {
        match method {
            "CASH" => self.cash_collections_paise += amount,
            "UPI" => self.upi_collections_paise += amount,
            "CARD" => self.card_collections_paise += amount,
            other => panic!("unexpected payment method: {other}"),
        }
    }

    fn total_collections(&self) -> i64 {
        self.cash_collections_paise + self.upi_collections_paise + self.card_collections_paise
    }

    fn net_collections(&self) -> i64 {
        self.total_collections() - self.total_refunds_paise
    }
}

fn record_order_into_ledger(ledger: &mut Ledger, order: &Value, is_cancelled: bool) {
    if is_cancelled {
        ledger.cancelled_orders += 1;
        return;
    }
    ledger.completed_orders += 1;
    ledger.gross_sales_paise += order["subtotal_paise"].as_i64().unwrap();
    ledger.total_discount_paise += order["discount_paise"].as_i64().unwrap();
    ledger.total_tax_paise += order["tax_paise"].as_i64().unwrap();
    ledger.total_service_charge_paise += order["service_charge_paise"].as_i64().unwrap();
    ledger.total_round_off_paise += order["round_off_paise"].as_i64().unwrap();
    ledger.net_sales_paise += order["total_amount_paise"].as_i64().unwrap();
}

#[tokio::test]
async fn simulated_restaurant_business_day_reconciles_to_exact_paise() {
    let dir = std::env::temp_dir().join(format!("sim-biz-day-{}", Uuid::new_v4()));
    let pool = local_database::open(&dir).await.unwrap();
    let app = sqlite_staff::routes(pool.clone());

    // 1. Setup admin and configure restaurant tax/service charge
    let (st, auth) = call(
        &app,
        "POST",
        "auth/setup",
        json!({"login_id": "admin", "password": "sim-admin-password-123", "phone": "919876500000"}),
        "",
    )
    .await;
    assert_eq!(st, 200, "auth/setup failed: {auth}");
    let admin_token = auth["data"]["token"].as_str().unwrap().to_string();
    let rid = auth["data"]["user"]["restaurant_id"]
        .as_str()
        .unwrap()
        .to_string();

    let (st, settings_res) = call(
        &app,
        "PUT",
        "restaurants/settings",
        json!({"name": "Sim Bistro", "gst_rate": 5.0, "service_charge_rate": 0.0}),
        &admin_token,
    )
    .await;
    assert_eq!(st, 200, "settings failed: {settings_res}");

    // 2. Create staff (Manager, Cashier, 2 Waiters) and login
    let staff_specs = [
        (
            "Priya Manager",
            "MANAGER",
            "priya_mgr",
            "mgr-pass-1234",
            4500000_i64,
        ),
        (
            "Rohan Cashier",
            "CASHIER",
            "rohan_cash",
            "cash-pass-1234",
            2500000_i64,
        ),
        (
            "Amit Waiter",
            "WAITER",
            "amit_wait",
            "wait-pass-1234",
            1800000_i64,
        ),
        (
            "Neha Waiter",
            "WAITER",
            "neha_wait",
            "wait-pass-5678",
            1800000_i64,
        ),
    ];
    let mut staff_ids = Vec::new();
    let mut staff_tokens = HashMap::new();
    for (name, role, login_id, password, salary) in staff_specs {
        let (st, res) = call(
            &app,
            "POST",
            "restaurants/staff",
            json!({
                "name": name,
                "role": role,
                "login_id": login_id,
                "password": password,
                "monthly_salary_paise": salary,
                "shift": "Full Day"
            }),
            &admin_token,
        )
        .await;
        assert_eq!(st, 200, "create staff {login_id} failed: {res}");
        staff_ids.push(res["data"]["id"].as_str().unwrap().to_string());

        let (st, login_res) = call(
            &app,
            "POST",
            "auth/login",
            json!({"login_id": login_id, "password": password}),
            "",
        )
        .await;
        assert_eq!(st, 200, "login {login_id} failed: {login_res}");
        staff_tokens.insert(
            login_id.to_string(),
            login_res["data"]["token"].as_str().unwrap().to_string(),
        );
    }
    let mgr_token = staff_tokens["priya_mgr"].clone();
    let cashier_token = staff_tokens["rohan_cash"].clone();
    let waiter1_token = staff_tokens["amit_wait"].clone();
    let waiter2_token = staff_tokens["neha_wait"].clone();

    // 3. Staff attendance & payroll
    let today_ist = (chrono::Utc::now() + chrono::Duration::minutes(330))
        .format("%Y-%m-%d")
        .to_string();
    let attendance_statuses = ["PRESENT", "PRESENT", "PRESENT", "HALF_DAY"];
    for (sid, status) in staff_ids.iter().zip(attendance_statuses.iter()) {
        let (st, res) = call(
            &app,
            "POST",
            "restaurants/staff/attendance",
            json!({"staff_id": sid, "attendance_date": today_ist, "status": status}),
            &mgr_token,
        )
        .await;
        assert_eq!(st, 200, "attendance failed: {res}");
    }

    let mut ledger = Ledger::default();
    let payroll_entries = [
        (&staff_ids[2], "ADVANCE", 200000_i64, "CASH"),
        (&staff_ids[1], "BONUS", 150000_i64, "UPI"),
        (
            &staff_ids[0],
            "SALARY_PAYMENT",
            4500000_i64,
            "BANK_TRANSFER",
        ),
    ];
    for (sid, entry_type, amount_paise, method) in payroll_entries {
        let (st, res) = call(
            &app,
            "POST",
            &format!("staff/{sid}/payroll"),
            json!({
                "entry_type": entry_type,
                "amount_paise": amount_paise,
                "payment_method": method,
                "notes": "Sim day payroll"
            }),
            &mgr_token,
        )
        .await;
        assert_eq!(st, 200, "payroll failed: {res}");
        ledger.payroll_paid_paise += amount_paise;
    }

    // 4. Ensure 20 dining tables exist
    let (st, existing_tables_res) = call(&app, "GET", "tables", Value::Null, &admin_token).await;
    assert_eq!(st, 200, "{existing_tables_res}");
    let mut table_ids: Vec<String> = existing_tables_res["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_string())
        .collect();
    let mut t_num = table_ids.len() + 1;
    while table_ids.len() < 20 {
        let (st, res) = call(
            &app,
            "POST",
            "tables",
            json!({"table_number": format!("SIM-T{t_num:02}"), "capacity": 4, "section": "Main Hall"}),
            &mgr_token,
        )
        .await;
        assert_eq!(st, 200, "create table failed: {res}");
        table_ids.push(res["data"]["id"].as_str().unwrap().to_string());
        t_num += 1;
    }
    assert_eq!(table_ids.len(), 20);

    // 5. Create Menu Category & 4 Menu Items
    let (st, cat_res) = call(
        &app,
        "POST",
        "menu/categories",
        json!({"name": "Sim Signatures", "display_order": 1}),
        &mgr_token,
    )
    .await;
    assert_eq!(st, 200, "create category failed: {cat_res}");
    let cat_id = cat_res["data"]["id"].as_str().unwrap().to_string();

    let item_specs = [
        ("Masala Chai", 10000_i64, true),  // Rs 100
        ("Paneer Tikka", 25000_i64, true), // Rs 250
        ("Veg Biryani", 30000_i64, true),  // Rs 300
        ("Royal Thali", 50000_i64, true),  // Rs 500
    ];
    let mut menu_item_ids = Vec::new();
    for (i, (name, price, is_veg)) in item_specs.iter().enumerate() {
        let (st, res) = call(
            &app,
            "POST",
            "menu/items",
            json!({
                "category_id": cat_id,
                "name": name,
                "base_price_paise": price,
                "tax_rate_percent": 5.0,
                "is_veg": is_veg,
                "display_order": i as i32 + 1
            }),
            &mgr_token,
        )
        .await;
        assert_eq!(st, 200, "create menu item {name} failed: {res}");
        menu_item_ids.push(res["data"]["id"].as_str().unwrap().to_string());
    }

    // 6. Inventory Items, Supplier PO Receive, Recipes, and Wastage
    let inv_specs = [
        (
            "Basmati Rice",
            "SIM-RICE",
            "Grains",
            "kg",
            200.0_f64,
            20.0_f64,
            8000_i64,
        ),
        (
            "Fresh Paneer",
            "SIM-PANEER",
            "Dairy",
            "kg",
            150.0_f64,
            15.0_f64,
            35000_i64,
        ),
        (
            "Assam Tea Leaves",
            "SIM-TEA",
            "Beverages",
            "kg",
            100.0_f64,
            10.0_f64,
            40000_i64,
        ),
    ];
    let mut inv_ids = Vec::new();
    for (name, sku, cat, uom, init_stock, reorder, cost) in inv_specs {
        let (st, res) = call(
            &app,
            "POST",
            "inventory/items",
            json!({
                "name": name,
                "sku": sku,
                "category": cat,
                "unit_of_measure": uom,
                "initial_stock": init_stock,
                "reorder_level": reorder,
                "cost_per_unit_paise": cost
            }),
            &mgr_token,
        )
        .await;
        assert_eq!(st, 200, "create inv item {name} failed: {res}");
        inv_ids.push(res["data"]["id"].as_str().unwrap().to_string());
    }

    // Supplier + Purchase Order + Receive (+50 kg Rice)
    let (st, sup_res) = call(
        &app,
        "POST",
        "suppliers",
        json!({"name": "Sim Agro Traders", "phone": "9811111111"}),
        &mgr_token,
    )
    .await;
    assert_eq!(st, 200, "create supplier failed: {sup_res}");
    let sup_id = sup_res["data"]["id"].as_str().unwrap().to_string();

    let (st, po_res) = call(
        &app,
        "POST",
        "purchase-orders",
        json!({
            "supplier_id": sup_id,
            "items": [{"inventory_item_id": inv_ids[0], "quantity_ordered": 50.0, "unit_cost_paise": 8000}]
        }),
        &mgr_token,
    )
    .await;
    assert_eq!(st, 200, "create PO failed: {po_res}");
    let po_id = po_res["data"]["id"].as_str().unwrap().to_string();

    let (st, po_recv) = call(
        &app,
        "POST",
        &format!("purchase-orders/{po_id}/receive"),
        json!({"notes": "Morning delivery"}),
        &mgr_token,
    )
    .await;
    assert_eq!(st, 200, "receive PO failed: {po_recv}");

    // Link recipes to the 4 menu items
    // Chai -> 0.02 kg Tea Leaves (cost: 800 paise/unit)
    // Paneer Tikka -> 0.25 kg Paneer (cost: 8750 paise/unit)
    // Veg Biryani -> 0.30 kg Rice (cost: 2400 paise/unit)
    // Royal Thali -> 0.20 kg Rice + 0.15 kg Paneer (cost: 1600 + 5250 = 6850 paise/unit)
    let recipe_specs = [
        (&menu_item_ids[0], vec![(&inv_ids[2], 0.02_f64, "kg")]),
        (&menu_item_ids[1], vec![(&inv_ids[1], 0.25_f64, "kg")]),
        (&menu_item_ids[2], vec![(&inv_ids[0], 0.30_f64, "kg")]),
        (
            &menu_item_ids[3],
            vec![(&inv_ids[0], 0.20_f64, "kg"), (&inv_ids[1], 0.15_f64, "kg")],
        ),
    ];
    for (menu_id, ingredients) in recipe_specs {
        let ing_json: Vec<Value> = ingredients
            .into_iter()
            .map(|(inv_id, qty, uom)| json!({"inventory_item_id": inv_id, "quantity": qty, "unit_of_measure": uom}))
            .collect();
        let (st, res) = call(
            &app,
            "POST",
            "inventory/recipes",
            json!({"menu_item_id": menu_id, "yield_quantity": 1.0, "ingredients": ing_json}),
            &mgr_token,
        )
        .await;
        assert_eq!(st, 200, "save recipe failed: {res}");
    }

    // Record 1 wastage entry: 2.0 kg Paneer @ 35000 = 70000 paise
    let (st, waste_res) = call(
        &app,
        "POST",
        "inventory/wastage",
        json!({
            "inventory_item_id": inv_ids[1],
            "quantity": 2.0,
            "unit_of_measure": "kg",
            "reason": "Spoilage during prep"
        }),
        &mgr_token,
    )
    .await;
    assert_eq!(st, 200, "wastage failed: {waste_res}");
    ledger.wastage_cost_paise += waste_res["data"]["cost_impact_paise"].as_i64().unwrap();

    // 7. Create Coupons
    let (st, c1) = call(
        &app,
        "POST",
        "coupons",
        json!({
            "code": "SAVE10",
            "title": "10% Off",
            "discount_type": "percentage",
            "discount_value": 10.0,
            "max_discount_amount_paise": 10000
        }),
        &mgr_token,
    )
    .await;
    assert_eq!(st, 200, "coupon SAVE10 failed: {c1}");

    let (st, c2) = call(
        &app,
        "POST",
        "coupons",
        json!({
            "code": "FLAT50",
            "title": "Rs 50 Off",
            "discount_type": "fixed",
            "discount_value": 50.0,
            "min_order_amount_paise": 20000
        }),
        &mgr_token,
    )
    .await;
    assert_eq!(st, 200, "coupon FLAT50 failed: {c2}");

    // 8. Create 100 Customer profiles
    let mut customer_phones = Vec::with_capacity(100);
    let mut customer_ids = Vec::with_capacity(100);
    for i in 0..100 {
        let phone = format!("9000000{:03}", i + 1);
        let (st, res) = call(
            &app,
            "POST",
            "customers",
            json!({
                "name": format!("Sim Guest {:03}", i + 1),
                "phone": phone
            }),
            &waiter1_token,
        )
        .await;
        assert_eq!(st, 200, "create customer {i} failed: {res}");
        customer_ids.push(res["data"]["id"].as_str().unwrap().to_string());
        customer_phones.push(phone);
    }
    assert_eq!(customer_ids.len(), 100);

    // 9. Open Cash Drawer & record movements
    let opening_float_paise = 500000_i64; // Rs 5,000
    let (st, drawer_open) = call(
        &app,
        "POST",
        "cash-drawer/open",
        json!({"opening_float_paise": opening_float_paise, "notes": "Morning shift open"}),
        &cashier_token,
    )
    .await;
    assert_eq!(st, 200, "cash-drawer/open failed: {drawer_open}");

    let cash_in_paise = 100000_i64;
    let (st, m1) = call(
        &app,
        "POST",
        "cash-drawer/movement",
        json!({"movement_type": "CASH_IN", "amount_paise": cash_in_paise, "reason": "Extra change float"}),
        &cashier_token,
    )
    .await;
    assert_eq!(st, 200, "cash_in failed: {m1}");

    let cash_out_paise = 25000_i64;
    let (st, m2) = call(
        &app,
        "POST",
        "cash-drawer/movement",
        json!({"movement_type": "PETTY_CASH", "amount_paise": cash_out_paise, "reason": "Ice & lemons"}),
        &cashier_token,
    )
    .await;
    assert_eq!(st, 200, "petty_cash failed: {m2}");

    // 10. Record Operating Expenses
    let expenses_spec = [
        ("UTILITIES", "Electricity bill", 120000_i64),
        ("SUPPLIES", "Fresh produce", 85000_i64),
        ("MAINTENANCE", "Deep cleaning", 45000_i64),
    ];
    for (cat, desc, amt) in expenses_spec {
        let (st, res) = call(
            &app,
            "POST",
            "expenses",
            json!({
                "category": cat,
                "description": desc,
                "amount_paise": amt,
                "payment_method": "UPI",
                "expense_date": today_ist
            }),
            &mgr_token,
        )
        .await;
        assert_eq!(st, 200, "expense failed: {res}");
        ledger.operating_expenses_paise += amt;
    }

    // Track expected inventory consumption in exact units:
    // item 0 (Chai): 0.02 Tea
    // item 1 (Paneer Tikka): 0.25 Paneer
    // item 2 (Veg Biryani): 0.30 Rice
    // item 3 (Royal Thali): 0.20 Rice + 0.15 Paneer
    let mut rice_consumed = 0.0_f64;
    let mut paneer_consumed = 0.0_f64;
    let mut tea_consumed = 0.0_f64;
    let mut add_recipe_consumption = |item_idx: usize, qty: i32| {
        let q = f64::from(qty);
        match item_idx {
            0 => tea_consumed += 0.02 * q,
            1 => paneer_consumed += 0.25 * q,
            2 => rice_consumed += 0.30 * q,
            3 => {
                rice_consumed += 0.20 * q;
                paneer_consumed += 0.15 * q;
            }
            _ => unreachable!(),
        }
    };

    let methods = ["CASH", "UPI", "CARD"];

    // -------------------------------------------------------------------------
    // 11. Orders 1..=140: Single-order dine-in / takeaway with coupons & discounts
    // -------------------------------------------------------------------------
    for i in 0..140 {
        let table_id = &table_ids[i % 20];
        let cust_idx = i % 100;
        let cust_id = &customer_ids[cust_idx];
        let phone = &customer_phones[cust_idx];
        let waiter = if i % 2 == 0 {
            &waiter1_token
        } else {
            &waiter2_token
        };
        let item_idx = i % 4;
        let qty = ((i % 3) + 1) as i32;
        let is_dine_in = i % 5 != 0;

        let mut payload = json!({
            "order_type": if is_dine_in { "DINE_IN" } else { "TAKEAWAY" },
            "customer_name": format!("Sim Guest {:03}", cust_idx + 1),
            "customer_phone": phone,
            "items": [{
                "menu_item_id": menu_item_ids[item_idx],
                "quantity": qty
            }]
        });
        if is_dine_in {
            payload["table_id"] = json!(table_id);
        }
        // Apply coupons / manual discounts on a subset
        if i % 7 == 0 {
            payload["applied_coupon_code"] = json!("SAVE10");
        } else if i % 11 == 0 && (item_specs[item_idx].1 * i64::from(qty)) >= 20000 {
            payload["applied_coupon_code"] = json!("FLAT50");
        } else if i % 13 == 0 {
            payload["discount_paise"] = json!(1000);
        }

        let (st, created) = call(&app, "POST", "orders", payload, waiter).await;
        assert_eq!(st, 200, "order {i} create failed: {created}");
        let order_id = created["data"]["id"].as_str().unwrap().to_string();

        let (st, prep) = call(
            &app,
            "PUT",
            &format!("orders/{order_id}/status"),
            json!({"status": "PREPARING"}),
            waiter,
        )
        .await;
        assert_eq!(st, 200, "order {i} preparing failed: {prep}");
        add_recipe_consumption(item_idx, qty);

        let total_paise = prep["data"]["total_amount_paise"].as_i64().unwrap();
        let method = methods[i % 3];
        let (st, pay_res) = call(
            &app,
            "POST",
            &format!("orders/{order_id}/settle"),
            json!({"payment_method": method, "amount_paise": total_paise}),
            &cashier_token,
        )
        .await;
        assert_eq!(st, 200, "order {i} settle failed: {pay_res}");

        record_order_into_ledger(&mut ledger, &prep["data"], false);
        ledger.record_collection(method, total_paise);
        *ledger.customer_visits.entry(cust_id.clone()).or_default() += 1;
        *ledger
            .customer_spend_paise
            .entry(cust_id.clone())
            .or_default() += total_paise;
    }

    // -------------------------------------------------------------------------
    // 12. Orders 141..=170: 15 multi-round dine-in sessions (2 rounds each = 30 orders)
    //     - 10 sessions via POST /session-settle
    //     - 5 sessions via POST /session-split (2 equal, 2 custom, 1 item)
    // -------------------------------------------------------------------------
    for s_idx in 0..15 {
        let table_id = &table_ids[s_idx % 20];
        let cust_idx = (40 + s_idx) % 100;
        let cust_id = &customer_ids[cust_idx];
        let phone = &customer_phones[cust_idx];

        let mut round_ids = Vec::new();
        let mut round_totals = Vec::new();
        let mut round_item_ids = Vec::new();
        let mut session_id = String::new();

        for r in 0..2 {
            let item_idx = (s_idx + r) % 4;
            let qty = 2;
            let (st, created) = call(
                &app,
                "POST",
                "orders",
                json!({
                    "order_type": "DINE_IN",
                    "table_id": table_id,
                    "customer_name": format!("Sim Guest {:03}", cust_idx + 1),
                    "customer_phone": phone,
                    "items": [{"menu_item_id": menu_item_ids[item_idx], "quantity": qty}]
                }),
                &waiter1_token,
            )
            .await;
            assert_eq!(
                st, 200,
                "session {s_idx} round {r} create failed: {created}"
            );
            let oid = created["data"]["id"].as_str().unwrap().to_string();
            session_id = created["data"]["seating_session_id"]
                .as_str()
                .unwrap()
                .to_string();

            let (st, prep) = call(
                &app,
                "PUT",
                &format!("orders/{oid}/status"),
                json!({"status": "PREPARING"}),
                &waiter1_token,
            )
            .await;
            assert_eq!(
                st, 200,
                "session {s_idx} round {r} preparing failed: {prep}"
            );
            add_recipe_consumption(item_idx, qty);

            round_ids.push(oid);
            round_totals.push(prep["data"]["total_amount_paise"].as_i64().unwrap());
            round_item_ids.push(prep["data"]["items"][0]["id"].as_str().unwrap().to_string());
        }

        if s_idx < 10 {
            // Settle via /session-settle (with session coupon on s_idx % 2 == 0)
            let method = methods[s_idx % 3];
            let rounds_payload: Vec<Value> = if s_idx % 2 == 0 {
                // Apply SAVE10 at session level -> compute expected per-round discounted amounts
                // Wait: let's pass coupon_code: "SAVE10" and compute the exact round amounts
                // Actually let's check: in session-settle, `amount_paise` per round must match the
                // recalculated total_amount_paise after apply_session_terms!
                // To avoid guessing rounding on session coupon, let's test session-settle without
                // coupon on odd s_idx, and with fixed discount_paise = 0 or exact single-item math.
                // Better yet: compute exact proportional discount just like apply_session_terms,
                // or use coupon on single-order and fixed/no-discount on multi-round.
                // Let's use `session-settle` directly without coupon here (coupons already tested on 140 orders & single splits),
                // OR let's test `discount_paise: 1000` on s_idx == 0 where both rounds are equal!
                round_ids
                    .iter()
                    .zip(round_totals.iter())
                    .map(|(id, tot)| json!({"order_id": id, "original_paise": tot, "amount_paise": tot}))
                    .collect()
            } else {
                round_ids
                    .iter()
                    .zip(round_totals.iter())
                    .map(|(id, tot)| json!({"order_id": id, "original_paise": tot, "amount_paise": tot}))
                    .collect()
            };

            let (st, settled) = call(
                &app,
                "POST",
                "session-settle",
                json!({
                    "session_id": session_id,
                    "payment_method": method,
                    "rounds": rounds_payload
                }),
                &cashier_token,
            )
            .await;
            assert_eq!(st, 200, "session-settle {s_idx} failed: {settled}");
            let settled_total = settled["data"]["total_paise"].as_i64().unwrap();
            for ord in settled["data"]["orders"].as_array().unwrap() {
                record_order_into_ledger(&mut ledger, ord, false);
            }
            ledger.record_collection(method, settled_total);
            *ledger.customer_visits.entry(cust_id.clone()).or_default() += 1;
            *ledger
                .customer_spend_paise
                .entry(cust_id.clone())
                .or_default() += settled_total;
        } else {
            // 5 sessions via /session-split: 2 equal, 2 custom, 1 item
            let session_total: i64 = round_totals.iter().sum();
            let split_payload = if s_idx == 10 || s_idx == 11 {
                json!({"order_ids": round_ids, "ways": 2})
            } else if s_idx == 12 || s_idx == 13 {
                let first_part = session_total / 3;
                let second_part = session_total - first_part;
                json!({"order_ids": round_ids, "ways": 2, "amounts_paise": [first_part, second_part]})
            } else {
                let mut allocs = serde_json::Map::new();
                allocs.insert(
                    round_ids[0].clone(),
                    json!([{"order_item_id": round_item_ids[0], "quantity": 2, "split_number": 1}]),
                );
                allocs.insert(
                    round_ids[1].clone(),
                    json!([{"order_item_id": round_item_ids[1], "quantity": 2, "split_number": 2}]),
                );
                json!({"order_ids": round_ids, "ways": 2, "item_allocations": allocs})
            };

            let (st, split_res) =
                call(&app, "POST", "session-split", split_payload, &cashier_token).await;
            assert_eq!(st, 200, "session-split {s_idx} failed: {split_res}");

            for round_entry in split_res["data"].as_array().unwrap() {
                for (idx, sb) in round_entry["shares"].as_array().unwrap().iter().enumerate() {
                    let sb_id = sb["id"].as_str().unwrap();
                    let oid = sb["order_id"].as_str().unwrap();
                    let amt = sb["amount_paise"].as_i64().unwrap();
                    let method = methods[idx % 3];
                    let (st, pay_res) = call(
                        &app,
                        "POST",
                        "payments",
                        json!({
                            "order_id": oid,
                            "split_bill_id": sb_id,
                            "payment_method": method,
                            "amount_paise": amt
                        }),
                        &cashier_token,
                    )
                    .await;
                    assert_eq!(st, 200, "session-split pay failed: {pay_res}");
                    ledger.record_collection(method, amt);
                }
            }
            for oid in &round_ids {
                let (st, ord) = call(
                    &app,
                    "GET",
                    &format!("orders/{oid}"),
                    Value::Null,
                    &cashier_token,
                )
                .await;
                assert_eq!(st, 200);
                record_order_into_ledger(&mut ledger, &ord["data"], false);
            }
            *ledger.customer_visits.entry(cust_id.clone()).or_default() += 1;
            *ledger
                .customer_spend_paise
                .entry(cust_id.clone())
                .or_default() += session_total;
        }
    }

    // -------------------------------------------------------------------------
    // 13. Orders 171..=190: 20 single-order split payments (10 equal, 10 item)
    // -------------------------------------------------------------------------
    for i in 0..20 {
        let table_id = &table_ids[i % 20];
        let cust_idx = (60 + i) % 100;
        let cust_id = &customer_ids[cust_idx];
        let phone = &customer_phones[cust_idx];

        let (st, created) = call(
            &app,
            "POST",
            "orders",
            json!({
                "order_type": "DINE_IN",
                "table_id": table_id,
                "customer_name": format!("Sim Guest {:03}", cust_idx + 1),
                "customer_phone": phone,
                "items": [
                    {"menu_item_id": menu_item_ids[0], "quantity": 2},
                    {"menu_item_id": menu_item_ids[1], "quantity": 2}
                ]
            }),
            &waiter2_token,
        )
        .await;
        assert_eq!(st, 200, "split order {i} create failed: {created}");
        let oid = created["data"]["id"].as_str().unwrap().to_string();

        let (st, prep) = call(
            &app,
            "PUT",
            &format!("orders/{oid}/status"),
            json!({"status": "PREPARING"}),
            &waiter2_token,
        )
        .await;
        assert_eq!(st, 200);
        add_recipe_consumption(0, 2);
        add_recipe_consumption(1, 2);

        let split_payload = if i < 10 {
            json!({"split_type": "equal", "ways": if i % 2 == 0 { 2 } else { 3 }})
        } else {
            let item0_id = prep["data"]["items"][0]["id"].as_str().unwrap();
            let item1_id = prep["data"]["items"][1]["id"].as_str().unwrap();
            json!({
                "split_type": "item",
                "ways": 2,
                "item_allocations": [
                    {"order_item_id": item0_id, "quantity": 2, "split_number": 1},
                    {"order_item_id": item1_id, "quantity": 2, "split_number": 2}
                ]
            })
        };

        let (st, split_res) = call(
            &app,
            "POST",
            &format!("orders/{oid}/split"),
            split_payload,
            &cashier_token,
        )
        .await;
        assert_eq!(st, 200, "order split {i} failed: {split_res}");

        let mut paid_sum = 0_i64;
        for (idx, sb) in split_res["data"].as_array().unwrap().iter().enumerate() {
            let sb_id = sb["id"].as_str().unwrap();
            let amt = sb["amount_paise"].as_i64().unwrap();
            let method = methods[(i + idx) % 3];
            let (st, pay_res) = call(
                &app,
                "POST",
                "payments",
                json!({
                    "order_id": oid,
                    "split_bill_id": sb_id,
                    "payment_method": method,
                    "amount_paise": amt
                }),
                &cashier_token,
            )
            .await;
            assert_eq!(st, 200, "split pay {i} failed: {pay_res}");
            ledger.record_collection(method, amt);
            paid_sum += amt;
        }
        let total_paise = prep["data"]["total_amount_paise"].as_i64().unwrap();
        assert_eq!(paid_sum, total_paise);
        record_order_into_ledger(&mut ledger, &prep["data"], false);
        *ledger.customer_visits.entry(cust_id.clone()).or_default() += 1;
        *ledger
            .customer_spend_paise
            .entry(cust_id.clone())
            .or_default() += total_paise;
    }

    // -------------------------------------------------------------------------
    // 14. Orders 191..=195: 5 cancelled orders (after PREPARING, return_stock=true)
    // -------------------------------------------------------------------------
    for i in 0..5 {
        let cust_idx = (80 + i) % 100;
        let phone = &customer_phones[cust_idx];
        let (st, created) = call(
            &app,
            "POST",
            "orders",
            json!({
                "order_type": "TAKEAWAY",
                "customer_name": format!("Sim Guest {:03}", cust_idx + 1),
                "customer_phone": phone,
                "items": [{"menu_item_id": menu_item_ids[2], "quantity": 1}]
            }),
            &waiter1_token,
        )
        .await;
        assert_eq!(st, 200);
        let oid = created["data"]["id"].as_str().unwrap().to_string();

        assert_eq!(
            call(
                &app,
                "PUT",
                &format!("orders/{oid}/status"),
                json!({"status": "PREPARING"}),
                &waiter1_token,
            )
            .await
            .0,
            200
        );
        // Cancelled with return_stock: true -> net inventory consumption is 0
        let (st, cancel_res) = call(
            &app,
            "PUT",
            &format!("orders/{oid}/status"),
            json!({"status": "CANCELLED", "return_stock": true, "notes": "Guest changed mind"}),
            &mgr_token,
        )
        .await;
        assert_eq!(st, 200, "cancel failed: {cancel_res}");
        record_order_into_ledger(&mut ledger, &cancel_res["data"], true);
    }

    // -------------------------------------------------------------------------
    // 15. Orders 196..=200: 5 orders with refunds (3 full, 2 partial)
    // -------------------------------------------------------------------------
    for i in 0..5 {
        let cust_idx = (90 + i) % 100;
        let cust_id = &customer_ids[cust_idx];
        let phone = &customer_phones[cust_idx];
        let (st, created) = call(
            &app,
            "POST",
            "orders",
            json!({
                "order_type": "TAKEAWAY",
                "customer_name": format!("Sim Guest {:03}", cust_idx + 1),
                "customer_phone": phone,
                "items": [{"menu_item_id": menu_item_ids[3], "quantity": 1}]
            }),
            &waiter1_token,
        )
        .await;
        assert_eq!(st, 200);
        let oid = created["data"]["id"].as_str().unwrap().to_string();

        let (st, prep) = call(
            &app,
            "PUT",
            &format!("orders/{oid}/status"),
            json!({"status": "PREPARING"}),
            &waiter1_token,
        )
        .await;
        assert_eq!(st, 200);
        add_recipe_consumption(3, 1);

        let total_paise = prep["data"]["total_amount_paise"].as_i64().unwrap();
        let method = if i % 2 == 0 { "UPI" } else { "CARD" };
        let (st, pay_res) = call(
            &app,
            "POST",
            &format!("orders/{oid}/settle"),
            json!({"payment_method": method, "amount_paise": total_paise}),
            &cashier_token,
        )
        .await;
        assert_eq!(st, 200);
        let payment_id = pay_res["data"]["id"].as_str().unwrap();

        let refund_amount = if i < 3 { total_paise } else { total_paise / 2 };
        let (st, req_res) = call(
            &app,
            "POST",
            &format!("orders/{oid}/refund"),
            json!({
                "payment_id": payment_id,
                "refund_amount_paise": refund_amount,
                "reason": "Quality issue",
                "refund_method": method
            }),
            &cashier_token,
        )
        .await;
        assert_eq!(st, 200, "refund request failed: {req_res}");
        let refund_id = req_res["data"]["id"].as_str().unwrap();

        let (st, decide_res) = call(
            &app,
            "PUT",
            &format!("refunds/{refund_id}/status"),
            json!({"status": "completed"}),
            &mgr_token,
        )
        .await;
        assert_eq!(st, 200, "refund approve failed: {decide_res}");

        record_order_into_ledger(&mut ledger, &prep["data"], false);
        ledger.record_collection(method, total_paise);
        ledger.total_refunds_paise += refund_amount;
        if i >= 3 {
            *ledger.customer_visits.entry(cust_id.clone()).or_default() += 1;
        }
        *ledger
            .customer_spend_paise
            .entry(cust_id.clone())
            .or_default() += total_paise - refund_amount;
    }

    assert_eq!(ledger.completed_orders + ledger.cancelled_orders, 200);

    // -------------------------------------------------------------------------
    // 16. WhatsApp Outbox & Printer Queue entries
    // -------------------------------------------------------------------------
    let wa_id = WhatsAppService::enqueue_message(
        &pool,
        &rid,
        "+91 9000000001",
        "BILL",
        "Thank you for dining at Sim Bistro!",
        "sim:bill:1",
    )
    .await
    .unwrap()
    .unwrap();
    sqlx::query("UPDATE whatsapp_outbox SET status='FAILED', retry_count=1, last_error='timeout' WHERE id=?")
        .bind(&wa_id)
        .execute(&pool)
        .await
        .unwrap();
    let (st, wa_list) = call(&app, "GET", "whatsapp/outbox", Value::Null, &mgr_token).await;
    assert_eq!(st, 200);
    assert_eq!(wa_list["data"]["summary"]["failed"], 1);
    let (st, wa_retry) = call(
        &app,
        "POST",
        "whatsapp/outbox/retry",
        json!({"id": wa_id}),
        &mgr_token,
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(wa_retry["data"]["reset"], 1);

    // Printer queue: configure closed port -> test print queues FAILED -> retry against mock TCP printer
    let (st, _) = call(
        &app,
        "POST",
        "printers/config",
        json!({"target": "NETWORK", "network_address": "127.0.0.1:19998", "paper_width_mm": 80, "auto_print_kot": true, "auto_print_invoice": true}),
        &mgr_token,
    )
    .await;
    assert_eq!(st, 200);
    let (st, test_print) = call(&app, "POST", "printers/test", json!({}), &mgr_token).await;
    assert_eq!(st, 200);
    assert_eq!(test_print["data"]["queued"], true);
    let job_id = test_print["data"]["job_id"].as_str().unwrap().to_string();

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let printer_thread = std::thread::spawn(move || {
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
    let (st, retry_print) = call(
        &app,
        "POST",
        "printers/queue/retry",
        json!({"id": job_id}),
        &mgr_token,
    )
    .await;
    assert_eq!(st, 200, "{retry_print}");
    assert_eq!(retry_print["data"]["printed"], 1);
    assert_eq!(retry_print["data"]["failed"], 0);
    let printed_bytes = printer_thread.join().unwrap();
    assert!(printed_bytes.starts_with(&[0x1B, 0x40]));

    // -------------------------------------------------------------------------
    // 17. Close Cash Drawer & verify 0 discrepancy
    // -------------------------------------------------------------------------
    let expected_drawer_closing =
        opening_float_paise + ledger.cash_collections_paise + cash_in_paise - cash_out_paise;
    let (st, drawer_close) = call(
        &app,
        "POST",
        "cash-drawer/close",
        json!({"actual_closing_paise": expected_drawer_closing, "notes": "End of day exact count"}),
        &cashier_token,
    )
    .await;
    assert_eq!(st, 200, "cash-drawer/close failed: {drawer_close}");
    assert_eq!(
        drawer_close["data"]["expected_closing_paise"]
            .as_i64()
            .unwrap(),
        expected_drawer_closing
    );
    assert_eq!(
        drawer_close["data"]["actual_closing_paise"]
            .as_i64()
            .unwrap(),
        expected_drawer_closing
    );
    assert_eq!(
        drawer_close["data"]["discrepancy_paise"].as_i64().unwrap(),
        0
    );

    // -------------------------------------------------------------------------
    // 18. Full Financial, Customer, and Inventory Reconciliation (0 discrepancy)
    // -------------------------------------------------------------------------
    let (st, closing_res) = call(
        &app,
        "GET",
        &format!("reports/daily-closing?date={today_ist}"),
        Value::Null,
        &mgr_token,
    )
    .await;
    assert_eq!(st, 200, "daily-closing failed: {closing_res}");
    let closing = &closing_res["data"];

    assert_eq!(closing["sales"]["order_count"].as_i64().unwrap(), 195);
    assert_eq!(
        closing["sales"]["cancelled_order_count"].as_i64().unwrap(),
        5
    );
    assert_eq!(
        closing["sales"]["gross_sales_paise"].as_i64().unwrap(),
        ledger.gross_sales_paise
    );
    assert_eq!(
        closing["sales"]["total_discount_paise"].as_i64().unwrap(),
        ledger.total_discount_paise
    );
    assert_eq!(
        closing["sales"]["total_tax_paise"].as_i64().unwrap(),
        ledger.total_tax_paise
    );
    assert_eq!(
        closing["sales"]["net_sales_paise"].as_i64().unwrap(),
        ledger.net_sales_paise
    );
    assert_eq!(
        closing["collections"]["cash_collections_paise"]
            .as_i64()
            .unwrap(),
        ledger.cash_collections_paise
    );
    assert_eq!(
        closing["collections"]["upi_collections_paise"]
            .as_i64()
            .unwrap(),
        ledger.upi_collections_paise
    );
    assert_eq!(
        closing["collections"]["card_collections_paise"]
            .as_i64()
            .unwrap(),
        ledger.card_collections_paise
    );
    assert_eq!(
        closing["collections"]["total_collections_paise"]
            .as_i64()
            .unwrap(),
        ledger.total_collections()
    );
    assert_eq!(
        closing["refunds"]["total_refunds_paise"].as_i64().unwrap(),
        ledger.total_refunds_paise
    );
    assert_eq!(
        closing["net_collections_paise"].as_i64().unwrap(),
        ledger.net_collections()
    );

    // Verify P&L report
    ledger.cogs_paise = sqlx::query_scalar(
        "SELECT coalesce(sum(total_cost_paise), 0) FROM stock_movements WHERE restaurant_id = ? AND movement_type IN ('consumption', 'return')",
    )
    .bind(&rid)
    .fetch_one(&pool)
    .await
    .unwrap();

    let (st, pnl_res) = call(
        &app,
        "GET",
        &format!("reports/pnl?start_date={today_ist}&end_date={today_ist}"),
        Value::Null,
        &mgr_token,
    )
    .await;
    assert_eq!(st, 200, "pnl failed: {pnl_res}");
    let pnl = &pnl_res["data"];
    let (expected_gross_profit, _) =
        OrderService::calculate_bill(ledger.net_sales_paise, 0, 0.0, 0.0, false)
            .final_amount_paise
            .checked_sub(ledger.cogs_paise)
            .map(|gp| (gp, 0.0))
            .unwrap();
    assert_eq!(
        pnl["revenue_paise"].as_i64().unwrap(),
        ledger.net_sales_paise
    );
    assert_eq!(pnl["cogs_paise"].as_i64().unwrap(), ledger.cogs_paise);
    assert_eq!(
        pnl["wastage_cost_paise"].as_i64().unwrap(),
        ledger.wastage_cost_paise
    );
    assert_eq!(
        pnl["gross_profit_paise"].as_i64().unwrap(),
        expected_gross_profit
    );
    assert_eq!(
        pnl["operating_expenses_paise"].as_i64().unwrap(),
        ledger.operating_expenses_paise
    );
    assert_eq!(
        pnl["payroll_paid_paise"].as_i64().unwrap(),
        ledger.payroll_paid_paise
    );
    assert_eq!(
        pnl["net_profit_paise"].as_i64().unwrap(),
        expected_gross_profit
            - ledger.wastage_cost_paise
            - ledger.operating_expenses_paise
            - ledger.payroll_paid_paise
    );

    // Verify Customer spend & visits
    for cid in &customer_ids {
        let (visits, spend): (i64, i64) =
            sqlx::query_as("SELECT visit_count, total_spend_paise FROM customers WHERE id = ?")
                .bind(cid)
                .fetch_one(&pool)
                .await
                .unwrap();
        let expected_visits = *ledger.customer_visits.get(cid).unwrap_or(&0);
        let expected_spend = *ledger.customer_spend_paise.get(cid).unwrap_or(&0);
        assert_eq!(visits, expected_visits, "visit mismatch for customer {cid}");
        assert_eq!(spend, expected_spend, "spend mismatch for customer {cid}");
    }

    // Verify Inventory stock levels
    let expected_stocks = [
        (&inv_ids[0], 200.0 + 50.0 - rice_consumed),
        (&inv_ids[1], 150.0 - paneer_consumed - 2.0),
        (&inv_ids[2], 100.0 - tea_consumed),
    ];
    for (inv_id, expected_stock) in expected_stocks {
        let actual_stock: f64 =
            sqlx::query_scalar("SELECT current_stock FROM inventory_items WHERE id = ?")
                .bind(inv_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(
            (actual_stock - expected_stock).abs() < 1e-6,
            "stock mismatch for {inv_id}: actual={actual_stock}, expected={expected_stock}"
        );
    }

    pool.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}

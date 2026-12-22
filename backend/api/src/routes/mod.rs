pub mod auth_routes;
pub mod billing_routes;
pub mod coupon_routes;
pub mod customer_routes;
pub mod feedback_routes;
pub mod health;
pub mod inventory_routes;
pub mod menu_routes;
pub mod order_routes;
pub mod public_routes;
pub mod reports_routes;
pub mod restaurant_routes;
pub mod table_routes;
pub mod ws_routes;

use axum::{
    routing::{delete, get, post, put},
    Router,
};
use tower_http::cors::{Any, CorsLayer};

use crate::config::AppState;

pub fn create_router(state: AppState) -> Router {
    // Configure CORS with allowed origins
    let cors = CorsLayer::new()
        .allow_origin(
            state
                .config
                .allowed_origins
                .iter()
                .filter_map(|origin| origin.parse::<axum::http::HeaderValue>().ok())
                .collect::<Vec<_>>(),
        )
        .allow_methods(Any)
        .allow_headers(Any);

    let api_v1 = Router::new()
        // Auth
        .route("/auth/me", get(auth_routes::get_me))
        .route("/auth/login", post(auth_routes::login))
        .route(
            "/auth/verify-admin-password",
            post(auth_routes::verify_admin_password),
        )
        .route(
            "/auth/forgot-password/request",
            post(auth_routes::forgot_password_request),
        )
        .route(
            "/auth/forgot-password/verify",
            post(auth_routes::forgot_password_verify),
        )
        .route(
            "/auth/forgot-password/reset",
            post(auth_routes::forgot_password_reset),
        )
        // Restaurant & staff
        .route(
            "/restaurants",
            get(restaurant_routes::get_current_restaurant)
                .put(restaurant_routes::update_current_restaurant),
        )
        .route(
            "/restaurants/settings",
            put(restaurant_routes::update_current_restaurant),
        )
        .route(
            "/restaurants/heartbeat",
            post(restaurant_routes::restaurant_heartbeat),
        )
        .route(
            "/restaurants/staff",
            get(restaurant_routes::list_staff_members).post(restaurant_routes::create_staff_member),
        )
        .route(
            "/restaurants/staff/attendance",
            get(restaurant_routes::list_staff_attendance)
                .post(restaurant_routes::mark_staff_attendance),
        )
        .route(
            "/restaurants/staff/performance",
            get(restaurant_routes::get_staff_performance),
        )
        .route(
            "/restaurants/staff/:id",
            put(restaurant_routes::update_staff_member)
                .delete(restaurant_routes::delete_staff_member),
        )
        // Tables
        .route(
            "/tables",
            get(table_routes::list_tables).post(table_routes::create_table),
        )
        .route("/tables/:id", delete(table_routes::delete_table))
        .route("/tables/:id/status", put(table_routes::update_table_status))
        .route("/tables/:id/assign", put(table_routes::assign_table_staff))
        .route("/tables/transfer", post(table_routes::transfer_table))
        // Menu
        .route(
            "/menu/categories",
            get(menu_routes::list_categories).post(menu_routes::create_category),
        )
        .route(
            "/menu/categories/:id",
            put(menu_routes::update_category).delete(menu_routes::delete_category),
        )
        .route(
            "/menu/items",
            get(menu_routes::list_items).post(menu_routes::create_item),
        )
        .route(
            "/menu/items/:id",
            put(menu_routes::update_item).delete(menu_routes::delete_item),
        )
        .route(
            "/menu/items/:id/availability",
            put(menu_routes::update_availability),
        )
        // Orders
        .route(
            "/orders",
            get(order_routes::list_orders).post(order_routes::create_order),
        )
        .route("/orders/:id", get(order_routes::get_order))
        .route("/orders/:id/items", put(order_routes::update_order_items))
        .route("/orders/:id/status", put(order_routes::update_order_status))
        .route("/orders/:id/server", put(order_routes::assign_order_server))
        // Billing & payments
        .route("/payments", post(billing_routes::record_payment))
        .route("/orders/:id/settle", post(billing_routes::settle_order))
        .route(
            "/orders/:id/split",
            post(billing_routes::split_order).get(billing_routes::get_order_split_bills),
        )
        .route("/split-bills", get(billing_routes::list_split_bills))
        .route("/orders/:id/refund", post(billing_routes::create_refund))
        .route("/refunds", get(billing_routes::list_refunds))
        .route(
            "/refunds/:id/status",
            put(billing_routes::update_refund_status),
        )
        .route("/orders/:id/receipt", get(billing_routes::get_receipt))
        // Inventory
        .route(
            "/inventory/items",
            get(inventory_routes::list_items).post(inventory_routes::create_item),
        )
        .route("/inventory/items/:id", put(inventory_routes::update_item))
        .route("/inventory/wastage", post(inventory_routes::record_wastage))
        .route(
            "/inventory/movements",
            get(inventory_routes::list_movements),
        )
        // Coupons
        .route(
            "/coupons",
            get(coupon_routes::list_coupons).post(coupon_routes::create_coupon),
        )
        .route(
            "/coupons/:id",
            put(coupon_routes::update_coupon)
                .patch(coupon_routes::update_coupon)
                .delete(coupon_routes::delete_coupon),
        )
        .route(
            "/coupons/:id/status",
            put(coupon_routes::update_coupon_status),
        )
        .route("/coupons/validate", post(coupon_routes::validate_coupon))
        .route("/coupons/redeem", post(coupon_routes::redeem_coupon))
        // Customers & Reservations
        .route(
            "/customers",
            get(customer_routes::list_customers).post(customer_routes::create_customer),
        )
        .route("/customers/:id/points", post(customer_routes::award_points))
        .route(
            "/reservations",
            get(customer_routes::list_reservations).post(customer_routes::create_reservation),
        )
        .route(
            "/reservations/:id/status",
            put(customer_routes::update_reservation_status),
        )
        // Feedback
        .route(
            "/feedback",
            get(feedback_routes::list_feedback).post(feedback_routes::create_feedback),
        )
        .route("/feedback/:id/reply", put(feedback_routes::reply_feedback))
        .route(
            "/feedback/:id/visibility",
            put(feedback_routes::toggle_feedback_visibility),
        )
        // Reports & Dashboard
        .route("/reports/period", get(reports_routes::get_period_report))
        .route(
            "/dashboard/summary",
            get(reports_routes::get_dashboard_summary),
        )
        .route("/sync/status", get(health::sync_status))
        // System utilities
        .route("/system/open-external", post(system_open_external))
        // Hardware / Thermal Printer
        .route("/printer/list", get(crate::printer::list_printers_route))
        .route("/printer/print", post(crate::printer::print_escpos_route));

    let public = Router::new()
        // Health check routes
        .route("/health", get(health::health_check))
        .route("/health/live", get(health::liveness))
        .route("/health/ready", get(health::readiness))
        .route("/api/v1/health", get(health::health_check))
        .route("/api/v1/health/live", get(health::liveness))
        .route("/api/v1/health/ready", get(health::readiness))
        .route(
            "/health/restaurant/:id",
            get(health::check_restaurant_availability),
        )
        // Public unauthenticated routes
        .route(
            "/public/tables/:token",
            get(public_routes::get_public_table),
        )
        .route(
            "/public/receipts/:key",
            get(public_routes::guest_order_status),
        )
        .route("/public/menu", get(public_routes::get_public_menu))
        .route(
            "/public/restaurant-status",
            get(public_routes::get_public_restaurant_status),
        )
        .route(
            "/public/restaurant-status/stream",
            get(public_routes::stream_public_restaurant_status),
        )
        .route(
            "/public/orders",
            post(public_routes::create_public_order).get(public_routes::get_customer_orders),
        )
        .route("/public/coupons", get(public_routes::get_public_coupons))
        .route(
            "/public/reservations",
            post(public_routes::create_public_reservation),
        )
        .route(
            "/public/feedback",
            get(public_routes::get_public_feedback).post(public_routes::create_public_feedback),
        )
        .route(
            "/public/restaurant-info",
            get(public_routes::get_public_restaurant_info),
        )
        .route(
            "/public/customer/points-reward",
            post(public_routes::claim_points),
        )
        .route("/public/tables", get(public_routes::list_public_tables))
        .route(
            "/public/loyalty-config",
            get(public_routes::get_public_loyalty_config),
        )
        .route(
            "/public/customer/name",
            get(public_routes::get_public_customer_name),
        )
        .route(
            "/public/customer/summary",
            get(public_routes::get_public_customer_summary),
        )
        .route(
            "/public/customer/loyalty",
            get(public_routes::get_public_customer_loyalty),
        )
        .route(
            "/public/customer-lookup",
            get(public_routes::get_public_customer_loyalty),
        )
        .route(
            "/public/customer/profile",
            post(public_routes::update_public_customer_profile),
        );
    let public = if state.config.is_offline_first {
        public
            .route("/ws/orders", get(ws_routes::ws_handler))
            .route("/events", get(crate::ws::sse_handler))
            .route("/sse", get(crate::ws::sse_handler))
            .route("/api/v1/events", get(crate::ws::sse_handler))
            .nest("/api/v1", api_v1)
    } else {
        public
    };
    public
        .route(
            "/api/v1/health/restaurant/:id",
            get(health::check_restaurant_availability),
        )
        .layer(cors)
        .with_state(state)
}

#[derive(serde::Deserialize)]
pub struct OpenExternalRequest {
    pub url: String,
}

pub async fn system_open_external(
    _user: crate::auth::middleware::AuthenticatedUser,
    axum::Json(payload): axum::Json<OpenExternalRequest>,
) -> Result<axum::Json<serde_json::Value>, (axum::http::StatusCode, axum::Json<serde_json::Value>)>
{
    open_external_request(payload).await
}

pub(crate) async fn open_external_request(
    payload: OpenExternalRequest,
) -> Result<axum::Json<serde_json::Value>, (axum::http::StatusCode, axum::Json<serde_json::Value>)>
{
    let url = payload.url.trim().to_string();
    if !url.starts_with("https://")
        && !url.starts_with("http://")
        && !url.starts_with("whatsapp://")
    {
        return Err((
            axum::http::StatusCode::BAD_REQUEST,
            axum::Json(
                serde_json::json!({ "error": "Invalid URL protocol. Only http, https, and whatsapp URLs allowed." }),
            ),
        ));
    }

    // Ban control characters, quotes, and whitespace to prevent command execution
    if url
        .chars()
        .any(|c| c.is_control() || matches!(c, '`' | '"' | '<' | '>' | ' '))
    {
        return Err((
            axum::http::StatusCode::BAD_REQUEST,
            axum::Json(serde_json::json!({ "error": "URL contains invalid characters." })),
        ));
    }

    #[cfg(target_os = "windows")]
    {
        // Use rundll32 FileProtocolHandler directly - avoids invoking any shell interpreter (powershell/cmd)
        let _ = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", &url])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(&url).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
    }

    Ok(axum::Json(serde_json::json!({ "success": true })))
}

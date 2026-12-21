use crate::{
    error::AppError,
    routes::auth_routes::{
        check_login_throttle, clear_login_throttle, hash_password, issue_whatsapp_otp,
        record_login_failure, verify_password, verify_whatsapp_otp, ForgotPasswordRequestPayload,
        ForgotPasswordResetPayload, ForgotPasswordVerifyPayload, LoginPayload,
        VerifyAdminPasswordPayload,
    },
};
use axum::{
    extract::State,
    http::HeaderMap,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use uuid::Uuid;

#[derive(Clone)]
pub(super) struct StaffState {
    pub(super) pool: SqlitePool,
    secret: String,
}

#[derive(Serialize, Deserialize)]
struct Session {
    sub: String,
    exp: usize,
}

pub fn routes(pool: SqlitePool) -> Router {
    routes_with_secret(pool, format!("{}{}", Uuid::new_v4(), Uuid::new_v4()))
}

pub fn routes_with_secret(pool: SqlitePool, secret: String) -> Router {
    Router::new()
        .route("/ws/orders", get(websocket))
        .route("/events", get(events))
        .route("/sse", get(events))
        .route("/api/v1/events", get(events))
        .route("/api/v1/auth/setup", get(setup_status).post(setup))
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/auth/me", get(me))
        .route("/api/v1/auth/verify-admin-password", post(check_admin))
        .route(
            "/api/v1/auth/forgot-password/request",
            post(forgot_password_request),
        )
        .route(
            "/api/v1/auth/forgot-password/verify",
            post(forgot_password_verify),
        )
        .route(
            "/api/v1/auth/forgot-password/reset",
            post(forgot_password_reset),
        )
        .merge(crate::sqlite_sale::routes())
        .with_state(StaffState { pool, secret })
}

async fn setup_status(State(state): State<StaffState>) -> Result<Json<Value>, AppError> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM users WHERE login_id IS NOT NULL OR pin_hash IS NOT NULL)",
    )
    .fetch_one(&state.pool)
    .await?;
    Ok(Json(json!({"required": !exists})))
}

async fn setup(
    State(state): State<StaffState>,
    Json(input): Json<LoginPayload>,
) -> Result<Json<Value>, AppError> {
    if input.login_id.trim() != "admin" || input.password.trim().chars().count() < 12 {
        return Err(AppError::BadRequest(
            "Use admin and a password of at least 12 characters.".into(),
        ));
    }
    let phone = input
        .phone
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            let digits: String = p.chars().filter(|c| c.is_ascii_digit()).collect();
            if digits.len() < 10 {
                Err(AppError::BadRequest(
                    "WhatsApp mobile number must have at least 10 digits.".into(),
                ))
            } else {
                Ok(digits)
            }
        })
        .transpose()?;
    let hash = hash_password(input.password.trim()).map_err(AppError::Internal)?;
    let rid = Uuid::from_u128(1).to_string();
    let mut tx = state.pool.begin().await?;
    sqlx::query("INSERT INTO restaurants(id,slug,name) VALUES(?,'restaurant','Restaurant') ON CONFLICT(id) DO NOTHING")
        .bind(&rid).execute(&mut *tx).await?;
    let inserted = sqlx::query("INSERT INTO users(id,restaurant_id,email,name,role,pin_hash,login_id,phone) SELECT ?,?,'admin@localhost','Administrator','ADMIN',?,'admin',? WHERE NOT EXISTS(SELECT 1 FROM users WHERE login_id IS NOT NULL OR pin_hash IS NOT NULL)")
        .bind(Uuid::new_v4().to_string()).bind(rid).bind(hash).bind(phone).execute(&mut *tx).await?;
    if inserted.rows_affected() != 1 {
        return Err(AppError::Conflict(
            "The till already has a staff account.".into(),
        ));
    }
    tx.commit().await?;
    login(State(state), Json(input)).await
}

async fn login(
    State(state): State<StaffState>,
    Json(input): Json<LoginPayload>,
) -> Result<Json<Value>, AppError> {
    use sqlx::Row;
    let identifier = input.login_id.trim();
    if identifier.is_empty() || input.password.trim().is_empty() {
        return Err(unauthorized());
    }
    check_login_throttle("sqlite", identifier)?;

    let row = sqlx::query("SELECT id,restaurant_id,name,email,role,permissions,pin_hash FROM users WHERE is_active=1 AND (login_id=? OR email=? COLLATE NOCASE) LIMIT 1")
        .bind(identifier).bind(identifier).fetch_optional(&state.pool).await?;
    let Some(row) = row else {
        record_login_failure("sqlite", identifier);
        let fallback_rid = sqlx::query_scalar::<_, String>("SELECT id FROM restaurants LIMIT 1")
            .fetch_optional(&state.pool)
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| Uuid::from_u128(1).to_string());
        log_activity(
            &state.pool,
            &fallback_rid,
            "LOGIN_FAILED",
            "STAFF",
            identifier,
            &format!("Failed login attempt for unknown ID '{identifier}'"),
            None,
            "ANONYMOUS",
            Some(identifier),
        )
        .await;
        return Err(unauthorized());
    };

    let id: String = row.get("id");
    let rid: String = row.get("restaurant_id");
    let name: String = row.get("name");
    let role: String = row.get("role");

    if !verify_password(row.get("pin_hash"), &input.password) {
        record_login_failure("sqlite", identifier);
        log_activity(
            &state.pool,
            &rid,
            "LOGIN_FAILED",
            "STAFF",
            &id,
            &format!("Failed login attempt for '{identifier}'"),
            Some(&id),
            &role,
            Some(&name),
        )
        .await;
        return Err(unauthorized());
    }

    clear_login_throttle("sqlite", identifier);
    log_activity(
        &state.pool,
        &rid,
        "LOGIN_SUCCESS",
        "STAFF",
        &id,
        &format!("Staff login succeeded for '{identifier}'"),
        Some(&id),
        &role,
        Some(&name),
    )
    .await;

    let token = jsonwebtoken::encode(
        &Default::default(),
        &Session {
            sub: id.clone(),
            exp: (chrono::Utc::now() + chrono::Duration::hours(12)).timestamp() as usize,
        },
        &jsonwebtoken::EncodingKey::from_secret(state.secret.as_bytes()),
    )
    .map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(Json(
        json!({"success":true,"data":{"token":token,"user":{"id":id,"name":name,"role":role,"email":row.get::<String,_>("email"),"restaurant_id":rid,"permissions":serde_json::from_str::<Vec<String>>(row.get("permissions")).unwrap_or_default()}}}),
    ))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn log_activity(
    pool: &SqlitePool,
    restaurant_id: &str,
    action: &str,
    entity_type: &str,
    entity_id: &str,
    notes: &str,
    actor_id: Option<&str>,
    actor_role: &str,
    actor_label: Option<&str>,
) {
    let _ = sqlx::query(
        "INSERT INTO activity_history(restaurant_id,action,entity_type,entity_id,notes,actor_id,actor_role,actor_label) VALUES(?,?,?,?,?,?,?,?)",
    )
    .bind(restaurant_id)
    .bind(action)
    .bind(entity_type)
    .bind(entity_id)
    .bind(notes)
    .bind(actor_id)
    .bind(actor_role)
    .bind(actor_label)
    .execute(pool)
    .await;
}

fn unauthorized() -> AppError {
    AppError::Unauthorized("Invalid staff credentials or expired session.".into())
}

pub(super) async fn identity(
    state: &StaffState,
    headers: &HeaderMap,
) -> Result<(String, String, String, String), AppError> {
    let session = checked_session(state, headers)?;
    sqlx::query_as("SELECT id,email,role,restaurant_id FROM users WHERE id=? AND is_active=1")
        .bind(session.sub)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(unauthorized)
}

pub(super) async fn authorize(
    state: &StaffState,
    headers: &HeaderMap,
    allowed_roles: &[&str],
    required_permission: Option<&str>,
) -> Result<(String, String, String, String), AppError> {
    let session = checked_session(state, headers)?;
    let (id, label, role, rid, perms_json): (String, String, String, String, String) = sqlx::query_as(
        "SELECT id,COALESCE(NULLIF(name,''),email),role,restaurant_id,COALESCE(permissions,'[]') FROM users WHERE id=? AND is_active=1",
    )
    .bind(session.sub)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(unauthorized)?;

    let role_upper = role.to_uppercase();
    if role_upper == "ADMIN"
        || allowed_roles
            .iter()
            .any(|r| r.eq_ignore_ascii_case(&role_upper))
    {
        return Ok((id, label, role_upper, rid));
    }
    if let Some(perm) = required_permission {
        let perms: Vec<String> = serde_json::from_str(&perms_json).unwrap_or_default();
        if perms.iter().any(|p| p == "*" || p == perm) {
            return Ok((id, label, role_upper, rid));
        }
    }
    Err(AppError::Forbidden(
        "Insufficient permissions for this action.".into(),
    ))
}

async fn me(State(state): State<StaffState>, headers: HeaderMap) -> Result<Json<Value>, AppError> {
    let (id, email, role, _) = identity(&state, &headers).await?;
    Ok(Json(
        json!({"success":true,"data":{"user_id":id,"email":email,"role":role}}),
    ))
}

async fn check_admin(
    State(state): State<StaffState>,
    headers: HeaderMap,
    Json(input): Json<VerifyAdminPasswordPayload>,
) -> Result<Json<Value>, AppError> {
    let (_, _, _, rid) = identity(&state, &headers).await?;
    let hash:Option<String>=sqlx::query_scalar("SELECT pin_hash FROM users WHERE restaurant_id=? AND role='ADMIN' AND is_active=1 AND pin_hash IS NOT NULL LIMIT 1").bind(rid).fetch_optional(&state.pool).await?;
    Ok(Json(
        json!({"success":true,"data":{"valid":hash.is_some_and(|h|verify_password(&h,&input.password))}}),
    ))
}

fn checked_session(state: &StaffState, headers: &HeaderMap) -> Result<Session, AppError> {
    let token = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .ok_or_else(unauthorized)?;
    let session = jsonwebtoken::decode::<Session>(
        token,
        &jsonwebtoken::DecodingKey::from_secret(state.secret.as_bytes()),
        &Default::default(),
    )
    .map_err(|_| unauthorized())?;
    Ok(session.claims)
}
async fn stream_lifetime(
    state: &StaffState,
    h: &HeaderMap,
) -> Result<std::time::Duration, AppError> {
    identity(state, h).await?;
    let exp = checked_session(state, h)?.exp as i64;
    Ok(std::time::Duration::from_secs(
        (exp - chrono::Utc::now().timestamp()).max(0) as u64,
    ))
}
async fn websocket(
    ws: axum::extract::WebSocketUpgrade,
    State(s): State<StaffState>,
    h: HeaderMap,
) -> Result<impl axum::response::IntoResponse, AppError> {
    let parts = crate::ws::staff_upgrade_parts(&h)?;
    Ok(crate::ws::upgrade(
        ws,
        stream_lifetime(&s, &parts.headers).await?,
    ))
}
async fn events(
    State(s): State<StaffState>,
    h: HeaderMap,
) -> Result<impl axum::response::IntoResponse, AppError> {
    Ok(crate::ws::event_stream(stream_lifetime(&s, &h).await?))
}

async fn find_sqlite_admin(
    pool: &SqlitePool,
    login_id: Option<&str>,
) -> Result<(String, Option<String>), AppError> {
    let identifier = login_id.map(str::trim).filter(|s| !s.is_empty());
    let row: Option<(String, Option<String>)> = if let Some(id) = identifier {
        sqlx::query_as(
            "SELECT id, NULLIF(TRIM(phone), '') FROM users WHERE role='ADMIN' AND is_active=1 AND (login_id=? OR email=? COLLATE NOCASE) LIMIT 1",
        )
        .bind(id)
        .bind(id)
        .fetch_optional(pool)
        .await?
    } else {
        sqlx::query_as(
            "SELECT id, NULLIF(TRIM(phone), '') FROM users WHERE role='ADMIN' AND is_active=1 LIMIT 1",
        )
        .fetch_optional(pool)
        .await?
    };
    row.ok_or_else(|| AppError::NotFound("No active administrator account found.".into()))
}

async fn forgot_password_request(
    State(state): State<StaffState>,
    Json(input): Json<ForgotPasswordRequestPayload>,
) -> Result<Json<Value>, AppError> {
    let (admin_id, phone) = find_sqlite_admin(&state.pool, input.login_id.as_deref()).await?;
    let phone = phone.ok_or_else(|| {
        AppError::BadRequest(
            "No WhatsApp mobile number is registered for this administrator.".into(),
        )
    })?;
    let masked = issue_whatsapp_otp("sqlite", &admin_id, &phone).await?;
    Ok(Json(
        json!({"success": true, "data": {"sent": true, "masked_phone": masked}}),
    ))
}

async fn forgot_password_verify(
    State(state): State<StaffState>,
    Json(input): Json<ForgotPasswordVerifyPayload>,
) -> Result<Json<Value>, AppError> {
    let (admin_id, _) = find_sqlite_admin(&state.pool, input.login_id.as_deref()).await?;
    verify_whatsapp_otp("sqlite", &admin_id, &input.otp, false)?;
    Ok(Json(json!({"success": true, "data": {"valid": true}})))
}

async fn forgot_password_reset(
    State(state): State<StaffState>,
    Json(input): Json<ForgotPasswordResetPayload>,
) -> Result<Json<Value>, AppError> {
    let new_password = input.new_password.trim();
    if new_password.chars().count() < 12 {
        return Err(AppError::BadRequest(
            "Admin password must be at least 12 characters.".into(),
        ));
    }
    let (admin_id, _) = find_sqlite_admin(&state.pool, input.login_id.as_deref()).await?;
    verify_whatsapp_otp("sqlite", &admin_id, &input.otp, true)?;

    let hash = hash_password(new_password).map_err(AppError::Internal)?;
    sqlx::query("UPDATE users SET pin_hash=?, updated_at=CURRENT_TIMESTAMP WHERE id=?")
        .bind(hash)
        .bind(admin_id)
        .execute(&state.pool)
        .await?;
    Ok(Json(json!({"success": true, "data": {"reset": true}})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn first_admin_can_sign_in_but_cannot_be_replaced() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let state = StaffState {
            pool,
            secret: Uuid::new_v4().to_string(),
        };
        let credentials = || {
            Json(LoginPayload {
                login_id: "admin".into(),
                password: "test-password-only".into(),
                phone: Some("919876543210".into()),
            })
        };
        assert_eq!(
            setup_status(State(state.clone())).await.unwrap().0["required"],
            true
        );
        let response = setup(State(state.clone()), credentials()).await.unwrap().0;
        assert!(setup(State(state.clone()), credentials()).await.is_err());
        assert!(login(State(state.clone()), credentials()).await.is_ok());
        let mut headers = HeaderMap::new();
        headers.insert(
            "authorization",
            format!("Bearer {}", response["data"]["token"].as_str().unwrap())
                .parse()
                .unwrap(),
        );
        assert_eq!(
            me(State(state.clone()), headers.clone()).await.unwrap().0["data"]["role"],
            "ADMIN"
        );
        sqlx::query("UPDATE users SET is_active=0")
            .execute(&state.pool)
            .await
            .unwrap();
        assert!(me(State(state), headers).await.is_err());
    }

    #[tokio::test]
    async fn sqlite_login_throttles_after_five_failures_and_logs_audit_history() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations_sqlite")
            .run(&pool)
            .await
            .unwrap();
        let state = StaffState {
            pool: pool.clone(),
            secret: Uuid::new_v4().to_string(),
        };
        let setup_creds = Json(LoginPayload {
            login_id: "admin".into(),
            password: "strong-admin-password".into(),
            phone: None,
        });
        let _ = setup(State(state.clone()), setup_creds).await.unwrap();

        let probe_id = "throttle_probe";
        clear_login_throttle("sqlite", probe_id);

        let bad_creds = || {
            Json(LoginPayload {
                login_id: probe_id.into(),
                password: "wrong-password".into(),
                phone: None,
            })
        };
        for _ in 0..5 {
            let err = login(State(state.clone()), bad_creds()).await.unwrap_err();
            assert!(matches!(err, AppError::Unauthorized(_)));
        }

        // 6th attempt is throttled with 429 TooManyRequests
        let err = login(State(state.clone()), bad_creds()).await.unwrap_err();
        assert!(matches!(err, AppError::TooManyRequests(_)));

        let failed_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM activity_history WHERE action='LOGIN_FAILED' AND entity_id=?",
        )
        .bind(probe_id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(failed_count, 5);

        let success_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM activity_history WHERE action='LOGIN_SUCCESS'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(success_count, 1);

        clear_login_throttle("sqlite", probe_id);
    }
}

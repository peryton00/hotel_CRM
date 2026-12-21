use argon2::PasswordVerifier;
use axum::{extract::State, response::IntoResponse, Json};
use chrono::{DateTime, Duration, Utc};
use jsonwebtoken::{encode, EncodingKey, Header};
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::{
    auth::{
        claims::{AppMetadata, SupabaseClaims, UserMetadata},
        TenantContext,
    },
    config::AppState,
    error::AppError,
    models::common::ApiResponse,
    services::WhatsAppService,
};

#[derive(Debug, Deserialize)]
pub struct LoginPayload {
    pub login_id: String,
    pub password: String,
    #[serde(default)]
    pub phone: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ForgotPasswordRequestPayload {
    #[serde(default)]
    pub login_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ForgotPasswordVerifyPayload {
    #[serde(default)]
    pub login_id: Option<String>,
    pub otp: String,
}

#[derive(Debug, Deserialize)]
pub struct ForgotPasswordResetPayload {
    #[serde(default)]
    pub login_id: Option<String>,
    pub otp: String,
    pub new_password: String,
}

#[derive(Clone)]
struct LoginThrottleEntry {
    failures: u32,
    locked_until: Option<DateTime<Utc>>,
    last_failure_at: DateTime<Utc>,
}

fn login_throttle_store() -> &'static Mutex<HashMap<String, LoginThrottleEntry>> {
    static STORE: OnceLock<Mutex<HashMap<String, LoginThrottleEntry>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn throttle_key(scope: &str, login_id: &str) -> String {
    format!("{}:{}", scope, login_id.trim().to_lowercase())
}

pub(crate) fn check_login_throttle(scope: &str, login_id: &str) -> Result<(), AppError> {
    let key = throttle_key(scope, login_id);
    if key.ends_with(':') {
        return Ok(());
    }
    let now = Utc::now();
    let mut store = login_throttle_store()
        .lock()
        .map_err(|_| AppError::Internal("Login throttle lock poisoned".to_string()))?;
    if let Some(entry) = store.get(&key) {
        if let Some(until) = entry.locked_until {
            if now < until {
                let remaining = (until - now).num_seconds().max(1);
                return Err(AppError::TooManyRequests(format!(
                    "Too many failed login attempts. Try again in {} seconds.",
                    remaining
                )));
            }
        }
        if now - entry.last_failure_at > Duration::minutes(15) {
            store.remove(&key);
        }
    }
    Ok(())
}

pub(crate) fn record_login_failure(scope: &str, login_id: &str) {
    let key = throttle_key(scope, login_id);
    if key.ends_with(':') {
        return;
    }
    let now = Utc::now();
    if let Ok(mut store) = login_throttle_store().lock() {
        let entry = store.entry(key).or_insert(LoginThrottleEntry {
            failures: 0,
            locked_until: None,
            last_failure_at: now,
        });
        if now - entry.last_failure_at > Duration::minutes(15) {
            entry.failures = 0;
            entry.locked_until = None;
        }
        entry.failures = entry.failures.saturating_add(1);
        entry.last_failure_at = now;
        if entry.failures >= 5 {
            // Escalating backoff: 60s -> 120s -> 240s -> 300s cap.
            let shift = (entry.failures - 5).min(3);
            let secs = (60_i64 * (1_i64 << shift)).min(300);
            entry.locked_until = Some(now + Duration::seconds(secs));
        }
    }
}

pub(crate) fn clear_login_throttle(scope: &str, login_id: &str) {
    let key = throttle_key(scope, login_id);
    if let Ok(mut store) = login_throttle_store().lock() {
        store.remove(&key);
    }
}

#[derive(Clone)]
struct OtpChallenge {
    code: [u8; 6],
    expires_at: DateTime<Utc>,
    issued_at: DateTime<Utc>,
    attempts: u8,
}

fn otp_store() -> &'static Mutex<HashMap<String, OtpChallenge>> {
    static STORE: OnceLock<Mutex<HashMap<String, OtpChallenge>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn otp_key(scope: &str, admin_id: &str) -> String {
    format!("{}:{}", scope, admin_id.trim().to_lowercase())
}

pub fn mask_phone(phone: &str) -> String {
    let digits: String = phone.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() <= 4 {
        return "****".to_string();
    }
    let tail = &digits[digits.len() - 4..];
    format!("{}{}", "*".repeat(digits.len() - 4), tail)
}

pub async fn issue_whatsapp_otp(
    scope: &str,
    admin_id: &str,
    phone: &str,
) -> Result<String, AppError> {
    let digits: String = phone.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 10 {
        return Err(AppError::BadRequest(
            "No valid WhatsApp mobile number is registered for this administrator.".to_string(),
        ));
    }

    let key = otp_key(scope, admin_id);
    let now = Utc::now();
    let code_str = {
        let mut store = otp_store()
            .lock()
            .map_err(|_| AppError::Internal("OTP store lock poisoned".to_string()))?;
        if let Some(existing) = store.get(&key) {
            if now - existing.issued_at < Duration::seconds(30) {
                return Err(AppError::BadRequest(
                    "Please wait 30 seconds before requesting another OTP.".to_string(),
                ));
            }
        }
        let code_num: u32 = rand::thread_rng().gen_range(100_000..=999_999);
        let code_str = code_num.to_string();
        let mut code = [0u8; 6];
        code.copy_from_slice(code_str.as_bytes());
        store.insert(
            key.clone(),
            OtpChallenge {
                code,
                expires_at: now + Duration::minutes(5),
                issued_at: now,
                attempts: 0,
            },
        );
        code_str
    };

    let msg = format!(
        "🔐 *Hotel CRM Admin Password Reset*\n\nYour one-time verification code is: *{}*\n\nThis code expires in 5 minutes. Do not share it with anyone.",
        code_str
    );

    if let Err(err) = WhatsAppService::send_message(&digits, &msg).await {
        if let Ok(mut store) = otp_store().lock() {
            store.remove(&key);
        }
        return Err(AppError::BadRequest(format!(
            "Could not send OTP via WhatsApp: {err}"
        )));
    }

    Ok(mask_phone(&digits))
}

pub fn verify_whatsapp_otp(
    scope: &str,
    admin_id: &str,
    otp: &str,
    consume: bool,
) -> Result<(), AppError> {
    let trimmed = otp.trim();
    if trimmed.len() != 6 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(AppError::Unauthorized(
            "Invalid or expired OTP.".to_string(),
        ));
    }

    let key = otp_key(scope, admin_id);
    let mut store = otp_store()
        .lock()
        .map_err(|_| AppError::Internal("OTP store lock poisoned".to_string()))?;

    let entry = store
        .get_mut(&key)
        .ok_or_else(|| AppError::Unauthorized("Invalid or expired OTP.".to_string()))?;

    if Utc::now() > entry.expires_at {
        store.remove(&key);
        return Err(AppError::Unauthorized(
            "OTP has expired. Please request a new one.".to_string(),
        ));
    }

    if entry.attempts >= 5 {
        store.remove(&key);
        return Err(AppError::Unauthorized(
            "Too many incorrect attempts. Please request a new OTP.".to_string(),
        ));
    }

    let valid = bool::from(entry.code.ct_eq(trimmed.as_bytes()));
    if !valid {
        entry.attempts += 1;
        if entry.attempts >= 5 {
            store.remove(&key);
        }
        return Err(AppError::Unauthorized(
            "Invalid or expired OTP.".to_string(),
        ));
    }

    if consume {
        store.remove(&key);
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct VerifyAdminPasswordPayload {
    pub password: String,
}

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
struct StaffAuthRow {
    pub id: Uuid,
    pub restaurant_id: Uuid,
    pub name: String,
    pub role: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub pin_hash: String,
    pub is_active: bool,
    pub shift: Option<String>,
    pub assigned_section: Option<String>,
    pub login_id: Option<String>,
    pub permissions: serde_json::Value,
}

pub fn hash_password(password: &str) -> Result<String, String> {
    use argon2::password_hash::rand_core::OsRng;
    use argon2::password_hash::SaltString;
    use argon2::PasswordHasher;

    let salt = SaltString::generate(&mut OsRng);
    argon2::Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

pub fn verify_password(stored: &str, entered: &str) -> bool {
    let stored = stored.trim();
    let entered = entered.trim();
    if stored.is_empty() || entered.is_empty() {
        return false;
    }
    // Bcrypt match if stored as $2a$ / $2b$ / $2y$ hash (e.g. from crypt('...', gen_salt('bf')))
    if stored.starts_with("$2") {
        if let Ok(valid) = bcrypt::verify(entered, stored) {
            if valid {
                return true;
            }
        }
    }
    // Argon2 match if stored as Argon2 hash
    if stored.starts_with("$argon2") {
        if let Ok(parsed_hash) = argon2::PasswordHash::new(stored) {
            if argon2::Argon2::default()
                .verify_password(entered.as_bytes(), &parsed_hash)
                .is_ok()
            {
                return true;
            }
        }
    }
    false
}

pub async fn get_me(tenant: TenantContext) -> impl IntoResponse {
    Json(ApiResponse::success(json!({
        "user_id": tenant.user.user_id,
        "email": tenant.user.email,
        "role": tenant.staff_role,
    })))
}

pub async fn login(
    State(state): State<AppState>,
    Json(payload): Json<LoginPayload>,
) -> Result<impl IntoResponse, AppError> {
    let identifier = payload.login_id.trim();
    let password = payload.password.trim();

    if identifier.is_empty() || password.is_empty() {
        return Err(AppError::BadRequest(
            "Access ID and password are required".to_string(),
        ));
    }

    check_login_throttle("pg", identifier)?;

    let staff = sqlx::query_as::<_, StaffAuthRow>(
        r#"
        SELECT id, restaurant_id, name, role, email, phone, pin_hash, is_active,
               shift, assigned_section, login_id,permissions
        FROM staff_members
        WHERE is_active = true
          AND (
            LOWER(COALESCE(email, '')) = LOWER($1)
            OR LOWER(COALESCE(login_id, '')) = LOWER($1)
            OR LOWER(name) = LOWER($1)
            OR phone = $1
            OR phone_e164 = $1
          )
        ORDER BY (CASE WHEN role = 'ADMIN' THEN 0 ELSE 1 END)
        LIMIT 1
        "#,
    )
    .bind(identifier)
    .fetch_optional(&state.pool)
    .await?;

    let staff = match staff {
        Some(s) => s,
        None => {
            record_login_failure("pg", identifier);
            return Err(AppError::Unauthorized(
                "Invalid staff ID or password.".to_string(),
            ));
        }
    };

    if !verify_password(&staff.pin_hash, password) {
        record_login_failure("pg", identifier);
        return Err(AppError::Unauthorized(
            "Invalid staff ID or password.".to_string(),
        ));
    }

    clear_login_throttle("pg", identifier);

    let exp = (Utc::now() + chrono::Duration::days(7)).timestamp();
    let claims = SupabaseClaims {
        phone: None,
        sub: staff.id.to_string(),
        email: staff.email.clone(),
        role: Some(staff.role.to_lowercase()),
        aud: Some("authenticated".to_string()),
        exp,
        iat: Some(Utc::now().timestamp()),
        iss: state
            .config
            .supabase_url
            .clone()
            .map(|u| format!("{}/auth/v1", u.trim_end_matches('/'))),
        app_metadata: Some(AppMetadata {
            provider: Some("email".to_string()),
            providers: Some(vec!["email".to_string()]),
            role: Some(staff.role.to_lowercase()),
            restaurant_id: Some(staff.restaurant_id),
        }),
        user_metadata: Some(UserMetadata {
            full_name: Some(staff.name.clone()),
            name: Some(staff.name.clone()),
            phone: staff.phone.clone(),
        }),
    };

    let encoding_key = EncodingKey::from_base64_secret(&state.config.supabase_jwt_secret)
        .unwrap_or_else(|_| EncodingKey::from_secret(state.config.supabase_jwt_secret.as_bytes()));

    let token = encode(&Header::default(), &claims, &encoding_key).map_err(|e| {
        AppError::Internal(format!("Failed to generate authentication token: {}", e))
    })?;

    Ok(Json(ApiResponse::success(json!({
        "token": token,
        "user": {
            "id": staff.id,
            "restaurant_id": staff.restaurant_id,
            "name": staff.name,
            "role": staff.role.to_uppercase(),
            "permissions": staff.permissions,
            "email": staff.email.unwrap_or_else(|| "".to_string()),
            "phone": staff.phone.unwrap_or_else(|| "".to_string()),
            "shift": staff.shift.unwrap_or_else(|| "General Shift".to_string()),
            "assigned_section": staff.assigned_section.unwrap_or_else(|| "Main Dining Floor".to_string()),
            "login_id": staff.login_id.unwrap_or_else(|| staff.name.to_lowercase().replace(' ', ".")),
        }
    }))))
}

pub async fn verify_admin_password(
    tenant: crate::auth::TenantContext,
    State(state): State<AppState>,
    Json(payload): Json<VerifyAdminPasswordPayload>,
) -> Result<impl IntoResponse, AppError> {
    let password = payload.password.trim();
    if password.is_empty() {
        return Ok(Json(ApiResponse::success(json!({ "valid": false }))));
    }

    let admin_row: Option<(String,)> = sqlx::query_as(
        r#"
        SELECT pin_hash FROM staff_members
        WHERE restaurant_id = $1 AND role = 'ADMIN' AND is_active = true
        ORDER BY created_at ASC
        LIMIT 1
        "#,
    )
    .bind(tenant.restaurant_id)
    .fetch_optional(&state.pool)
    .await?;

    let is_valid = match admin_row {
        Some((pin_hash,)) => verify_password(&pin_hash, password),
        None => false,
    };

    Ok(Json(ApiResponse::success(json!({ "valid": is_valid }))))
}

async fn find_pg_admin(
    pool: &sqlx::PgPool,
    login_id: Option<&str>,
) -> Result<(Uuid, Option<String>), AppError> {
    let identifier = login_id.map(str::trim).filter(|s| !s.is_empty());
    let row: Option<(Uuid, Option<String>)> = if let Some(id) = identifier {
        sqlx::query_as(
            r#"
            SELECT id, COALESCE(NULLIF(phone, ''), NULLIF(phone_e164, ''))
            FROM staff_members
            WHERE role = 'ADMIN' AND is_active = true
              AND (LOWER(COALESCE(login_id, '')) = LOWER($1) OR LOWER(COALESCE(email, '')) = LOWER($1))
            ORDER BY created_at ASC
            LIMIT 1
            "#,
        )
        .bind(id)
        .fetch_optional(pool)
        .await?
    } else {
        sqlx::query_as(
            r#"
            SELECT id, COALESCE(NULLIF(phone, ''), NULLIF(phone_e164, ''))
            FROM staff_members
            WHERE role = 'ADMIN' AND is_active = true
            ORDER BY created_at ASC
            LIMIT 1
            "#,
        )
        .fetch_optional(pool)
        .await?
    };

    row.ok_or_else(|| AppError::NotFound("No active administrator account found.".to_string()))
}

pub async fn forgot_password_request(
    State(state): State<AppState>,
    Json(payload): Json<ForgotPasswordRequestPayload>,
) -> Result<impl IntoResponse, AppError> {
    let (admin_id, phone) = find_pg_admin(&state.pool, payload.login_id.as_deref()).await?;
    let phone = phone.ok_or_else(|| {
        AppError::BadRequest(
            "No WhatsApp mobile number is registered for this administrator.".to_string(),
        )
    })?;
    let masked = issue_whatsapp_otp("pg", &admin_id.to_string(), &phone).await?;
    Ok(Json(ApiResponse::success(json!({
        "sent": true,
        "masked_phone": masked,
    }))))
}

pub async fn forgot_password_verify(
    State(state): State<AppState>,
    Json(payload): Json<ForgotPasswordVerifyPayload>,
) -> Result<impl IntoResponse, AppError> {
    let (admin_id, _) = find_pg_admin(&state.pool, payload.login_id.as_deref()).await?;
    verify_whatsapp_otp("pg", &admin_id.to_string(), &payload.otp, false)?;
    Ok(Json(ApiResponse::success(json!({ "valid": true }))))
}

pub async fn forgot_password_reset(
    State(state): State<AppState>,
    Json(payload): Json<ForgotPasswordResetPayload>,
) -> Result<impl IntoResponse, AppError> {
    let new_password = payload.new_password.trim();
    if new_password.chars().count() < 12 {
        return Err(AppError::BadRequest(
            "Admin password must be at least 12 characters.".to_string(),
        ));
    }
    let (admin_id, _) = find_pg_admin(&state.pool, payload.login_id.as_deref()).await?;
    verify_whatsapp_otp("pg", &admin_id.to_string(), &payload.otp, true)?;

    let hash = hash_password(new_password).map_err(AppError::Internal)?;
    sqlx::query("UPDATE staff_members SET pin_hash = $1, updated_at = NOW() WHERE id = $2")
        .bind(hash)
        .bind(admin_id)
        .execute(&state.pool)
        .await?;

    Ok(Json(ApiResponse::success(json!({ "reset": true }))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn otp_verify_enforces_constant_time_attempts_and_single_use() {
        let scope = "test_scope";
        let admin = "admin_1";
        let key = otp_key(scope, admin);
        {
            let mut store = otp_store().lock().unwrap();
            store.insert(
                key.clone(),
                OtpChallenge {
                    code: *b"654321",
                    expires_at: Utc::now() + Duration::minutes(5),
                    issued_at: Utc::now(),
                    attempts: 0,
                },
            );
        }

        // Wrong OTPs fail; 5th failure invalidates challenge
        for _ in 0..5 {
            assert!(verify_whatsapp_otp(scope, admin, "000000", false).is_err());
        }
        assert!(!otp_store().lock().unwrap().contains_key(&key));

        // Re-insert valid OTP, verify without consume, then consume on reset
        {
            let mut store = otp_store().lock().unwrap();
            store.insert(
                key.clone(),
                OtpChallenge {
                    code: *b"123456",
                    expires_at: Utc::now() + Duration::minutes(5),
                    issued_at: Utc::now(),
                    attempts: 0,
                },
            );
        }
        assert!(verify_whatsapp_otp(scope, admin, "123456", false).is_ok());
        assert!(verify_whatsapp_otp(scope, admin, "123456", true).is_ok());
        // Single-use: second consume fails
        assert!(verify_whatsapp_otp(scope, admin, "123456", true).is_err());
    }

    #[test]
    fn login_throttle_locks_after_five_failures_and_clears_on_success() {
        let scope = "test_throttle";
        let id = "AdminUser";
        clear_login_throttle(scope, id);

        for _ in 0..4 {
            assert!(check_login_throttle(scope, id).is_ok());
            record_login_failure(scope, id);
        }
        assert!(check_login_throttle(scope, id).is_ok());

        // 5th failure triggers 60s lockout (case-insensitive login_id)
        record_login_failure(scope, id);
        let err = check_login_throttle(scope, "adminuser").unwrap_err();
        assert!(matches!(err, AppError::TooManyRequests(_)));

        // Success clears throttle
        clear_login_throttle(scope, id);
        assert!(check_login_throttle(scope, id).is_ok());
    }
}

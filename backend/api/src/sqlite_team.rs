use super::{bad, ok, record, Response};
use crate::{
    error::AppError,
    models::restaurant::UpdateRestaurantPayload,
    routes::{
        auth_routes::hash_password,
        restaurant_routes::{
            AttendanceQuery, CreateStaffPayload, MarkAttendancePayload, UpdateStaffPayload,
        },
    },
    sqlite_staff::{authorize, log_activity, StaffState},
};
use axum::{
    extract::{Path, Query, State},
    http::HeaderMap,
    routing::{get, put},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

pub(super) fn routes() -> Router<StaffState> {
    Router::new()
        .route("/api/v1/restaurants/staff/performance", get(performance))
        .route("/api/v1/restaurants/settings", put(settings))
        .route("/api/v1/restaurants/staff", get(staff).post(create))
        .route("/api/v1/restaurants/staff/:id", put(update).delete(remove))
        .route(
            "/api/v1/restaurants/staff/attendance",
            get(attendance).post(mark),
        )
        .route(
            "/api/v1/staff/:id/payroll",
            get(payroll_entries).post(create_payroll_entry),
        )
}
async fn admin(
    s: &StaffState,
    h: &HeaderMap,
) -> Result<(String, String, String, String), AppError> {
    authorize(s, h, &["ADMIN"], None).await
}
const COLUMNS:&str="id,restaurant_id,name,role,email,login_id,phone,shift,assigned_section,monthly_salary_paise,payroll_cycle_start_day,is_active,permissions,created_at,updated_at";
fn safe(row: sqlx::sqlite::SqliteRow) -> Result<Value, AppError> {
    let mut data = record(row)?;
    data["permissions"] = serde_json::from_str(data["permissions"].as_str().unwrap_or("[]"))
        .map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(data)
}
async fn staff(State(s): State<StaffState>, h: HeaderMap) -> Response {
    let (_, _, _, rid) = authorize(&s, &h, &["ADMIN", "MANAGER"], Some("staff:manage")).await?;
    let rows = sqlx::query(&format!(
        "SELECT {COLUMNS} FROM users WHERE restaurant_id=? AND login_id IS NOT NULL ORDER BY name"
    ))
    .bind(rid)
    .fetch_all(&s.pool)
    .await?;
    ok(json!(rows
        .into_iter()
        .map(safe)
        .collect::<Result<Vec<_>, _>>()?))
}
async fn create(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<CreateStaffPayload>,
) -> Response {
    let (actor_id, actor_label, actor_role, rid) = admin(&s, &h).await?;
    let id = Uuid::new_v4().to_string();
    let login = req
        .login_id
        .or(req.email.clone())
        .unwrap_or_else(|| req.name.to_lowercase().replace(' ', "."));
    if req.name.trim().is_empty() || login.trim().is_empty() || req.password.trim().is_empty() {
        return Err(bad("Name, login ID and password required"));
    }
    let role_upper = req.role.to_uppercase();
    let hash = hash_password(req.password.trim()).map_err(AppError::Internal)?;
    let row=sqlx::query(&format!("INSERT INTO users(id,restaurant_id,name,role,email,login_id,pin_hash,phone,shift,assigned_section,monthly_salary_paise,payroll_cycle_start_day,permissions) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?) RETURNING {COLUMNS}")).bind(&id).bind(&rid).bind(req.name.trim()).bind(&role_upper).bind(req.email.unwrap_or_else(||format!("{id}@localhost"))).bind(login.trim()).bind(hash).bind(req.phone).bind(req.shift).bind(req.assigned_section).bind(req.monthly_salary_paise.unwrap_or(0)).bind(req.payroll_cycle_start_day.unwrap_or(1)).bind(json!(req.permissions.unwrap_or_default()).to_string()).fetch_one(&s.pool).await?;
    log_activity(
        &s.pool,
        &rid,
        "STAFF_UPDATED",
        "STAFF",
        &id,
        &format!("Created staff account '{}' ({role_upper})", req.name.trim()),
        Some(&actor_id),
        &actor_role,
        Some(&actor_label),
    )
    .await;
    ok(safe(row)?)
}
async fn update(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(req): Json<UpdateStaffPayload>,
) -> Response {
    let (actor_id, actor_label, actor_role, rid) = admin(&s, &h).await?;
    let hash = req
        .password
        .filter(|v| !v.trim().is_empty())
        .map(|v| hash_password(v.trim()))
        .transpose()
        .map_err(AppError::Internal)?;
    let row=sqlx::query(&format!("UPDATE users SET name=coalesce(?1,name),role=coalesce(?2,role),login_id=coalesce(?3,login_id),email=coalesce(?4,email),phone=coalesce(?5,phone),pin_hash=coalesce(?6,pin_hash),shift=coalesce(?7,shift),assigned_section=coalesce(?8,assigned_section),is_active=coalesce(?9,is_active),monthly_salary_paise=coalesce(?10,monthly_salary_paise),payroll_cycle_start_day=coalesce(?11,payroll_cycle_start_day),permissions=coalesce(?12,permissions),updated_at=CURRENT_TIMESTAMP WHERE id=?13 AND restaurant_id=?14 AND (role!='ADMIN' OR is_active=0 OR (coalesce(?2,role)='ADMIN' AND coalesce(?9,is_active)=1) OR EXISTS(SELECT 1 FROM users u WHERE u.restaurant_id=?14 AND u.id!=?13 AND u.role='ADMIN' AND u.is_active=1)) RETURNING {COLUMNS}"))
 .bind(req.name).bind(req.role.map(|r|r.to_uppercase())).bind(req.login_id).bind(req.email).bind(req.phone).bind(hash).bind(req.shift).bind(req.assigned_section).bind(req.is_active).bind(req.monthly_salary_paise).bind(req.payroll_cycle_start_day).bind(req.permissions.map(|v|json!(v).to_string())).bind(&id).bind(&rid).fetch_optional(&s.pool).await?.ok_or_else(||bad("Unknown staff account or last active administrator"))?;
    let updated = safe(row)?;
    log_activity(
        &s.pool,
        &rid,
        "STAFF_UPDATED",
        "STAFF",
        &id,
        &format!(
            "Updated staff account '{}' ({})",
            updated["name"].as_str().unwrap_or(&id),
            updated["role"].as_str().unwrap_or("STAFF")
        ),
        Some(&actor_id),
        &actor_role,
        Some(&actor_label),
    )
    .await;
    ok(updated)
}
async fn remove(State(s): State<StaffState>, h: HeaderMap, Path(id): Path<String>) -> Response {
    let (actor_id, actor_label, actor_role, rid) = admin(&s, &h).await?;
    if sqlx::query("UPDATE users SET is_active=0 WHERE id=?1 AND restaurant_id=?2 AND (role!='ADMIN' OR EXISTS(SELECT 1 FROM users u WHERE u.restaurant_id=?2 AND u.id!=?1 AND u.role='ADMIN' AND u.is_active=1))").bind(&id).bind(&rid).execute(&s.pool).await?.rows_affected()!=1{return Err(bad("Unknown staff account or last active administrator"));}
    log_activity(
        &s.pool,
        &rid,
        "STAFF_UPDATED",
        "STAFF",
        &id,
        &format!("Deactivated staff account {id}"),
        Some(&actor_id),
        &actor_role,
        Some(&actor_label),
    )
    .await;
    ok(Value::Null)
}
async fn attendance(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<AttendanceQuery>,
) -> Response {
    let rid = super::catalog_admin::manager(&s, &h).await?;
    let rows=sqlx::query("SELECT a.*,u.name AS staff_name FROM staff_attendance a JOIN users u ON u.id=a.staff_id WHERE a.restaurant_id=?1 AND (?2 IS NULL OR a.staff_id=?2) AND (?3 IS NULL OR substr(attendance_date,1,7)=?3) AND (?4 IS NULL OR attendance_date=?4) ORDER BY attendance_date DESC,u.name").bind(rid).bind(q.staff_id.map(|v|v.to_string())).bind(q.month).bind(q.date).fetch_all(&s.pool).await?;
    ok(json!(rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?))
}
async fn mark(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<MarkAttendancePayload>,
) -> Response {
    let rid = super::catalog_admin::manager(&s, &h).await?;
    let status = req.status.to_uppercase();
    if !matches!(
        status.as_str(),
        "PRESENT" | "HALF_DAY" | "ABSENT" | "PAID_LEAVE"
    ) || chrono::NaiveDate::parse_from_str(&req.attendance_date, "%Y-%m-%d").is_err()
    {
        return Err(bad("Invalid attendance date or status"));
    }
    let row=sqlx::query("INSERT INTO staff_attendance(id,restaurant_id,staff_id,attendance_date,status,notes) SELECT ?1,?2,?3,?4,?5,?6 WHERE EXISTS(SELECT 1 FROM users WHERE id=?3 AND restaurant_id=?2) ON CONFLICT(staff_id,attendance_date) DO UPDATE SET status=excluded.status,notes=excluded.notes,updated_at=CURRENT_TIMESTAMP RETURNING *").bind(Uuid::new_v4().to_string()).bind(rid).bind(req.staff_id.to_string()).bind(req.attendance_date).bind(status).bind(req.notes).fetch_optional(&s.pool).await?.ok_or_else(||bad("Unknown staff member"))?;
    ok(record(row)?)
}
pub(super) async fn settings(
    State(s): State<StaffState>,
    h: HeaderMap,
    Json(req): Json<UpdateRestaurantPayload>,
) -> Response {
    let (actor_id, actor_label, actor_role, rid) =
        authorize(&s, &h, &["ADMIN"], Some("settings:edit")).await?;
    if [
        req.gst_rate,
        req.cgst_rate,
        req.sgst_rate,
        req.service_charge_rate,
    ]
    .into_iter()
    .flatten()
    .any(|n| !(0.0..=100.0).contains(&n))
    {
        return Err(bad("Rates must be between zero and 100"));
    }
    let row=sqlx::query("UPDATE restaurants SET name=coalesce(?,name),tagline=coalesce(?,tagline),description=coalesce(?,description),phone=coalesce(?,phone),email=coalesce(?,email),address=coalesce(?,address),city=coalesce(?,city),state=coalesce(?,state),postal_code=coalesce(?,postal_code),gstin=coalesce(?,gstin),fssai_license=coalesce(?,fssai_license),gst_rate=coalesce(?,gst_rate),cgst_rate=coalesce(?,cgst_rate),sgst_rate=coalesce(?,sgst_rate),service_charge_rate=coalesce(?,service_charge_rate),google_review_url=coalesce(?,google_review_url),whatsapp_templates=coalesce(?,whatsapp_templates),updated_at=CURRENT_TIMESTAMP WHERE id=? RETURNING *")
 .bind(req.name).bind(req.tagline).bind(req.description).bind(req.phone).bind(req.email).bind(req.address).bind(req.city).bind(req.state).bind(req.postal_code).bind(req.gstin).bind(req.fssai_license).bind(req.gst_rate).bind(req.cgst_rate).bind(req.sgst_rate).bind(req.service_charge_rate).bind(req.google_review_url).bind(req.whatsapp_templates.map(|v|v.to_string())).bind(&rid).fetch_one(&s.pool).await?;
    log_activity(
        &s.pool,
        &rid,
        "SETTINGS_UPDATED",
        "RESTAURANT",
        &rid,
        "Updated restaurant configuration and tax/GST settings",
        Some(&actor_id),
        &actor_role,
        Some(&actor_label),
    )
    .await;
    ok(record(row)?)
}
async fn performance(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<AttendanceQuery>,
) -> Response {
    let rid = super::catalog_admin::manager(&s, &h).await?;
    let month = q.month.unwrap_or_else(|| {
        (chrono::Utc::now() + chrono::Duration::minutes(330))
            .format("%Y-%m")
            .to_string()
    });
    let first = chrono::NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d")
        .map_err(|_| bad("Use YYYY-MM for the payroll month"))?;
    let following = first
        .checked_add_months(chrono::Months::new(1))
        .ok_or_else(|| bad("Invalid month"))?;
    let days = (following - first).num_days();
    let mut tx = s.pool.begin().await?;
    let staff=sqlx::query("SELECT id AS staff_id,name AS staff_name,role,shift,monthly_salary_paise,payroll_cycle_start_day FROM users WHERE restaurant_id=? AND login_id IS NOT NULL ORDER BY name").bind(&rid).fetch_all(&mut *tx).await?;
    let mut summaries = Vec::new();
    for row in staff {
        let mut member = record(row)?;
        let offset = chrono::Duration::days(
            member["payroll_cycle_start_day"]
                .as_i64()
                .unwrap_or(1)
                .clamp(1, 28)
                - 1,
        );
        let start = (first + offset).to_string();
        let end = (following + offset - chrono::Duration::days(1)).to_string();
        let (present,half,absent,leave):(i64,i64,i64,i64)=sqlx::query_as("SELECT count(*) FILTER(WHERE status='PRESENT'),count(*) FILTER(WHERE status='HALF_DAY'),count(*) FILTER(WHERE status='ABSENT'),count(*) FILTER(WHERE status='PAID_LEAVE') FROM staff_attendance WHERE restaurant_id=? AND staff_id=? AND attendance_date BETWEEN ? AND ?").bind(&rid).bind(member["staff_id"].as_str()).bind(&start).bind(&end).fetch_one(&mut *tx).await?;
        let (count,total):(i64,i64)=sqlx::query_as("SELECT count(*),coalesce(sum(total_amount_paise),0) FROM orders WHERE restaurant_id=? AND server_staff_id=? AND status!='CANCELLED' AND date(created_at,'+330 minutes') BETWEEN ? AND ?").bind(&rid).bind(member["staff_id"].as_str()).bind(&start).bind(&end).fetch_one(&mut *tx).await?;
        let worked = (present + leave) as f64 + half as f64 / 2.;
        let salary = (member["monthly_salary_paise"].as_i64().unwrap_or(0) as f64 * worked
            / days as f64)
            .round() as i64;
        let fields = json!({"cycle_start_date":start,"cycle_end_date":end,"total_days_in_month":days,"present_days":worked,"half_days":half,"absent_days":absent,"leave_days":leave,"effective_working_days":worked,"calculated_salary_paise":salary,"orders_served_count":count,"orders_served_total_paise":total});
        if let (Some(target), Value::Object(fields)) = (member.as_object_mut(), fields) {
            target.extend(fields);
        }
        summaries.push(member);
    }
    ok(json!(summaries))
}

#[derive(Debug, Deserialize)]
struct PayrollQuery {
    month: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CreatePayrollEntryPayload {
    entry_type: String,
    amount_paise: i64,
    payroll_month: Option<String>,
    payment_method: Option<String>,
    notes: Option<String>,
}

fn default_payroll_month() -> String {
    (chrono::Utc::now() + chrono::Duration::minutes(330))
        .format("%Y-%m")
        .to_string()
}

fn validate_month(month: &str) -> Result<String, AppError> {
    let trimmed = month.trim();
    chrono::NaiveDate::parse_from_str(&format!("{trimmed}-01"), "%Y-%m-%d")
        .map_err(|_| bad("Use YYYY-MM for payroll_month"))?;
    Ok(trimmed.to_string())
}

async fn payroll_entries(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(staff_id): Path<String>,
    Query(q): Query<PayrollQuery>,
) -> Response {
    let rid = super::catalog_admin::manager(&s, &h).await?;
    let month = validate_month(&q.month.unwrap_or_else(default_payroll_month))?;
    let staff: Option<(String, i64)> = sqlx::query_as(
        "SELECT name, monthly_salary_paise FROM users WHERE id = ? AND restaurant_id = ?",
    )
    .bind(&staff_id)
    .bind(&rid)
    .fetch_optional(&s.pool)
    .await?;
    let (staff_name, monthly_salary_paise) =
        staff.ok_or_else(|| AppError::NotFound("Staff member not found".into()))?;

    let rows = sqlx::query(
        "SELECT * FROM staff_payroll_entries
         WHERE restaurant_id = ? AND staff_id = ? AND payroll_month = ?
         ORDER BY created_at DESC, rowid DESC",
    )
    .bind(&rid)
    .bind(&staff_id)
    .bind(&month)
    .fetch_all(&s.pool)
    .await?;

    let entries = rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?;
    let mut total_advances_paise = 0_i64;
    let mut total_deductions_paise = 0_i64;
    let mut total_bonuses_paise = 0_i64;
    let mut total_paid_paise = 0_i64;
    for entry in &entries {
        let amt = entry["amount_paise"].as_i64().unwrap_or(0);
        match entry["entry_type"].as_str().unwrap_or_default() {
            "ADVANCE" => total_advances_paise += amt,
            "DEDUCTION" => total_deductions_paise += amt,
            "BONUS" => total_bonuses_paise += amt,
            "SALARY_PAYMENT" => total_paid_paise += amt,
            _ => {}
        }
    }
    let net_payable_paise = (monthly_salary_paise + total_bonuses_paise
        - total_advances_paise
        - total_deductions_paise
        - total_paid_paise)
        .max(0);

    ok(json!({
        "staff_id": staff_id,
        "staff_name": staff_name,
        "monthly_salary_paise": monthly_salary_paise,
        "month": month,
        "total_advances_paise": total_advances_paise,
        "total_deductions_paise": total_deductions_paise,
        "total_bonuses_paise": total_bonuses_paise,
        "total_paid_paise": total_paid_paise,
        "net_payable_paise": net_payable_paise,
        "entries": entries
    }))
}

async fn create_payroll_entry(
    State(s): State<StaffState>,
    h: HeaderMap,
    Path(staff_id): Path<String>,
    Json(req): Json<CreatePayrollEntryPayload>,
) -> Response {
    let (actor_id, actor_label, actor_role, rid) =
        authorize(&s, &h, &["ADMIN", "MANAGER"], Some("staff:manage")).await?;
    let entry_type = req.entry_type.trim().to_uppercase();
    if !matches!(
        entry_type.as_str(),
        "ADVANCE" | "DEDUCTION" | "SALARY_PAYMENT" | "BONUS"
    ) {
        return Err(bad(
            "entry_type must be ADVANCE, DEDUCTION, SALARY_PAYMENT, or BONUS",
        ));
    }
    if req.amount_paise <= 0 {
        return Err(bad("Payroll amount must be positive"));
    }
    let month = validate_month(&req.payroll_month.unwrap_or_else(default_payroll_month))?;
    let payment_method = req
        .payment_method
        .as_deref()
        .unwrap_or("BANK_TRANSFER")
        .trim()
        .to_uppercase();

    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id = ? AND restaurant_id = ?)")
            .bind(&staff_id)
            .bind(&rid)
            .fetch_one(&s.pool)
            .await?;
    if !exists {
        return Err(AppError::NotFound("Staff member not found".into()));
    }

    let id = Uuid::new_v4().to_string();
    let row = sqlx::query(
        "INSERT INTO staff_payroll_entries(id,restaurant_id,staff_id,entry_type,amount_paise,payroll_month,payment_method,notes,recorded_by_staff_id)
         VALUES(?,?,?,?,?,?,?,?,?) RETURNING *",
    )
    .bind(&id)
    .bind(&rid)
    .bind(&staff_id)
    .bind(&entry_type)
    .bind(req.amount_paise)
    .bind(&month)
    .bind(&payment_method)
    .bind(req.notes.as_deref().map(str::trim))
    .bind(&actor_id)
    .fetch_one(&s.pool)
    .await?;

    log_activity(
        &s.pool,
        &rid,
        "PAYROLL_ENTRY_CREATED",
        "STAFF",
        &staff_id,
        &format!(
            "Recorded {entry_type} of {} paise for {month}",
            req.amount_paise
        ),
        Some(&actor_id),
        &actor_role,
        Some(&actor_label),
    )
    .await;
    ok(record(row)?)
}

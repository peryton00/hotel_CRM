use super::{bad, ok, record, Response};
use crate::{
    error::AppError,
    models::reports::PeriodReportQuery,
    services::financial_service::FinancialCalculator,
    sqlite_staff::{identity, StaffState},
};
use axum::{
    extract::{Query, State},
    http::HeaderMap,
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;

#[derive(Debug, Deserialize)]
pub(super) struct DailyClosingQuery {
    date: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct PnlQuery {
    start_date: Option<String>,
    end_date: Option<String>,
}

async fn staff_performance_rows(
    tx: &mut SqliteConnection,
    rid: &str,
    a: &str,
    b: &str,
) -> Result<Vec<Value>, AppError> {
    let rows = sqlx::query(
        "SELECT u.id AS staff_id,
                u.name,
                u.role,
                coalesce(count(o.id) FILTER (WHERE o.status != 'CANCELLED'), 0) AS orders_count,
                coalesce(sum(o.total_amount_paise) FILTER (WHERE o.status != 'CANCELLED'), 0) AS total_sales_paise,
                coalesce(count(o.id) FILTER (WHERE o.status = 'CANCELLED'), 0) AS cancelled_orders_count
         FROM users u
         LEFT JOIN orders o
           ON o.server_staff_id = u.id
          AND o.restaurant_id = u.restaurant_id
          AND o.legacy_unknown_timestamp = 0
          AND julianday(o.created_at) BETWEEN julianday(?) AND julianday(?)
         WHERE u.restaurant_id = ?
         GROUP BY u.id
         ORDER BY total_sales_paise DESC, u.name ASC",
    )
    .bind(a)
    .bind(b)
    .bind(rid)
    .fetch_all(&mut *tx)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let mut r = record(row)?;
        let count = r["orders_count"].as_i64().unwrap_or(0);
        let total = r["total_sales_paise"].as_i64().unwrap_or(0);
        r["average_order_value_paise"] = json!(total / count.max(1));
        out.push(r);
    }
    Ok(out)
}

async fn wastage_breakdown_rows(
    tx: &mut SqliteConnection,
    rid: &str,
    a: &str,
    b: &str,
) -> Result<Vec<Value>, AppError> {
    let rows = sqlx::query(
        "SELECT wr.inventory_item_id,
                ii.name,
                wr.quantity,
                wr.unit_of_measure,
                wr.cost_impact_paise,
                wr.reason,
                wr.created_at
         FROM wastage_records wr
         JOIN inventory_items ii ON ii.id = wr.inventory_item_id
         WHERE wr.restaurant_id = ?
           AND julianday(wr.created_at) BETWEEN julianday(?) AND julianday(?)
         ORDER BY wr.created_at DESC, wr.rowid DESC",
    )
    .bind(rid)
    .bind(a)
    .bind(b)
    .fetch_all(&mut *tx)
    .await?;
    rows.into_iter().map(record).collect()
}

async fn period(
    s: &StaffState,
    rid: &str,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Result<Value, AppError> {
    if start > end {
        return Err(bad("Start date must precede end date"));
    }
    let mut tx = s.pool.begin().await?;
    let a = start.to_rfc3339();
    let b = end.to_rfc3339();
    let mut sales = record(
        sqlx::query(
            "SELECT coalesce(sum(subtotal_paise) FILTER(WHERE status!='CANCELLED'),0) AS gross_sales_paise,
                    coalesce(sum(total_amount_paise) FILTER(WHERE status!='CANCELLED'),0) AS net_sales_paise,
                    coalesce(sum(discount_paise) FILTER(WHERE status!='CANCELLED'),0) AS total_discount_paise,
                    coalesce(sum(tax_paise) FILTER(WHERE status!='CANCELLED'),0) AS total_tax_paise,
                    coalesce(sum(service_charge_paise) FILTER(WHERE status!='CANCELLED'),0) AS total_service_charge_paise,
                    coalesce(sum(round_off_paise) FILTER(WHERE status!='CANCELLED'),0) AS total_round_off_paise,
                    count(*) FILTER(WHERE status!='CANCELLED') AS order_count,
                    count(*) FILTER(WHERE status='CANCELLED') AS cancelled_order_count
             FROM orders
             WHERE restaurant_id=? AND legacy_unknown_timestamp=0
               AND julianday(created_at) BETWEEN julianday(?) AND julianday(?)",
        )
        .bind(rid)
        .bind(&a)
        .bind(&b)
        .fetch_one(&mut *tx)
        .await?,
    )?;
    let net = sales["net_sales_paise"].as_i64().unwrap_or(0);
    sales["average_order_value_paise"] =
        json!(net / sales["order_count"].as_i64().unwrap_or(0).max(1));

    let collections = record(
        sqlx::query(
            "SELECT coalesce(sum(amount_paise),0) AS total_collections_paise,
                    coalesce(sum(amount_paise) FILTER(WHERE payment_method='CASH'),0) AS cash_collections_paise,
                    coalesce(sum(amount_paise) FILTER(WHERE payment_method='UPI'),0) AS upi_collections_paise,
                    coalesce(sum(amount_paise) FILTER(WHERE payment_method='CARD'),0) AS card_collections_paise,
                    coalesce(sum(amount_paise) FILTER(WHERE payment_method NOT IN ('UPI','CASH','CARD')),0) AS other_collections_paise,
                    count(*) AS transaction_count
             FROM payments
             WHERE restaurant_id=? AND status='COMPLETED' AND legacy_unknown_timestamp=0
               AND julianday(created_at) BETWEEN julianday(?) AND julianday(?)",
        )
        .bind(rid)
        .bind(&a)
        .bind(&b)
        .fetch_one(&mut *tx)
        .await?,
    )?;

    let refunds = record(
        sqlx::query(
            "SELECT coalesce(sum(refund_amount_paise) FILTER(WHERE status='completed'),0) AS total_refunds_paise,
                    count(*) FILTER(WHERE status='completed') AS completed_refund_count,
                    count(*) FILTER(WHERE status='requested') AS pending_refund_count,
                    count(*) FILTER(WHERE status='cancelled') AS cancelled_refund_count
             FROM refunds
             WHERE restaurant_id=?
               AND julianday(coalesce(completed_at,cancelled_at,requested_at)) BETWEEN julianday(?) AND julianday(?)",
        )
        .bind(rid)
        .bind(&a)
        .bind(&b)
        .fetch_one(&mut *tx)
        .await?,
    )?;

    let receivables = record(
        sqlx::query(
            "SELECT coalesce(sum(max(o.total_amount_paise-coalesce((SELECT sum(amount_paise) FROM payments p WHERE p.order_id=o.id AND p.status='COMPLETED'),0),0)),0) AS total_receivables_paise,
                    count(*) FILTER(WHERE is_split=0) AS unpaid_orders_count,
                    coalesce(sum((SELECT count(*) FROM split_bills sb WHERE sb.order_id=o.id AND sb.payment_status='unpaid')),0) AS unpaid_split_bills_count
             FROM orders o
             WHERE restaurant_id=? AND o.status!='CANCELLED' AND o.payment_status IN ('UNPAID','PARTIAL')",
        )
        .bind(rid)
        .fetch_one(&mut *tx)
        .await?,
    )?;

    let wastage: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(cost_impact_paise),0) FROM wastage_records WHERE restaurant_id=? AND julianday(created_at) BETWEEN julianday(?) AND julianday(?)",
    )
    .bind(rid)
    .bind(&a)
    .bind(&b)
    .fetch_one(&mut *tx)
    .await?;

    let cogs: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(total_cost_paise),0) FROM stock_movements WHERE restaurant_id=? AND movement_type IN ('consumption','return') AND julianday(created_at) BETWEEN julianday(?) AND julianday(?)",
    )
    .bind(rid)
    .bind(&a)
    .bind(&b)
    .fetch_one(&mut *tx)
    .await?;

    let (count, amount): (i64, i64) = sqlx::query_as(
        "SELECT count(*),coalesce(sum(total_amount_paise),0) FROM orders WHERE restaurant_id=? AND legacy_unknown_timestamp=1",
    )
    .bind(rid)
    .fetch_one(&mut *tx)
    .await?;

    let (profit, margin) = FinancialCalculator::calculate_gross_margin(net, cogs);
    let food_cost_pct = if net > 0 {
        ((cogs as f64 / net as f64) * 10000.0).round() / 100.0
    } else {
        0.0
    };
    let collected = collections["total_collections_paise"].as_i64().unwrap_or(0)
        - refunds["total_refunds_paise"].as_i64().unwrap_or(0);
    Ok(json!({
        "start_date": start,
        "end_date": end,
        "sales": sales,
        "collections": collections,
        "refunds": refunds,
        "net_collections_paise": collected,
        "receivables": receivables,
        "inventory": {
            "cogs_paise": cogs,
            "food_cost_paise": cogs,
            "food_cost_percent": food_cost_pct,
            "wastage_cost_paise": wastage,
            "gross_profit_paise": profit,
            "gross_margin_percent": margin
        },
        "legacy_disclosure": FinancialCalculator::default_legacy_disclosure(count, amount)
    }))
}

pub(super) async fn report(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<PeriodReportQuery>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let end = q.end_date.unwrap_or_else(Utc::now);
    let start = q.start_date.unwrap_or(end - Duration::days(30));
    ok(period(&s, &rid, start, end).await?)
}

pub(super) async fn dashboard(State(s): State<StaffState>, h: HeaderMap) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    // The till stores this single Indian restaurant's business day in Asia/Kolkata.
    let offset = Duration::minutes(330);
    let end = Utc::now();
    let date = (end + offset).date_naive();
    let start = date.and_hms_opt(0, 0, 0).unwrap().and_utc() - offset;
    let mut data = record(
        sqlx::query(
            "SELECT (SELECT count(*) FROM orders WHERE restaurant_id=?1 AND status NOT IN ('COMPLETED','CANCELLED')) AS active_orders_count,
                    (SELECT count(*) FROM tables WHERE restaurant_id=?1 AND status='OCCUPIED') AS occupied_tables_count,
                    (SELECT count(*) FROM tables WHERE restaurant_id=?1) AS total_tables_count,
                    (SELECT count(*) FROM inventory_items WHERE restaurant_id=?1 AND is_active=1 AND current_stock<=reorder_level) AS low_stock_items_count",
        )
        .bind(&rid)
        .fetch_one(&s.pool)
        .await?,
    )?;
    data["today"] = period(&s, &rid, start, end).await?;
    ok(data)
}

pub(super) async fn daily_closing(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<DailyClosingQuery>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let offset = Duration::minutes(330);
    let date = match q.date {
        Some(ref d) => NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d")
            .map_err(|_| bad("Use YYYY-MM-DD for date"))?,
        None => (Utc::now() + offset).date_naive(),
    };
    let start = date.and_hms_opt(0, 0, 0).unwrap().and_utc() - offset;
    let end = start + Duration::days(1) - Duration::milliseconds(1);

    let mut summary = period(&s, &rid, start, end).await?;
    let mut tx = s.pool.begin().await?;
    let a = start.to_rfc3339();
    let b = end.to_rfc3339();
    summary["date"] = json!(date.format("%Y-%m-%d").to_string());
    summary["wastage_breakdown"] = json!(wastage_breakdown_rows(&mut tx, &rid, &a, &b).await?);
    summary["staff_performance"] = json!(staff_performance_rows(&mut tx, &rid, &a, &b).await?);
    ok(summary)
}

pub(super) async fn staff_performance(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<PeriodReportQuery>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let end = q.end_date.unwrap_or_else(Utc::now);
    let start = q.start_date.unwrap_or(end - Duration::days(30));
    if start > end {
        return Err(bad("Start date must precede end date"));
    }
    let mut tx = s.pool.begin().await?;
    let rows =
        staff_performance_rows(&mut tx, &rid, &start.to_rfc3339(), &end.to_rfc3339()).await?;
    ok(json!(rows))
}

fn parse_pnl_bound(
    raw: Option<String>,
    is_end: bool,
    fallback: DateTime<Utc>,
) -> Result<(DateTime<Utc>, String), AppError> {
    let offset = Duration::minutes(330);
    let Some(val) = raw.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) else {
        return Ok((fallback, (fallback + offset).format("%Y-%m-%d").to_string()));
    };
    if let Ok(dt) = DateTime::parse_from_rfc3339(&val) {
        let utc = dt.with_timezone(&Utc);
        return Ok((utc, (utc + offset).format("%Y-%m-%d").to_string()));
    }
    let date = NaiveDate::parse_from_str(&val, "%Y-%m-%d")
        .map_err(|_| bad("Invalid start_date/end_date; use YYYY-MM-DD or ISO-8601"))?;
    let start = date.and_hms_opt(0, 0, 0).unwrap().and_utc() - offset;
    let dt = if is_end {
        start + Duration::days(1) - Duration::milliseconds(1)
    } else {
        start
    };
    Ok((dt, val))
}

pub(super) async fn pnl(
    State(s): State<StaffState>,
    h: HeaderMap,
    Query(q): Query<PnlQuery>,
) -> Response {
    let (_, _, _, rid) = identity(&s, &h).await?;
    let now = Utc::now();
    let (end_dt, end_day) = parse_pnl_bound(q.end_date, true, now)?;
    let (start_dt, start_day) = parse_pnl_bound(q.start_date, false, end_dt - Duration::days(30))?;
    if start_dt > end_dt {
        return Err(bad("Start date must precede end date"));
    }

    let mut tx = s.pool.begin().await?;
    let a = start_dt.to_rfc3339();
    let b = end_dt.to_rfc3339();

    let revenue_paise: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(total_amount_paise), 0)
         FROM orders
         WHERE restaurant_id = ? AND status != 'CANCELLED' AND legacy_unknown_timestamp = 0
           AND julianday(created_at) BETWEEN julianday(?) AND julianday(?)",
    )
    .bind(&rid)
    .bind(&a)
    .bind(&b)
    .fetch_one(&mut *tx)
    .await?;

    let cogs_paise: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(total_cost_paise), 0)
         FROM stock_movements
         WHERE restaurant_id = ? AND movement_type IN ('consumption','return')
           AND julianday(created_at) BETWEEN julianday(?) AND julianday(?)",
    )
    .bind(&rid)
    .bind(&a)
    .bind(&b)
    .fetch_one(&mut *tx)
    .await?;

    let wastage_cost_paise: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(cost_impact_paise), 0)
         FROM wastage_records
         WHERE restaurant_id = ?
           AND julianday(created_at) BETWEEN julianday(?) AND julianday(?)",
    )
    .bind(&rid)
    .bind(&a)
    .bind(&b)
    .fetch_one(&mut *tx)
    .await?;

    let expense_rows = sqlx::query(
        "SELECT category, coalesce(sum(amount_paise), 0) AS amount_paise
         FROM expenses
         WHERE restaurant_id = ?
           AND expense_date BETWEEN ? AND ?
         GROUP BY category
         ORDER BY amount_paise DESC",
    )
    .bind(&rid)
    .bind(&start_day)
    .bind(&end_day)
    .fetch_all(&mut *tx)
    .await?;
    let expenses_by_category = expense_rows
        .into_iter()
        .map(record)
        .collect::<Result<Vec<_>, _>>()?;
    let operating_expenses_paise: i64 = expenses_by_category
        .iter()
        .map(|row| row["amount_paise"].as_i64().unwrap_or(0))
        .sum();

    let payroll_paid_paise: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(amount_paise), 0)
         FROM staff_payroll_entries
         WHERE restaurant_id = ?
           AND entry_type IN ('SALARY_PAYMENT', 'ADVANCE', 'BONUS')
           AND julianday(created_at) BETWEEN julianday(?) AND julianday(?)",
    )
    .bind(&rid)
    .bind(&a)
    .bind(&b)
    .fetch_one(&mut *tx)
    .await?;

    let (gross_profit_paise, gross_margin_percent) =
        FinancialCalculator::calculate_gross_margin(revenue_paise, cogs_paise);
    let net_profit_paise =
        gross_profit_paise - wastage_cost_paise - operating_expenses_paise - payroll_paid_paise;
    let net_margin_percent = if revenue_paise > 0 {
        ((net_profit_paise as f64 / revenue_paise as f64) * 10000.0).round() / 100.0
    } else {
        0.0
    };

    ok(json!({
        "start_date": start_day,
        "end_date": end_day,
        "revenue_paise": revenue_paise,
        "cogs_paise": cogs_paise,
        "wastage_cost_paise": wastage_cost_paise,
        "gross_profit_paise": gross_profit_paise,
        "gross_margin_percent": gross_margin_percent,
        "operating_expenses_paise": operating_expenses_paise,
        "expenses_by_category": expenses_by_category,
        "payroll_paid_paise": payroll_paid_paise,
        "net_profit_paise": net_profit_paise,
        "net_margin_percent": net_margin_percent
    }))
}

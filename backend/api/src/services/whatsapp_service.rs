use sqlx::{Row, SqlitePool};
use std::future::Future;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

pub struct WhatsAppService;

static OUTBOX_NOTIFY: tokio::sync::Notify = tokio::sync::Notify::const_new();

pub fn bridge_secret() -> &'static str {
    static SECRET: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SECRET.get_or_init(|| {
        std::env::var("WHATSAPP_BRIDGE_SECRET")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                format!(
                    "{}{}",
                    uuid::Uuid::new_v4().simple(),
                    uuid::Uuid::new_v4().simple()
                )
            })
    })
}

impl WhatsAppService {
    /// Dispatches a raw text message to the local Baileys WhatsApp Bridge asynchronously.
    /// Runs fire-and-forget in a background tokio task; never blocks API latency or database transactions.
    pub fn dispatch(phone: String, message: String) {
        tokio::spawn(async move {
            if let Err(err) = Self::send_internal(&phone, &message).await {
                let masked = crate::routes::public_routes::mask_phone(&phone);
                tracing::warn!(
                    "[WhatsAppService] Could not deliver message to {}: {}",
                    masked,
                    err
                );
            }
        });
    }

    /// Dispatches a raw text message and returns delivery status.
    pub async fn send_message(phone: &str, message: &str) -> Result<(), String> {
        Self::send_internal(phone, message).await
    }

    /// Extract ASCII digits and reject numbers with fewer than 10 digits.
    pub fn normalize_phone_digits(phone: &str) -> Option<String> {
        let digits: String = phone.chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.len() < 10 {
            None
        } else {
            Some(digits)
        }
    }

    pub fn wake_outbox_worker() {
        OUTBOX_NOTIFY.notify_one();
    }

    /// Enqueue a WhatsApp message into `whatsapp_outbox` with `dedupe_key` uniqueness.
    /// Invalid phone numbers (<10 digits) are skipped and return `Ok(None)`.
    pub async fn enqueue_message(
        pool: &SqlitePool,
        restaurant_id: &str,
        phone: &str,
        message_type: &str,
        message_body: &str,
        dedupe_key: &str,
    ) -> Result<Option<String>, sqlx::Error> {
        let Some(digits) = Self::normalize_phone_digits(phone) else {
            tracing::debug!(
                "[WhatsAppService] Skipping invalid phone number (<10 digits) for dedupe_key={}",
                dedupe_key
            );
            return Ok(None);
        };

        let id = uuid::Uuid::new_v4().to_string();
        let res = sqlx::query(
            "INSERT INTO whatsapp_outbox \
             (id, restaurant_id, phone_digits, message_type, message_body, dedupe_key, status) \
             VALUES (?, ?, ?, ?, ?, ?, 'PENDING') \
             ON CONFLICT(dedupe_key) DO NOTHING",
        )
        .bind(&id)
        .bind(restaurant_id)
        .bind(&digits)
        .bind(message_type)
        .bind(message_body)
        .bind(dedupe_key)
        .execute(pool)
        .await?;

        if res.rows_affected() == 1 {
            Self::wake_outbox_worker();
            Ok(Some(id))
        } else {
            Ok(None)
        }
    }

    /// Process all due `PENDING` rows in `whatsapp_outbox` using the live WhatsApp bridge.
    pub async fn process_due_outbox(pool: &SqlitePool) -> Result<usize, sqlx::Error> {
        Self::process_due_outbox_with(pool, |phone, body| async move {
            Self::send_internal(&phone, &body).await
        })
        .await
    }

    pub(crate) async fn process_due_outbox_with<F, Fut>(
        pool: &SqlitePool,
        mut sender: F,
    ) -> Result<usize, sqlx::Error>
    where
        F: FnMut(String, String) -> Fut,
        Fut: Future<Output = Result<(), String>>,
    {
        let rows = sqlx::query(
            "SELECT id, phone_digits, message_body, retry_count, max_retries \
             FROM whatsapp_outbox \
             WHERE status = 'PENDING' \
               AND (next_retry_at IS NULL OR next_retry_at <= strftime('%Y-%m-%dT%H:%M:%fZ','now')) \
             ORDER BY created_at ASC \
             LIMIT 20",
        )
        .fetch_all(pool)
        .await?;

        let mut processed = 0usize;
        for row in rows {
            let id: String = row.try_get("id")?;
            let phone: String = row.try_get("phone_digits")?;
            let body: String = row.try_get("message_body")?;
            let retry_count: i64 = row.try_get("retry_count")?;
            let max_retries: i64 = row.try_get("max_retries")?;

            let Some(valid_digits) = Self::normalize_phone_digits(&phone) else {
                sqlx::query(
                    "UPDATE whatsapp_outbox \
                     SET status = 'SKIPPED', last_error = 'Invalid phone number (<10 digits)', \
                         updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') \
                     WHERE id = ?",
                )
                .bind(&id)
                .execute(pool)
                .await?;
                processed += 1;
                continue;
            };

            match sender(valid_digits, body).await {
                Ok(()) => {
                    sqlx::query(
                        "UPDATE whatsapp_outbox \
                         SET status = 'SENT', sent_at = strftime('%Y-%m-%dT%H:%M:%fZ','now'), \
                             last_error = NULL, next_retry_at = NULL, \
                             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') \
                         WHERE id = ?",
                    )
                    .bind(&id)
                    .execute(pool)
                    .await?;
                }
                Err(err) => {
                    let next_retry = retry_count + 1;
                    if next_retry >= max_retries {
                        sqlx::query(
                            "UPDATE whatsapp_outbox \
                             SET status = 'FAILED', retry_count = ?, next_retry_at = NULL, \
                                 last_error = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') \
                             WHERE id = ?",
                        )
                        .bind(next_retry)
                        .bind(&err)
                        .bind(&id)
                        .execute(pool)
                        .await?;
                    } else {
                        let backoff_secs = (30i64 * (1i64 << (next_retry - 1).min(6))).min(1800);
                        sqlx::query(
                            "UPDATE whatsapp_outbox \
                             SET retry_count = ?, \
                                 next_retry_at = strftime('%Y-%m-%dT%H:%M:%fZ','now', printf('+%d seconds', ?)), \
                                 last_error = ?, \
                                 updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') \
                             WHERE id = ?",
                        )
                        .bind(next_retry)
                        .bind(backoff_secs)
                        .bind(&err)
                        .bind(&id)
                        .execute(pool)
                        .await?;
                    }
                }
            }
            processed += 1;
        }
        Ok(processed)
    }

    pub async fn run_outbox_worker(pool: SqlitePool) {
        loop {
            if let Err(err) = Self::process_due_outbox(&pool).await {
                tracing::warn!("[WhatsAppService] Outbox worker cycle error: {}", err);
            }
            tokio::select! {
                _ = OUTBOX_NOTIFY.notified() => {}
                _ = tokio::time::sleep(Duration::from_secs(15)) => {}
            }
        }
    }

    async fn send_internal(phone: &str, message: &str) -> Result<(), String> {
        let Some(clean_digits) = Self::normalize_phone_digits(phone) else {
            return Err("Phone number has fewer than 10 digits".to_string());
        };

        // WhatsApp Bridge URL parse (default: 127.0.0.1:3001)
        let bridge_addr =
            std::env::var("WHATSAPP_BRIDGE_ADDR").unwrap_or_else(|_| "127.0.0.1:3001".to_string());

        let payload = serde_json::json!({
            "phone": clean_digits,
            "message": message,
        });
        let body = payload.to_string();

        let request = format!(
            "POST /send HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nX-Bridge-Secret: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            bridge_addr,
            bridge_secret(),
            body.len(),
            body
        );

        let stream_future = TcpStream::connect(&bridge_addr);
        let mut stream = tokio::time::timeout(Duration::from_secs(3), stream_future)
            .await
            .map_err(|_| format!("Connection timeout to WhatsApp Bridge ({})", bridge_addr))?
            .map_err(|e| {
                format!(
                    "Failed to connect to WhatsApp Bridge ({}): {}",
                    bridge_addr, e
                )
            })?;

        stream
            .write_all(request.as_bytes())
            .await
            .map_err(|e| format!("Failed to send request: {}", e))?;

        let mut response = Vec::with_capacity(512);
        let read_future = stream.read_to_end(&mut response);
        let _ = tokio::time::timeout(Duration::from_secs(3), read_future).await;

        let res_str = String::from_utf8_lossy(&response);
        if res_str.contains(" 200 OK") {
            let masked = crate::routes::public_routes::mask_phone(&clean_digits);
            tracing::info!(
                "[WhatsAppService] Successfully dispatched message to {}",
                masked
            );
            Ok(())
        } else if res_str.contains("503") || res_str.contains("not connected") {
            Err("WhatsApp socket is not connected or QR not scanned".to_string())
        } else {
            Err(format!(
                "Bridge response: {}",
                res_str.lines().next().unwrap_or("Unknown error")
            ))
        }
    }

    fn interpolate(template: &str, replacements: &[(&str, &str)]) -> String {
        let mut result = template.to_string();
        for (placeholder, val) in replacements {
            result = result.replace(placeholder, val);
        }
        result
    }

    /// Template 1: Sent to customer upon submitting reservation request from their device
    #[allow(clippy::too_many_arguments)]
    pub fn notify_reservation_pending(
        restaurant_name: &str,
        customer_name: &str,
        customer_phone: &str,
        date_str: &str,
        time_str: &str,
        guests: i32,
        special_requests: Option<&str>,
        custom_template: Option<&str>,
    ) {
        let guests_str = guests.to_string();
        let requests_str = special_requests.unwrap_or("None");

        let message = if let Some(tpl) = custom_template.filter(|t| !t.trim().is_empty()) {
            Self::interpolate(
                tpl,
                &[
                    ("{customer_name}", customer_name.trim()),
                    ("{restaurant_name}", restaurant_name.trim()),
                    ("{date}", date_str),
                    ("{time}", time_str),
                    ("{guests}", &guests_str),
                    ("{special_requests}", requests_str),
                ],
            )
        } else {
            let note_line = match special_requests {
                Some(req) if !req.trim().is_empty() => format!("\n📝 *Note:* {}", req.trim()),
                _ => String::new(),
            };

            format!(
                "🍽️ *Reservation Request Received*\n\n\
                Dear {},\n\
                Thank you for choosing *{}*!\n\n\
                We have received your reservation request:\n\
                📅 *Date:* {}\n\
                ⏰ *Time:* {}\n\
                👥 *Guests:* {}{}\n\n\
                ⏳ *Status:* *Pending Approval*\n\
                Our floor manager is reviewing table availability. You will receive a confirmation message shortly once your table has been allocated.",
                customer_name.trim(),
                restaurant_name.trim(),
                date_str,
                time_str,
                guests,
                note_line
            )
        };

        Self::dispatch(customer_phone.to_string(), message);
    }

    /// Template 2: Sent to customer when Admin CRM confirms & allocates a table
    #[allow(clippy::too_many_arguments)]
    pub fn notify_reservation_confirmed(
        restaurant_name: &str,
        customer_name: &str,
        customer_phone: &str,
        date_str: &str,
        time_str: &str,
        guests: i32,
        table_number: &str,
        section: Option<&str>,
        custom_template: Option<&str>,
    ) {
        let guests_str = guests.to_string();
        let sec_display = section.unwrap_or("Main Dining Floor");

        let message = if let Some(tpl) = custom_template.filter(|t| !t.trim().is_empty()) {
            Self::interpolate(
                tpl,
                &[
                    ("{customer_name}", customer_name.trim()),
                    ("{restaurant_name}", restaurant_name.trim()),
                    ("{date}", date_str),
                    ("{time}", time_str),
                    ("{guests}", &guests_str),
                    ("{table_number}", table_number.trim()),
                    ("{section}", sec_display),
                ],
            )
        } else {
            let sec_str = section
                .filter(|s| !s.trim().is_empty())
                .map(|s| format!(" ({})", s.trim()))
                .unwrap_or_default();

            format!(
                "🎉 *Reservation Confirmed!*\n\n\
                Dear {},\n\
                Your table reservation at *{}* is officially confirmed!\n\n\
                📋 *Booking Details:*\n\
                📅 *Date:* {}\n\
                ⏰ *Time:* {}\n\
                👥 *Guests:* {}\n\
                🪑 *Allocated Table:* *Table {}{}*\n\n\
                We are excited to host you! If you need to make changes or have questions, feel free to reply or contact us directly.",
                customer_name.trim(),
                restaurant_name.trim(),
                date_str,
                time_str,
                guests,
                table_number.trim(),
                sec_str
            )
        };

        Self::dispatch(customer_phone.to_string(), message);
    }

    /// Template 3: Sent to customer if Admin CRM cancels/declines the reservation
    pub fn notify_reservation_cancelled(
        restaurant_name: &str,
        customer_name: &str,
        customer_phone: &str,
        date_str: &str,
        time_str: &str,
        custom_template: Option<&str>,
    ) {
        let message = if let Some(tpl) = custom_template.filter(|t| !t.trim().is_empty()) {
            Self::interpolate(
                tpl,
                &[
                    ("{customer_name}", customer_name.trim()),
                    ("{restaurant_name}", restaurant_name.trim()),
                    ("{date}", date_str),
                    ("{time}", time_str),
                ],
            )
        } else {
            format!(
                "❌ *Reservation Update*\n\n\
                Dear {},\n\
                We regret to inform you that we are currently unable to accommodate your reservation request for *{}* at *{}* at *{}* as our tables are fully committed for this time slot.\n\n\
                We sincerely apologize for the inconvenience and look forward to welcoming you at another time!",
                customer_name.trim(),
                date_str,
                time_str,
                restaurant_name.trim()
            )
        };

        Self::dispatch(customer_phone.to_string(), message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn setup_test_db() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE restaurants (id TEXT PRIMARY KEY);
             INSERT INTO restaurants (id) VALUES ('r1');",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(include_str!("../../migrations_sqlite/023_whatsapp_print_queues.sql"))
            .execute(&pool)
            .await
            .unwrap();
        pool
    }

    #[tokio::test]
    async fn outbox_skips_invalid_phone_and_deduplicates_by_key() {
        let pool = setup_test_db().await;

        // < 10 digits is skipped
        let skipped = WhatsAppService::enqueue_message(
            &pool,
            "r1",
            "12345",
            "BILL",
            "Test bill",
            "bill:order-1",
        )
        .await
        .unwrap();
        assert!(skipped.is_none());

        // Valid 10-digit phone (with formatting) is queued once
        let first = WhatsAppService::enqueue_message(
            &pool,
            "r1",
            "+91 98765-43210",
            "BILL",
            "Your bill is Rs. 500",
            "bill:order-1",
        )
        .await
        .unwrap();
        assert!(first.is_some());

        // Duplicate dedupe_key is ignored
        let dup = WhatsAppService::enqueue_message(
            &pool,
            "r1",
            "+91 98765-43210",
            "BILL",
            "Your bill is Rs. 500",
            "bill:order-1",
        )
        .await
        .unwrap();
        assert!(dup.is_none());

        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM whatsapp_outbox")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn outbox_retries_with_backoff_and_marks_failed_then_sent() {
        let pool = setup_test_db().await;
        let id = WhatsAppService::enqueue_message(
            &pool,
            "r1",
            "9876543210",
            "REVIEW",
            "Please rate us",
            "review:session-1",
        )
        .await
        .unwrap()
        .unwrap();

        sqlx::query("UPDATE whatsapp_outbox SET max_retries = 2 WHERE id = ?")
            .bind(&id)
            .execute(&pool)
            .await
            .unwrap();

        // First attempt fails -> retry_count = 1, status stays PENDING, next_retry_at set
        let processed = WhatsAppService::process_due_outbox_with(&pool, |_, _| async {
            Err("bridge offline".to_string())
        })
        .await
        .unwrap();
        assert_eq!(processed, 1);

        let (status, retries, next_retry, err): (String, i64, Option<String>, Option<String>) =
            sqlx::query_as(
                "SELECT status, retry_count, next_retry_at, last_error FROM whatsapp_outbox WHERE id = ?",
            )
            .bind(&id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(status, "PENDING");
        assert_eq!(retries, 1);
        assert!(next_retry.is_some());
        assert_eq!(err.as_deref(), Some("bridge offline"));

        // Not due yet -> 0 processed
        let not_due = WhatsAppService::process_due_outbox_with(&pool, |_, _| async { Ok(()) })
            .await
            .unwrap();
        assert_eq!(not_due, 0);

        // Force due -> second failure hits max_retries=2 -> status = FAILED
        sqlx::query("UPDATE whatsapp_outbox SET next_retry_at = strftime('%Y-%m-%dT%H:%M:%fZ','now','-1 second') WHERE id = ?")
            .bind(&id)
            .execute(&pool)
            .await
            .unwrap();
        WhatsAppService::process_due_outbox_with(&pool, |_, _| async {
            Err("still offline".to_string())
        })
        .await
        .unwrap();

        let status: String =
            sqlx::query_scalar("SELECT status FROM whatsapp_outbox WHERE id = ?")
                .bind(&id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(status, "FAILED");

        // Manual retry reset -> succeeds on next run -> SENT
        sqlx::query(
            "UPDATE whatsapp_outbox SET status='PENDING', retry_count=0, next_retry_at=NULL WHERE id = ?",
        )
        .bind(&id)
        .execute(&pool)
        .await
        .unwrap();
        WhatsAppService::process_due_outbox_with(&pool, |_, _| async { Ok(()) })
            .await
            .unwrap();

        let (final_status, sent_at): (String, Option<String>) =
            sqlx::query_as("SELECT status, sent_at FROM whatsapp_outbox WHERE id = ?")
                .bind(&id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(final_status, "SENT");
        assert!(sent_at.is_some());
    }
}

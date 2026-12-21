CREATE TABLE IF NOT EXISTS whatsapp_outbox (
    id TEXT PRIMARY KEY,
    restaurant_id TEXT NOT NULL REFERENCES restaurants(id),
    phone_digits TEXT NOT NULL,
    message_type TEXT NOT NULL DEFAULT 'GENERAL',
    message_body TEXT NOT NULL,
    dedupe_key TEXT NOT NULL UNIQUE,
    status TEXT NOT NULL DEFAULT 'PENDING',
    retry_count INTEGER NOT NULL DEFAULT 0,
    max_retries INTEGER NOT NULL DEFAULT 5,
    next_retry_at TEXT,
    last_error TEXT,
    sent_at TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);

CREATE INDEX IF NOT EXISTS idx_whatsapp_outbox_status_retry
    ON whatsapp_outbox(status, next_retry_at);

CREATE INDEX IF NOT EXISTS idx_whatsapp_outbox_restaurant_created
    ON whatsapp_outbox(restaurant_id, created_at DESC);

CREATE TABLE IF NOT EXISTS printer_configs (
    restaurant_id TEXT PRIMARY KEY REFERENCES restaurants(id),
    target TEXT NOT NULL DEFAULT 'WINDOWS',
    printer_name TEXT,
    network_address TEXT,
    paper_width_mm INTEGER NOT NULL DEFAULT 80,
    auto_print_kot INTEGER NOT NULL DEFAULT 0,
    auto_print_invoice INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);

CREATE TABLE IF NOT EXISTS print_jobs (
    id TEXT PRIMARY KEY,
    restaurant_id TEXT NOT NULL REFERENCES restaurants(id),
    job_type TEXT NOT NULL,
    reference_id TEXT,
    paper_width_mm INTEGER NOT NULL DEFAULT 80,
    target TEXT NOT NULL DEFAULT 'WINDOWS',
    printer_name TEXT,
    network_address TEXT,
    payload_base64 TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'PENDING',
    retry_count INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    printed_at TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);

CREATE INDEX IF NOT EXISTS idx_print_jobs_restaurant_status
    ON print_jobs(restaurant_id, status, created_at DESC);
